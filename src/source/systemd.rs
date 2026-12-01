//! Source systemd : propriétés des unités via D-Bus (`zbus`), stats via cgroup.
//!
//! Deux appels par tour : `Manager.ListUnits` (toutes les unités chargées, leurs états) puis
//! `Properties.GetAll` par unité (démarrage, redémarrages, code de sortie), lancés en parallèle.
//! Ces deux méthodes sont ouvertes aux clients non privilégiés par la politique D-Bus de systemd
//! (`org.freedesktop.systemd1.conf`) : `ObjectManager.GetManagedObjects`, elle, est réservée à
//! root et renvoie `AccessDenied` à un simple utilisateur.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
use serde::Deserialize;
use zbus::zvariant::{self, ObjectPath, Value};
use zbus::{Connection, Error};

use crate::cgroup::{self, CgroupStats};
use crate::source::{Entity, ExitInfo, Kind, Sample, Source, SourceStatus, Status};

pub const BUS: &str = "org.freedesktop.systemd1";
pub const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER_IFACE: &str = "org.freedesktop.systemd1.Manager";
const PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";
const SAMPLE_TIMEOUT: Duration = Duration::from_millis(600);
/// GetAll en parallèle sur 16 unités : le bus local encaisse, et le tour reste sous le timeout.
const PROPS_PARALLEL: usize = 16;

/// Une ligne de `ListUnits`, signature `(ssssssouso)` : nom, description, état de chargement,
/// état actif, sous-état, unité suivie, chemin de l'objet, job, type de job, chemin du job.
type UnitRow<'a> = (
    String,
    String,
    String,
    String,
    String,
    String,
    ObjectPath<'a>,
    u32,
    String,
    ObjectPath<'a>,
);

/// Les propriétés lues sur `Unit` et `Service`. Le fixture de test a exactement ces clés, avec
/// les noms D-Bus.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct UnitProps {
    #[serde(default)]
    pub active_state: String,
    #[serde(default)]
    pub sub_state: String,
    #[serde(default)]
    pub result: String,
    #[serde(default)]
    pub load_state: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub n_restarts: u32,
    #[serde(default)]
    pub exec_main_status: i32,
    /// `rename_all = "PascalCase"` donnerait `MainPid`, le nom D-Bus est `MainPID`.
    #[serde(default, rename = "MainPID")]
    pub main_pid: u32,
    /// microsecondes depuis l'epoch, 0 = jamais activé.
    #[serde(default)]
    pub active_enter_timestamp: u64,
}

pub struct SystemdSource {
    pub cgroup_root: PathBuf,
    pub proc_root: PathBuf,
    conn: Mutex<Option<Connection>>,
    status: Mutex<SourceStatus>,
}

impl Default for SystemdSource {
    fn default() -> Self {
        Self {
            cgroup_root: PathBuf::from("/sys/fs/cgroup"),
            proc_root: PathBuf::from("/proc"),
            conn: Mutex::new(None),
            status: Mutex::new(SourceStatus::Unavailable("non collecté".into())),
        }
    }
}

impl SystemdSource {
    fn set_status(&self, s: SourceStatus) {
        *self.status.lock().unwrap() = s;
    }

    /// Connexion paresseuse : un `Connection` zbus est un `Arc`, le cloner est gratuit.
    async fn connection(&self) -> Result<Connection, String> {
        if let Some(c) = self.conn.lock().unwrap().clone() {
            return Ok(c);
        }
        let c = Connection::system()
            .await
            .map_err(|e| format!("D-Bus système : {e}"))?;
        *self.conn.lock().unwrap() = Some(c.clone());
        Ok(c)
    }

    /// `ListUnits` : les `.service` chargés, avec leurs états et le chemin D-Bus de leur objet.
    /// Un seul appel pour toutes les unités.
    async fn services(&self, conn: &Connection) -> Result<Vec<(String, String, UnitProps)>, Error> {
        let reply = conn
            .call_method(
                Some(BUS),
                MANAGER_PATH,
                Some(MANAGER_IFACE),
                "ListUnits",
                &(),
            )
            .await?;
        let body = reply.body();
        Ok(body
            .deserialize::<Vec<UnitRow<'_>>>()?
            .iter()
            .filter_map(service_row)
            .collect())
    }

