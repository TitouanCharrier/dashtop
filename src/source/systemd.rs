//! Source systemd : propriétés des unités via D-Bus (`zbus`), stats via cgroup.
//!
//! Une seule méthode D-Bus par tour : `ObjectManager.GetManagedObjects`, qui renvoie toutes les
//! propriétés de toutes les unités d'un coup. Pas de proxy par unité, pas d'appel par propriété.
//! La lecture des propriétés d'unité ne demande aucun privilège.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use zbus::fdo::ObjectManagerProxy;
use zbus::zvariant::{self, Value};
use zbus::{Connection, Error};

use crate::cgroup::{self, CgroupStats};
use crate::source::{Entity, ExitInfo, Kind, Sample, Source, SourceStatus, Status};

pub const BUS: &str = "org.freedesktop.systemd1";
pub const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
const UNIT_PREFIX: &str = "/org/freedesktop/systemd1/unit/";
const UNIT_IFACE: &str = "org.freedesktop.systemd1.Unit";
const SERVICE_IFACE: &str = "org.freedesktop.systemd1.Service";
const SAMPLE_TIMEOUT: Duration = Duration::from_millis(600);

/// Propriétés d'un objet D-Bus, clés en `String` : le type de `zbus::fdo` est typé par des
/// `Cow` et des `Owned*`, et les clés en `String` se manipulent sans emprunt.
type Objects = HashMap<String, HashMap<String, HashMap<String, Value<'static>>>>;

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

    async fn managed_objects(&self, conn: &Connection) -> Result<Objects, Error> {
        let proxy = ObjectManagerProxy::builder(conn)
            .destination(BUS)?
            .path(MANAGER_PATH)?
            .build()
            .await?;
        Ok(proxy
            .get_managed_objects()
            .await?
            .into_iter()
            .map(|(path, ifaces)| {
                (
                    path.to_string(),
                    ifaces
                        .into_iter()
                        .map(|(name, props)| {
                            (
                                name.to_string(),
                                props
                                    .into_iter()
                                    .map(|(k, v)| (k, Value::from(v)))
                                    .collect(),
                            )
                        })
                        .collect(),
                )
            })
            .collect())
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
            match tokio::time::timeout(SAMPLE_TIMEOUT, self.managed_objects(&conn)).await {
                Ok(Ok(objects)) => {
                    self.set_status(match cgroup::status(&self.cgroup_root) {
                        SourceStatus::Ready => SourceStatus::Ready,
                        other => SourceStatus::Degraded(other.message()),
                    });
                    entities(&objects, &self.cgroup_root, &self.proc_root)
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

/// Uniquement les `.service` : `*.timer`, `*.mount`, `*.socket`, `*.scope` et `*.slice` ne sont
/// pas des services et ne sont pas demandés.
fn unit_name(path: &str) -> Option<String> {
    let raw = path.strip_prefix(UNIT_PREFIX)?;
    unescape(raw)
}

/// Déchiffrement des noms d'unité dans les chemins D-Bus : `_2e` -> `.`, `_2d` -> `-`,
/// `_5f` -> `_`.
pub fn unescape(escaped: &str) -> Option<String> {
    let bytes = escaped.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'_' {
            let hex = bytes.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(&String::from_utf8_lossy(hex), 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn str_of(props: &HashMap<String, Value<'static>>, key: &str) -> String {
    props
        .get(key)
        .and_then(|v| v.downcast_ref::<&str>().ok())
        .unwrap_or_default()
        .to_string()
}

fn num_of<T>(props: &HashMap<String, Value<'static>>, key: &str) -> T
where
    T: Default,
    T: TryFrom<Value<'static>>,
    <T as TryFrom<Value<'static>>>::Error: Into<zvariant::Error>,
{
    props
        .get(key)
        .cloned()
        .and_then(|v| v.downcast::<T>().ok())
        .unwrap_or_default()
}

/// Propriétés D-Bus -> `UnitProps`.
pub fn props(interfaces: &HashMap<String, HashMap<String, Value<'static>>>) -> UnitProps {
    let empty = HashMap::new();
    let unit = interfaces.get(UNIT_IFACE).unwrap_or(&empty);
    let service = interfaces.get(SERVICE_IFACE).unwrap_or(&empty);
    UnitProps {
        active_state: str_of(unit, "ActiveState"),
        sub_state: str_of(unit, "SubState"),
        result: str_of(unit, "Result"),
        load_state: str_of(unit, "LoadState"),
        description: str_of(unit, "Description"),
        main_pid: num_of(unit, "MainPID"),
        n_restarts: num_of(service, "NRestarts"),
        exec_main_status: num_of(service, "ExecMainStatus"),
        active_enter_timestamp: num_of(unit, "ActiveEnterTimestamp"),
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
        name: unit.to_string(),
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

fn entities(objects: &Objects, cgroup_root: &Path, proc_root: &Path) -> Vec<Entity> {
    let mut out = Vec::new();
    for (path, interfaces) in objects {
        let Some(name) = unit_name(path) else {
            continue;
        };
        if !name.ends_with(".service") {
            continue;
        }
        let p = props(interfaces);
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

    #[test]
    fn noms_unite_dechiffres() {
        assert_eq!(
            unit_name("/org/freedesktop/systemd1/unit/nginx_2eservice"),
            Some("nginx.service".into())
        );
        assert_eq!(
            unit_name("/org/freedesktop/systemd1/unit/getty_2d1_2eservice"),
            Some("getty-1.service".into())
        );
        assert_eq!(
            unit_name("/org/freedesktop/systemd1/unit/crond_5fservice"),
            Some("crond_service".into())
        );
        assert_eq!(unit_name("/org/freedesktop/systemd1"), None);
        assert_eq!(unescape("nginx_2"), None, "hex incomplet");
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
        assert!(entities.iter().all(|e| e.name.ends_with(".service")));
    }
}
