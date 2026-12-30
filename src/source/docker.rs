//! Source conteneurs : API Docker (`bollard`) sur socket UDS, celle de Podman compris.
//! CPU/RAM : cgroup v2 d'abord, `stats` de l'API en repli.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use bollard::container::{ListContainersOptions, Stats, StatsOptions};
use bollard::models::{ContainerInspectResponse, ContainerSummary, EventMessage};
use bollard::system::EventsOptions;
use bollard::Docker;
use futures_util::{stream, StreamExt, TryStreamExt};

use crate::cgroup::{self, CgroupStats};
use crate::source::{exit_of, lock, now_secs, Entity, Kind, Sample, Source, SourceStatus, Status};

pub const DOCKER_SOCKET: &str = "/var/run/docker.sock";
pub const PODMAN_SOCKET: &str = "/run/podman/podman.sock";
const REQUEST_TIMEOUT_SECS: u64 = 5;
/// Parallelisme de la collecte par container, le même que systemd : un bus local encaisse.
const PARALLEL: usize = 16;
/// Fenêtre du flux `events` : finie et bornée, jamais un abonnement permanent.
/// `shortcut: 60 s de fenêtre et 20 événements ; un incident plus ancien n'est visible que si le
/// container est encore dans `inspect`, à passer en flux `events` suivi s'il faut tout garder`.
const EVENTS_WINDOW_SECS: i64 = 60;
const EVENTS_MAX: usize = 20;

pub struct DockerSource {
    pub name: &'static str,
    pub socket: PathBuf,
    pub cgroup_root: PathBuf,
    pub proc_root: PathBuf,
    client: Mutex<Option<Docker>>,
    status: Mutex<SourceStatus>,
    /// Containers déjà journalisés : `stats` échoue sur le même container à chaque tick.
    warned: Mutex<HashSet<String>>,
}

impl DockerSource {
    pub fn new(name: &'static str, socket: PathBuf) -> Self {
        Self {
            name,
            socket,
            cgroup_root: PathBuf::from("/sys/fs/cgroup"),
            proc_root: PathBuf::from("/proc"),
            client: Mutex::new(None),
            status: Mutex::new(SourceStatus::Unavailable("non collecté".into())),
            warned: Mutex::new(HashSet::new()),
        }
    }

    /// Le client bollard est un `Arc` interne : construit une fois, cloné à chaque tour.
    /// `connect_with_socket` échoue dès que le socket est absent : c'est le chemin normal d'une
    /// machine sans Docker, ou d'un utilisateur hors du groupe `docker`.
    fn client(&self) -> Result<Docker, String> {
        let mut guard = lock(&self.client);
        if let Some(d) = guard.clone() {
            return Ok(d);
        }
        let d = Docker::connect_with_socket(
            &self.socket.to_string_lossy(),
            REQUEST_TIMEOUT_SECS,
            bollard::API_DEFAULT_VERSION,
        )
        .map_err(|e| format!("{} : {}", self.socket.display(), e))?;
        *guard = Some(d.clone());
        Ok(d)
    }

    fn set_status(&self, s: SourceStatus) {
        *lock(&self.status) = s;
    }

