//! Modèle de données unique du dashboard (voir Architecture.md).
//! Un module `source` ne connaît jamais ratatui.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

pub mod docker;
pub mod process;
pub mod systemd;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Kind {
    Service,
    Container,
    Process,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Status {
    /// Le tri par statut met ce qui casse en tête : l'ordre des variantes est ce rang.
    Failed,
    Starting,
    Running,
    Exited,
    Unknown,
}

/// Dernier arrêt connu. Docker renvoie `FinishedAt` en RFC 3339 : il est gardé tel quel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub oom_killed: bool,
    pub finished: Option<String>,
}

/// Une ligne du dashboard. Plat, rempli par la source, jamais recomposé par l'UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entity {
    pub kind: Kind,
    pub name: String,
    /// Clé stable de l'entité, sert aussi de clé au calcul du delta CPU.
    pub unit: String,
    pub status: Status,
    /// Échelle par cœur, comme `docker stats` et btop : 100.0 = un cœur saturé, plafond 100 * n_cpu.
    pub cpu_pct: f64,
    /// Compteur cumulatif de temps CPU (usec). 0 = la source a déjà calculé le pourcentage
    /// (stats Docker) ou n'a pas de compteur.
    pub cpu_usage_usec: u64,
    pub mem_bytes: u64,
    /// Compteurs cumulatifs réseau (rx + tx) et écriture disque. `None` = la source n'a pas ce
    /// compteur (le réseau n'existe pas par service systemd) : rien d'inventé à l'écran.
    pub net_bytes: Option<u64>,
    pub write_bytes: Option<u64>,
    pub uptime: Option<Duration>,
    pub restarts: u32,
    pub exit: Option<ExitInfo>,
    pub pids: u32,
    pub labels: Vec<String>,
    pub source: &'static str,
}

/// L'absence de systemd, de Docker ou de privilèges est un état normal, jamais un panic.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum SourceStatus {
    Ready,
    Degraded(String),
    Unavailable(String),
}

impl SourceStatus {
    pub fn message(&self) -> String {
        match self {
            Self::Ready => "ok".into(),
            Self::Degraded(r) | Self::Unavailable(r) => r.clone(),
        }
    }
}

pub type Sample<'a> = Pin<Box<dyn Future<Output = Vec<Entity>> + Send + 'a>>;

/// Secondes depuis l'époque Unix, 0 si l'horloge est antérieure à 1970.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Nom affiché d'un service, sans son extension : l'art de la carte est plus court.
pub fn strip_service(name: &str) -> &str {
    name.strip_suffix(".service").unwrap_or(name)
}

/// Le dernier arrêt, gardé seulement quand l'entité est sortie ou en échec.
pub fn exit_of(
    status: Status,
    code: Option<i32>,
    oom_killed: bool,
    finished: Option<String>,
) -> Option<ExitInfo> {
    matches!(status, Status::Exited | Status::Failed).then_some(ExitInfo {
        code,
        oom_killed,
        finished,
    })
}

/// Verrou d'un statut de source : un panic survenu dans une collecte ne doit pas faire paniquer
/// le tour suivant, on reprend la valeur gardée derrière le verrou poisonné.
pub fn lock<T>(cell: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    cell.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Échantillon instantané. Appelé par le collecteur, jamais par l'UI.
pub trait Source: Send + Sync {
    fn name(&self) -> &'static str;
    fn status(&self) -> SourceStatus;
    fn sample(&self) -> Sample<'_>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    #[default]
    Cpu,
    Mem,
    Name,
    Uptime,
    Status,
    Restarts,
}

/// Ce que l'UI sait de l'état du serveur à un instant donné.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    /// Horodatage monotone interne : l'export JSON porte `published` (epoch secondes).
    #[serde(skip)]
    pub taken: std::time::Instant,
    pub entities: Vec<Entity>,
    pub sources: Vec<(&'static str, SourceStatus)>,
    /// Stats de l'hôte du tour (header). Voir `crate::host`.
    pub host: crate::host::Host,
}

/// Snapshot vide : ce que voit l'UI avant le premier échantillon.
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            taken: std::time::Instant::now(),
            entities: Vec::new(),
            sources: Vec::new(),
            host: crate::host::Host::default(),
        }
    }
}

pub fn sort_entities(entities: &mut [Entity], key: SortKey) {
    entities.sort_by(|a, b| match key {
        SortKey::Cpu => b.cpu_pct.total_cmp(&a.cpu_pct),
        SortKey::Mem => b.mem_bytes.cmp(&a.mem_bytes),
        SortKey::Name => a.name.cmp(&b.name),
        SortKey::Uptime => b
            .uptime
            .unwrap_or_default()
            .cmp(&a.uptime.unwrap_or_default()),
        // Les services en échec d'abord : ce qui casse passe avant ce qui tourne.
        SortKey::Status => a.status.cmp(&b.status).then_with(|| a.name.cmp(&b.name)),
        SortKey::Restarts => b
            .restarts
            .cmp(&a.restarts)
            .then_with(|| a.name.cmp(&b.name)),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity(name: &str, cpu: f64, mem: u64) -> Entity {
        Entity {
            kind: Kind::Service,
            unit: name.into(),
            name: name.into(),
            status: Status::Running,
            cpu_pct: cpu,
            cpu_usage_usec: 0,
            mem_bytes: mem,
            net_bytes: None,
            write_bytes: None,
            uptime: None,
            restarts: 0,
            exit: None,
            pids: 1,
            labels: vec![],
            source: "test",
        }
    }

    #[test]
    fn trie_cpu_descendant() {
        let mut v = vec![
            entity("a", 1.0, 9),
            entity("b", 7.5, 1),
            entity("c", 3.0, 5),
        ];
        sort_entities(&mut v, SortKey::Cpu);
        assert_eq!(
            v.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["b", "c", "a"]
        );
    }

    #[test]
    fn trie_nom() {
        let mut v = vec![entity("zeta", 0.0, 0), entity("alpha", 0.0, 0)];
        sort_entities(&mut v, SortKey::Name);
        assert_eq!(v[0].name, "alpha");
    }

    #[test]
    fn trie_redemarrages() {
        let mut v = vec![entity("a", 0.0, 0), entity("b", 0.0, 0)];
        v[1].restarts = 4;
        sort_entities(&mut v, SortKey::Restarts);
        assert_eq!(v[0].name, "b");
    }

    #[test]
    fn status_degrade_garde_la_raison() {
        let s = SourceStatus::Degraded("cgroup v1 : stats du PID principal".into());
        assert_eq!(s.message(), "cgroup v1 : stats du PID principal");
    }
}