    /// `GetAll` avec un nom d'interface vide : toutes les propriétés de l'unité, en un appel.
    async fn get_all(&self, conn: &Connection, path: String) -> Result<UnitProps, Error> {
        let reply = conn
            .call_method(Some(BUS), path, Some(PROPS_IFACE), "GetAll", &("",))
            .await?;
        let body = reply.body();
        let props = body.deserialize::<HashMap<String, Value<'_>>>()?;
        Ok(props_of(&props))
    }
}

impl Source for SystemdSource {
    fn name(&self) -> &'static str {
        "systemd"
    }

    fn status(&self) -> SourceStatus {
        self.status.lock().unwrap().clone()
    }

    fn sample(&self) -> Sample<'_> {
        Box::pin(async move {
            let conn = match self.connection().await {
                Ok(c) => c,
                Err(reason) => {
                    self.set_status(SourceStatus::Unavailable(reason));
                    return Vec::new();
                }
            };
            let conn = &conn;
            let collect = async {
                let rows = self.services(conn).await?;
                let calls = rows
                    .iter()
                    .map(|row| self.get_all(conn, row.1.clone()))
                    .collect::<Vec<_>>();
                let details = futures::stream::iter(calls)
                    .buffer_unordered(PROPS_PARALLEL)
                    .collect::<Vec<Result<UnitProps, Error>>>()
                    .await;
                let mut refused = None;
                let units = rows
                    .iter()
                    .zip(details)
                    .map(|((name, _, states), detail)| match detail {
                        Ok(full) => (name.clone(), with_states(states.clone(), full)),
                        Err(e) => {
                            // Les propriétés sont refusées : la ligne garde son état, pas de
                            // uptime ni de code de sortie.
                            refused.get_or_insert(e.to_string());
                            (name.clone(), states.clone())
                        }
                    })
                    .collect();
                Ok::<(Vec<(String, UnitProps)>, Option<String>), Error>((units, refused))
            };
            match tokio::time::timeout(SAMPLE_TIMEOUT, collect).await {
                Ok(Ok((units, refused))) => {
                    self.set_status(self.ready_status(refused));
                    entities(units, &self.cgroup_root, &self.proc_root)
                }
                Ok(Err(e)) => {
                    self.set_status(SourceStatus::Unavailable(format!("unités systemd : {e}")));
                    Vec::new()
                }
                Err(_) => {
                    // Le tour précédent reste affiché : dégradé, pas absent.
                    self.set_status(SourceStatus::Degraded("D-Bus systemd : timeout".into()));
                    Vec::new()
                }
            }
        })
    }
}

impl SystemdSource {
    /// Prêt si le cgroup est lisible et que `GetAll` n'a pas été refusé ; dégradé sinon.
    fn ready_status(&self, refused: Option<String>) -> SourceStatus {
        match (cgroup::status(&self.cgroup_root), refused) {
            (SourceStatus::Ready, None) => SourceStatus::Ready,
            (SourceStatus::Ready, Some(e)) => {
                SourceStatus::Degraded(format!("propriétés unités : {e}"))
            }
            (other, _) => SourceStatus::Degraded(other.message()),
        }
    }
}

/// Ligne de `ListUnits` -> `(nom, chemin de l'objet, états)`. Uniquement les `.service` :
/// `*.timer`, `*.mount`, `*.socket`, `*.scope` et `*.slice` ne sont pas des services.
fn service_row(row: &UnitRow<'_>) -> Option<(String, String, UnitProps)> {
    if !row.0.ends_with(".service") {
        return None;
    }
    Some((
        row.0.clone(),
        row.6.to_string(),
        UnitProps {
            load_state: row.2.clone(),
            active_state: row.3.clone(),
            sub_state: row.4.clone(),
            description: row.1.clone(),
            ..Default::default()
        },
    ))
}