    /// La raison affichée doit se réparer : le socket de Podman n'est pas celui de Docker.
    /// `shortcut: un conseil court par source, le chemin cherché est déjà dans le message`.
    fn hint(&self) -> &'static str {
        match self.name {
            "podman" => " · podman rootless : `systemctl --user start podman.socket`",
            _ => " · groupe `docker` requis",
        }
    }

    /// Un container → une ligne : `inspect` + cgroup, repli `stats` quand le cgroup manque.
    /// `stats` n'est retenté qu'aux containers jamais échoués : l'échec est permanent (podman ne
    /// renvoie pas les champs Docker), le retenter à chaque tick charge le daemon pour rien et
    /// fait sauter le budget.
    async fn collect_one(&self, docker: &Docker, summary: &ContainerSummary) -> Option<Entity> {
        let id = summary.id.as_deref()?;
        let inspect = match docker.inspect_container(id, None).await {
            Ok(i) => i,
            Err(e) => {
                tracing::warn!(%id, "inspect : {e}");
                return None;
            }
        };
        let pid = inspect.state.as_ref().and_then(|state| state.pid);
        let cgroup = cgroup::container_stats(&self.proc_root, &self.cgroup_root, id, pid);
        let stats = if cgroup.is_none() && !lock(&self.warned).contains(id) {
            match docker
                .stats(
                    id,
                    Some(StatsOptions {
                        stream: false,
                        one_shot: false,
                    }),
                )
                .try_next()
                .await
            {
                Ok(s) => s,
                Err(e) => {
                    // Une seule fois par container : podman ne renvoie pas les champs Docker de
                    // `stats` (`read` absent), l'échec est donc permanent et remplissait le
                    // journal à chaque tick.
                    if lock(&self.warned).insert(id.to_string()) {
                        tracing::warn!(%id, "stats : {e} → réseau et écriture non mesurés");
                    }
                    None
                }
            }
        } else {
            None
        };
        Some(entity(summary, &inspect, cgroup, stats.as_ref(), self.name))
    }
}

impl Source for DockerSource {
    fn name(&self) -> &'static str {
        self.name
    }

    fn status(&self) -> SourceStatus {
        lock(&self.status).clone()
    }

    fn sample(&self) -> Sample<'_> {
        Box::pin(async move {
            let docker = match self.client() {
                Ok(d) => d,
                Err(reason) => {
                    self.set_status(SourceStatus::Unavailable(format!(
                        "{reason}{}",
                        self.hint()
                    )));
                    return Vec::new();
                }
            };
            let list = match docker
                .list_containers(Some(ListContainersOptions::<String> {
                    all: true,
                    ..Default::default()
                }))
                .await
            {
                Ok(l) => l,
                Err(e) => {
                    self.set_status(SourceStatus::Unavailable(format!(
                        "{} : {e}{}",
                        self.socket.display(),
                        self.hint()
                    )));
                    return Vec::new();
                }
            };

            let cgroup_status = cgroup::status(&self.cgroup_root);
            // `inspect` + cgroup + repli `stats` par container, en parallèle borné : la boucle
            // séquentielle débordait le timeout au-delà d'une centaine de containers. Les futures
            // sont réunies dans un Vec (pas de closure : une closure retournant un `impl Future`
            // dans un bloc `async` heurte « FnOnce is not general enough »).
            let mut tasks = Vec::with_capacity(list.len());
            for s in &list {
                tasks.push(self.collect_one(&docker, s));
            }
            let mut out: Vec<Entity> = stream::iter(tasks)
                .buffer_unordered(PARALLEL)
                .filter_map(futures_util::future::ready)
                .collect()
                .await;

            // Les containers morts et supprimés ne sont plus dans `list_containers` : le flux
            // d'événements est ce qui les ramène sur une carte.
            for e in event_entities(&docker, self.name).await {
                if !out.iter().any(|known| known.unit == e.unit) {
                    out.push(e);
                }
            }
            self.set_status(match cgroup_status {
                SourceStatus::Ready => SourceStatus::Ready,
                other => SourceStatus::Degraded(other.message()),
            });
            out.sort_by(|a, b| a.name.cmp(&b.name));
            out
        })
    }
}

/// Flux `events` borné : `die`, `oom`, `kill` sur la fenêtre des 60 dernières secondes.
/// Le flux est fini (`until` = maintenant), il se termine avec la requête.
async fn event_entities(docker: &Docker, source: &'static str) -> Vec<Entity> {
    let now = now_secs();
    let mut filters: HashMap<String, Vec<String>> = HashMap::new();
    filters.insert(
        "event".into(),
        vec!["die".into(), "oom".into(), "kill".into()],
    );
    filters.insert("type".into(), vec!["container".to_string()]);

    let stream = docker.events(Some(EventsOptions::<String> {
        since: Some((now - EVENTS_WINDOW_SECS).to_string()),
        until: Some(now.to_string()),
        filters,
    }));
    match stream
        .take(EVENTS_MAX)
        .try_collect::<Vec<EventMessage>>()
        .await
    {
        Ok(events) => events
            .iter()
            .filter_map(|ev| incident(ev, source))
            .collect(),
        Err(e) => {
            // Un daemon sans droit sur `/events` reste un parc sans incidents, pas une panne.
            tracing::debug!("events : {e}");
            Vec::new()
        }
    }
}

/// Un événement de mort de container devient une ligne du dashboard, avec son code de sortie.
fn incident(ev: &EventMessage, source: &'static str) -> Option<Entity> {
    let actor = ev.actor.as_ref()?;
    let id = actor.id.as_ref()?;
    let action = ev.action.as_deref().unwrap_or("die");
    let attrs = actor.attributes.as_ref();
    let status = if action == "oom" {
        Status::Failed
    } else {
        Status::Exited
    };
    Some(Entity {
        kind: Kind::Container,
        name: attrs
            .and_then(|m| m.get("name"))
            .cloned()
            .unwrap_or_else(|| id.chars().take(12).collect()),
        unit: id.clone(),
        status,
        cpu_pct: 0.0,
        cpu_usage_usec: 0,
        mem_bytes: 0,
        uptime: None,
        restarts: 0,
        exit: exit_of(
            status,
            attrs
                .and_then(|m| m.get("exitCode"))
                .and_then(|c| c.parse().ok()),
            action == "oom",
            None,
        ),
        pids: 0,
        net_bytes: None,
        write_bytes: None,
        labels: vec![format!("événement {action}")],
        source,
    })
}

/// `State` de l'API, Docker et Podman (casse variable selon les deux).
pub fn status_of(state: &str) -> Status {
    match state.to_ascii_lowercase().as_str() {
        "running" => Status::Running,
        "created" | "restarting" | "removing" => Status::Starting,
        "exited" | "dead" => Status::Exited,
        _ => Status::Unknown,
    }
}

/// Échelle par cœur (100.0 = un cœur saturé). L'API renvoie `cpu_stats` et `precpu_stats` dans la
/// même réponse : le delta est complet dans un seul échantillon, d'où `cpu_usage_usec` à 0 côté
/// collecteur. Formule de l'API Docker : delta conteneur / delta système * nombre de cœurs.
fn cpu_percent(stats: &Stats) -> f64 {
    let (cpu, pre) = (&stats.cpu_stats, &stats.precpu_stats);
    let cpus = cpu.online_cpus.unwrap_or(1).max(1) as f64;
    let cpu_delta = cpu.cpu_usage.total_usage as f64 - pre.cpu_usage.total_usage as f64;
    let sys_delta =
        cpu.system_cpu_usage.unwrap_or(0) as f64 - pre.system_cpu_usage.unwrap_or(0) as f64;
    if cpu_delta < 0.0 || sys_delta <= 0.0 {
        return 0.0;
    }
    (cpu_delta / sys_delta * cpus * 100.0).clamp(0.0, 100.0 * cpus)
}

/// `shortcut: uptime depuis `created`, pas `StartedAt` : identique tant que le container n'est pas
/// redémarré, à changer si le parc redémarre souvent`.
fn uptime(created: Option<i64>, running: bool) -> Option<Duration> {
    if !running {
        return None;
    }
    let created = created.filter(|c| *c > 0)?;
    Some(Duration::from_secs(
        now_secs().saturating_sub(created) as u64
    ))
}

/// Réseau cumulatif (rx + tx, toutes interfaces) et écriture disque cumulative du container.
/// L'API les donne dans `stats` ; le cgroup donne l'écriture, et jamais le réseau.
fn net_bytes(api: Option<&Stats>) -> Option<u64> {
    let nets = api?.networks.as_ref()?;
    let mut total = 0u64;
    for n in nets.values() {
        total += n.rx_bytes + n.tx_bytes;
    }
    Some(total)
}

fn write_bytes(api: Option<&Stats>) -> Option<u64> {
    let entries = api?.blkio_stats.io_service_bytes_recursive.as_deref()?;
    let mut total = 0u64;
    for e in entries.iter().filter(|e| e.op == "Write") {
        total += e.value;
    }
    Some(total)
}