/// Les états de `ListUnits`, complétés par les propriétés de `GetAll` : `ListUnits` fait foi
/// pour l'état, `GetAll` apporte le démarrage, les redémarrages et le code de sortie.
fn with_states(states: UnitProps, full: UnitProps) -> UnitProps {
    UnitProps {
        active_state: states.active_state,
        sub_state: states.sub_state,
        load_state: states.load_state,
        description: states.description,
        ..full
    }
}

fn str_of(props: &HashMap<String, Value<'_>>, key: &str) -> String {
    props
        .get(key)
        .and_then(|v| v.downcast_ref::<&str>().ok())
        .unwrap_or_default()
        .to_string()
}

fn num_of<T>(props: &HashMap<String, Value<'_>>, key: &str) -> T
where
    T: Default,
    T: for<'a> TryFrom<Value<'a>>,
    for<'a> <T as TryFrom<Value<'a>>>::Error: Into<zvariant::Error>,
{
    props
        .get(key)
        .cloned()
        .and_then(|v| v.downcast::<T>().ok())
        .unwrap_or_default()
}

/// Propriétés de `GetAll` (toutes interfaces confondues) -> `UnitProps`.
pub fn props_of(p: &HashMap<String, Value<'_>>) -> UnitProps {
    UnitProps {
        active_state: str_of(p, "ActiveState"),
        sub_state: str_of(p, "SubState"),
        result: str_of(p, "Result"),
        load_state: str_of(p, "LoadState"),
        description: str_of(p, "Description"),
        main_pid: num_of(p, "MainPID"),
        n_restarts: num_of(p, "NRestarts"),
        exec_main_status: num_of(p, "ExecMainStatus"),
        active_enter_timestamp: num_of(p, "ActiveEnterTimestamp"),
    }
}

pub fn status_of(active_state: &str) -> Status {
    match active_state {
        "active" => Status::Running,
        "activating" | "reloading" => Status::Starting,
        "inactive" => Status::Exited,
        "failed" => Status::Failed,
        _ => Status::Unknown,
    }
}

/// `ActiveEnterTimestamp` (usec depuis l'epoch) -> temps écoulé depuis la dernière activation.
fn uptime(active_enter_timestamp: u64) -> Option<Duration> {
    if active_enter_timestamp == 0 {
        return None;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(now.saturating_sub(Duration::from_micros(active_enter_timestamp)))
}

/// Unité systemd -> ligne du dashboard. `stats` = cgroup v2, sinon repli `/proc` (PID principal).
pub fn entity(unit: &str, p: &UnitProps, stats: Option<CgroupStats>) -> Entity {
    let status = status_of(&p.active_state);
    let exit = matches!(status, Status::Exited | Status::Failed).then(|| ExitInfo {
        code: Some(p.exec_main_status),
        oom_killed: p.result == "oom-kill",
        finished: None,
    });
    Entity {
        kind: Kind::Service,
        // Le nom s'affiche sans l'extension : « nginx », pas « nginx.service ». `unit` garde
        // l'unité complète, c'est la clé de journalctl et du cgroup.
        name: unit.trim_end_matches(".service").to_string(),
        unit: unit.to_string(),
        status,
        cpu_pct: 0.0,
        cpu_usage_usec: stats.map(|s| s.cpu_usage_usec).unwrap_or(0),
        mem_bytes: stats.map(|s| s.mem_bytes).unwrap_or(0),
        uptime: uptime(p.active_enter_timestamp),
        restarts: p.n_restarts,
        exit,
        pids: stats.map(|s| s.pids).unwrap_or(0),
        // Le réseau n'est pas par service (le cgroup n'a pas de compteur réseau) : rien d'inventé.
        net_bytes: None,
        write_bytes: stats.and_then(|s| s.write_bytes),
        labels: if p.description.is_empty() {
            Vec::new()
        } else {
            vec![p.description.clone()]
        },
        source: "systemd",
    }
}

fn entities(units: Vec<(String, UnitProps)>, cgroup_root: &Path, proc_root: &Path) -> Vec<Entity> {
    let mut out = Vec::new();
    for (name, p) in units {
        let stats = cgroup::stats_for(cgroup::systemd_candidates(cgroup_root, &name))
            .or_else(|| cgroup::proc_stats(proc_root, p.main_pid));
        out.push(entity(&name, &p, stats));
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units() -> HashMap<String, UnitProps> {
        let raw = include_str!("../../tests/fixtures/systemd/units.json");
        serde_json::from_str(raw).unwrap()
    }

    #[test]
    fn properties_fixture_deviennent_entite() {
        let units = units();
        let nginx = &units["nginx.service"];
        assert_eq!(nginx.active_state, "active");
        assert_eq!(nginx.n_restarts, 3);
        assert_eq!(nginx.main_pid, 1432);

        let e = entity(
            "nginx.service",
            nginx,
            Some(CgroupStats {
                mem_bytes: 36_700_160,
                cpu_usage_usec: 4_812_300,
                pids: 4,
                write_bytes: None,
            }),
        );
        assert_eq!(e.kind, Kind::Service);
        assert_eq!(e.source, "systemd");
        assert_eq!(e.unit, "nginx.service");
        assert_eq!(e.name, "nginx", "le nom s'affiche sans l'extension");
        assert_eq!(e.status, Status::Running);
        assert_eq!(e.restarts, 3);
        assert_eq!(e.mem_bytes, 36_700_160);
        assert_eq!(e.cpu_usage_usec, 4_812_300);
        assert_eq!(e.pids, 4);
        assert_eq!(e.exit, None, "un service actif n'a pas d'arrêt à afficher");
        assert_eq!(e.labels, ["A high performance Web server"]);

        let crashed = &units["backup.service"];
        let e = entity("backup.service", crashed, None);
        assert_eq!(e.status, Status::Failed);
        assert_eq!(e.exit.as_ref().unwrap().code, Some(1));
        assert_eq!(
            e.cpu_usage_usec, 0,
            "aucune stat disponible = pas de compteur"
        );
        assert_eq!(e.uptime, None);

        let idle = &units["rescue.service"];
        let e = entity("rescue.service", idle, None);
        assert_eq!(e.status, Status::Exited);
        assert_eq!(e.exit.as_ref().unwrap().code, Some(0));
        assert!(!e.exit.as_ref().unwrap().oom_killed);
        assert!(e.labels.is_empty());
    }

    #[test]
    fn etats_systemd_cartes() {
        assert_eq!(status_of("active"), Status::Running);
        assert_eq!(status_of("activating"), Status::Starting);
        assert_eq!(status_of("reloading"), Status::Starting);
        assert_eq!(status_of("inactive"), Status::Exited);
        assert_eq!(status_of("failed"), Status::Failed);
        assert_eq!(status_of("deactivated"), Status::Unknown);
    }

    fn row(id: &str, path: &str, active: &str, sub: &str) -> UnitRow<'static> {
        (
            id.into(),
            "Un service".into(),
            "loaded".into(),
            active.into(),
            sub.into(),
            String::new(),
            ObjectPath::try_from(path.to_string()).unwrap(),
            0,
            String::new(),
            ObjectPath::try_from("/").unwrap(),
        )
    }

    #[test]
    fn listunits_garde_les_services_et_leurs_etats() {
        let rows = [
            row(
                "nginx.service",
                "/org/freedesktop/systemd1/unit/nginx_2eservice",
                "active",
                "running",
            ),
            row(
                "nginx.timer",
                "/org/freedesktop/systemd1/unit/nginx_2etimer",
                "active",
                "waiting",
            ),
            row(
                "backup.service",
                "/org/freedesktop/systemd1/unit/backup_2eservice",
                "failed",
                "failed",
            ),
        ];
        let units: Vec<(String, String, UnitProps)> = rows.iter().filter_map(service_row).collect();
        assert_eq!(units.len(), 2, "un timer n'est pas un service");
        assert_eq!(units[0].0, "nginx.service");
        assert_eq!(
            units[0].1, "/org/freedesktop/systemd1/unit/nginx_2eservice",
            "le chemin de l'objet vient de ListUnits"
        );
        assert_eq!(units[0].2.active_state, "active");
        assert_eq!(units[0].2.sub_state, "running");
        assert_eq!(units[0].2.description, "Un service");
        assert_eq!(units[1].2.active_state, "failed");

        let e = entity(
            &units[1].0,
            &units[1].2,
            Some(CgroupStats {
                mem_bytes: 1,
                cpu_usage_usec: 2,
                pids: 1,
                write_bytes: None,
            }),
        );
        assert_eq!(e.status, Status::Failed);
    }

    #[test]
    fn getall_extrait_les_proprietes_et_complete_les_etats() {
        let mut p: HashMap<String, Value<'static>> = HashMap::new();
        p.insert("Result".into(), Value::from("oom-kill"));
        p.insert("NRestarts".into(), Value::from(4u32));
        p.insert("ExecMainStatus".into(), Value::from(9i32));
        p.insert("MainPID".into(), Value::from(1432u32));
        p.insert("ActiveEnterTimestamp".into(), Value::from(1u64));
        let full = props_of(&p);
        assert_eq!(full.result, "oom-kill");
        assert_eq!(full.n_restarts, 4);
        assert_eq!(full.exec_main_status, 9);
        assert_eq!(full.main_pid, 1432);
        assert_eq!(full.active_enter_timestamp, 1);

        // `ListUnits` fait foi pour l'état : `GetAll` ne l'écrase pas.
        let states = UnitProps {
            active_state: "failed".into(),
            sub_state: "failed".into(),
            description: "Sauvegarde".into(),
            ..Default::default()
        };
        let merged = with_states(states, full);
        assert_eq!(merged.active_state, "failed");
        assert_eq!(merged.sub_state, "failed");
        assert_eq!(merged.description, "Sauvegarde");
        assert_eq!(merged.n_restarts, 4);

        let e = entity("backup.service", &merged, None);
        assert_eq!(e.status, Status::Failed);
        assert!(e.exit.as_ref().unwrap().oom_killed);
        assert_eq!(e.exit.as_ref().unwrap().code, Some(9));
        assert_eq!(e.restarts, 4);
    }

    #[test]
    fn uptime_calculee_depuis_le_timestamp() {
        // Activation il y a exactement 1 h, en usec.
        let ago = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .saturating_sub(Duration::from_secs(3600));
        let e = entity(
            "x.service",
            &UnitProps {
                active_state: "active".into(),
                active_enter_timestamp: ago.as_micros() as u64,
                ..Default::default()
            },
            None,
        );
        let up = e.uptime.expect("uptime");
        assert!(
            up.as_secs() >= 3599 && up.as_secs() <= 3601,
            "uptime inattendu : {up:?}"
        );
    }

    #[test]
    fn connexion_bus_absent_ne_panique_pas() {
        // Conteneur ou machine sans bus système : la source se déclare, elle ne panique pas.
        let source = SystemdSource::default();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let entities = rt.block_on(source.sample());
        let status = source.status();
        assert!(
            matches!(
                status,
                SourceStatus::Ready | SourceStatus::Degraded(_) | SourceStatus::Unavailable(_)
            ),
            "{status:?}"
        );
        assert!(
            entities.iter().all(|e| e.kind == Kind::Service),
            "{entities:?}"
        );
        // Le nom s'affiche sans extension, l'unité la garde (journalctl, cgroup).
        assert!(
            entities
                .iter()
                .all(|e| e.unit.ends_with(".service")
                    && e.name == e.unit.trim_end_matches(".service")),
            "{entities:?}"
        );
    }
}