/// Ligne du dashboard à partir des réponses de l'API, figées en fixture dans les tests.
/// `cgroup` = cgroup v2 (compteur cumulatif, delta fait par le collecteur) ; `api` = `stats` de
/// l'API (pourcentage et RAM déjà calculés par le daemon).
pub fn entity(
    summary: &ContainerSummary,
    inspect: &ContainerInspectResponse,
    cgroup: Option<CgroupStats>,
    api: Option<&Stats>,
    source: &'static str,
) -> Entity {
    let id = summary.id.clone().unwrap_or_default();
    let name = summary
        .names
        .as_ref()
        .and_then(|n| n.first())
        .map(|n| n.trim_matches('/').to_string())
        .unwrap_or_else(|| id.clone());
    let state = summary.state.clone().unwrap_or_default();
    let status = status_of(&state);
    let state_ref = inspect.state.as_ref();
    let exit = exit_of(
        status,
        state_ref.and_then(|s| s.exit_code).map(|c| c as i32),
        state_ref.and_then(|s| s.oom_killed).unwrap_or(false),
        state_ref
            .and_then(|s| s.finished_at.clone())
            .filter(|s| !s.is_empty() && s != "0001-01-01T00:00:00Z"),
    );

    Entity {
        kind: Kind::Container,
        name,
        unit: id,
        status,
        cpu_pct: api.map_or(0.0, cpu_percent),
        cpu_usage_usec: cgroup.map_or(0, |s| s.cpu_usage_usec),
        mem_bytes: cgroup
            .map(|s| s.mem_bytes)
            .or_else(|| api.and_then(|s| s.memory_stats.usage))
            .unwrap_or(0),
        uptime: uptime(summary.created, status == Status::Running),
        restarts: inspect.restart_count.unwrap_or(0) as u32,
        exit,
        pids: cgroup
            .map(|s| s.pids)
            .or_else(|| api.and_then(|s| s.pids_stats.current).map(|p| p as u32))
            .unwrap_or(0),
        net_bytes: net_bytes(api),
        write_bytes: cgroup
            .and_then(|s| s.write_bytes)
            .or_else(|| write_bytes(api)),
        labels: {
            // Seules les clés sont affichées : la carte ne copie pas toute la table d'étiquettes.
            let mut keys: Vec<String> = summary
                .labels
                .as_ref()
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default();
            keys.sort();
            keys
        },
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("docker")
            .join(name);
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn containers_json_et_inspect_deviennent_entites() {
        let list: Vec<ContainerSummary> = fixture("containers.json");
        let inspect: ContainerInspectResponse = fixture("inspect.json");
        assert_eq!(list.len(), 2);

        let e = entity(&list[0], &inspect, None, None, "docker");
        assert_eq!(e.kind, Kind::Container);
        assert_eq!(e.name, "grafana");
        assert_eq!(e.unit, "9f1c2b3a4d5e");
        assert_eq!(e.source, "docker");
        assert_eq!(e.status, Status::Running);
        assert_eq!(e.restarts, 2);
        assert_eq!(
            e.exit, None,
            "un container qui tourne n'a pas d'arrêt à afficher"
        );
        assert_eq!(e.labels, ["io.podman.systemd_id", "team"]);
        assert!(e.uptime.is_some());
        assert_eq!(e.cpu_pct, 0.0, "sans stats, aucun pourcentage inventé");
        assert_eq!(e.cpu_usage_usec, 0);

        let exited: ContainerInspectResponse = fixture("inspect-exited.json");
        let e = entity(&list[1], &exited, None, None, "docker");
        assert_eq!(e.name, "worker");
        assert_eq!(e.status, Status::Exited);
        assert_eq!(e.exit.as_ref().unwrap().code, Some(137));
        assert!(e.exit.as_ref().unwrap().oom_killed);
        assert_eq!(
            e.exit.as_ref().unwrap().finished.as_deref(),
            Some("2026-11-28T09:41:02.113Z")
        );
        assert!(e.uptime.is_none(), "un container arrêté n'a pas d'uptime");
    }

    #[test]
    fn cgroup_garde_le_compteur_cumulatif() {
        let list: Vec<ContainerSummary> = fixture("containers.json");
        let inspect: ContainerInspectResponse = fixture("inspect.json");
        let e = entity(
            &list[0],
            &inspect,
            Some(CgroupStats {
                mem_bytes: 123_456_789,
                cpu_usage_usec: 9_876_543,
                pids: 7,
                write_bytes: None,
            }),
            None,
            "podman",
        );
        assert_eq!(
            e.cpu_usage_usec, 9_876_543,
            "le delta est fait par le collecteur"
        );
        assert_eq!(e.mem_bytes, 123_456_789);
        assert_eq!(e.pids, 7);
        assert_eq!(e.source, "podman");
        assert_eq!(e.net_bytes, None, "le cgroup ne mesure pas le réseau");
    }

    #[test]
    fn stats_api_calculent_le_delta() {
        let stats: Stats = fixture("stats.json");
        // 0.5 s de CPU conteneur sur 1.0 s de CPU système, 4 cœurs : 2 cœurs saturés = 200 %.
        assert_eq!(cpu_percent(&stats), 200.0);
        let list: Vec<ContainerSummary> = fixture("containers.json");
        let inspect: ContainerInspectResponse = fixture("inspect.json");
        let e = entity(&list[0], &inspect, None, Some(&stats), "docker");
        assert_eq!(e.cpu_pct, 200.0);
        assert_eq!(
            e.mem_bytes, 214_748_364,
            "RAM de l'API quand le cgroup manque"
        );
        assert_eq!(e.pids, 6);
    }

    #[test]
    fn connexion_docker_et_podman_sans_daemon() {
        // Les deux sockets de la config, absents ici : déclaration à l'écran, jamais de panic.
        for (name, socket) in [
            ("docker", "/nonexistent/docker.sock"),
            ("podman", "/nonexistent/podman.sock"),
        ] {
            let source = DockerSource::new(name, PathBuf::from(socket));
            assert_eq!(source.name(), name);
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let entities = rt.block_on(source.sample());
            assert!(entities.is_empty(), "{entities:?}");
            let status = source.status();
            assert!(
                matches!(
                    status,
                    SourceStatus::Unavailable(_) | SourceStatus::Degraded(_)
                ),
                "{name} : {status:?}"
            );
            assert!(
                status.message().contains(socket),
                "la raison doit nommer le socket : {:?}",
                status.message()
            );
            let repair = match name {
                "podman" => "podman.socket",
                _ => "docker",
            };
            assert!(
                status.message().contains(repair),
                "la raison doit être réparable : {:?}",
                status.message()
            );
        }
    }

    #[test]
    fn etats_conteneur_cartes() {
        assert_eq!(status_of("running"), Status::Running);
        assert_eq!(
            status_of("Running"),
            Status::Running,
            "Podman casse variable"
        );
        assert_eq!(status_of("created"), Status::Starting);
        assert_eq!(status_of("restarting"), Status::Starting);
        assert_eq!(status_of("exited"), Status::Exited);
        assert_eq!(status_of("dead"), Status::Exited);
        assert_eq!(status_of("paused"), Status::Unknown);
    }

    /// Le flux d'événements rend les containers morts et supprimés, avec leur code de sortie.
    #[test]
    fn evenements_die_et_oom_deviennent_lignes() {
        let events: Vec<EventMessage> = fixture("events.json");
        let rows: Vec<Entity> = events
            .iter()
            .filter_map(|e| incident(e, "docker"))
            .collect();

        assert_eq!(rows[0].name, "api-legacy");
        assert_eq!(rows[0].status, Status::Exited);
        assert_eq!(rows[0].exit.as_ref().unwrap().code, Some(1));
        assert!(!rows[0].exit.as_ref().unwrap().oom_killed);
        assert_eq!(rows[0].labels, ["événement die"]);
        assert_eq!(rows[0].source, "docker");

        assert_eq!(rows[1].name, "cache-chaud");
        assert_eq!(rows[1].status, Status::Failed, "un OOM est un échec");
        assert_eq!(rows[1].exit.as_ref().unwrap().code, Some(137));
        assert!(rows[1].exit.as_ref().unwrap().oom_killed);

        // Un container sans attribut d'identité n'est pas une ligne.
        assert!(incident(&EventMessage::default(), "docker").is_none());
    }
}
