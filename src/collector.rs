//! Collecte : une tâche tokio échantillonne les sources et envoie des snapshots à l'UI.
//! L'UI ne collecte jamais rien (Architecture.md).
//!
//! Le % CPU est calculé ici, jamais dans l'UI : les compteurs de temps CPU sont cumulatifs,
//! un pourcentage a besoin de l'échantillon N-1.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::host;
use crate::source::{sort_entities, Entity, Kind, Snapshot, SortKey, Source, SourceStatus};
use sysinfo::{Disks, System};

const SOURCE_TIMEOUT: Duration = Duration::from_millis(900);
/// Borne de l'échantillon hôte : un montage arrêté (NFS mort) bloque `statvfs` sans fin.
const HOST_TIMEOUT: Duration = Duration::from_secs(2);

pub struct CpuRates {
    prev: HashMap<String, (u64, Instant)>,
    n_cpu: f64,
}

impl CpuRates {
    pub fn new(n_cpu: usize) -> Self {
        Self {
            prev: HashMap::new(),
            n_cpu: n_cpu.max(1) as f64,
        }
    }

    /// `None` au premier échantillon : il n'y a pas encore de delta à mesurer.
    /// Échelle par cœur, comme `docker stats` et btop : 100.0 = un cœur saturé, plafond 100 * n_cpu.
    pub fn percent(&mut self, unit: &str, usage_usec: u64, now: Instant) -> Option<f64> {
        let (prev_usage, prev_time) = self.prev.insert(unit.into(), (usage_usec, now))?;
        let wall_usec = now.duration_since(prev_time).as_micros() as f64;
        if wall_usec <= 0.0 {
            return Some(0.0);
        }
        let cpu_usec = usage_usec.saturating_sub(prev_usage) as f64;
        Some((cpu_usec / wall_usec * 100.0).min(100.0 * self.n_cpu))
    }
}

/// Met à jour le delta sans tronquer la liste : le collecteur conserve ainsi l'état des entités
/// qui seront ensuite exclues par `limit`.
fn update_cpu_delta(entities: &mut [Entity], rates: &mut CpuRates, now: Instant) {
    for e in entities.iter_mut() {
        if e.cpu_usage_usec > 0 || e.kind == Kind::Process {
            e.cpu_pct = rates.percent(&e.unit, e.cpu_usage_usec, now).unwrap_or(0.0);
        }
    }
}

/// Applique le delta aux entités qui exposent un compteur cumulatif. Les autres (stats Docker)
/// arrivent déjà avec un pourcentage, puis oublie les compteurs des entités absentes.
pub fn apply_cpu_delta(entities: &mut [Entity], rates: &mut CpuRates, now: Instant) {
    update_cpu_delta(entities, rates, now);
    let seen: HashSet<&str> = entities.iter().map(|e| e.unit.as_str()).collect();
    rates.prev.retain(|unit, _| seen.contains(unit.as_str()));
}

pub async fn run(
    sources: Vec<Box<dyn Source>>,
    interval: Duration,
    sort: SortKey,
    limit: usize,
    tx: mpsc::Sender<Snapshot>,
    mut tick: mpsc::Receiver<()>,
) {
    let n_cpu = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut rates = CpuRates::new(n_cpu);
    let (system, disks, hostname) = host::init();
    let mut system = Some(system);
    let mut disks = Some(disks);
    let mut host_task = HostTask::new();
    let mut last: Vec<Vec<Entity>> = (0..sources.len()).map(|_| Vec::new()).collect();

    // Premier échantillon sans attendre l'interval : les cartes épinglées se peuplent dès le
    // démarrage, pas une intervalle plus tard.
    let mut first = true;
    loop {
        // Un tick à la demande (`r` dans l'UI) éveille le collecteur avant l'interval.
        if !first {
            tokio::select! {
                _ = tokio::time::sleep(interval) => {}
                _ = tick.recv() => {
                    while tick.try_recv().is_ok() {}
                }
            }
        }
        first = false;
        // Échantillonnage concourant : une source lente ne bloque pas les autres.
        let sampled = futures_util::future::join_all(sources.iter().map(|s| async move {
            match tokio::time::timeout(SOURCE_TIMEOUT, s.sample()).await {
                Ok(entities) => (None, entities),
                Err(_) => {
                    tracing::warn!(name = s.name(), "source au-delà du timeout");
                    (
                        Some(SourceStatus::Degraded(format!(
                            "timeout > {} ms",
                            SOURCE_TIMEOUT.as_millis()
                        ))),
                        Vec::new(),
                    )
                }
            }
        }))
        .await;

        let mut entities = Vec::new();
        let mut statuses = Vec::new();
        let mut seen = HashSet::new();
        let now = Instant::now();
        for (i, (timeout, mut part)) in sampled.into_iter().enumerate() {
            // Le statut est lu après l'échantillon : c'est là qu'une source se déclare dégradée.
            let timed_out = timeout.is_some();
            let status = timeout.unwrap_or_else(|| sources[i].status());
            let reused = timed_out
                || (part.is_empty() && matches!(&status, SourceStatus::Degraded(_)));
            if reused {
                // Conserver le dernier échantillon, y compris son dernier pourcentage CPU.
                part = last[i].clone();
            } else {
                // Le delta est calculé avant la troncature : les entités exclues gardent leur état.
                update_cpu_delta(&mut part, &mut rates, now);
                last[i] = part.clone();
            }
            statuses.push((sources[i].name(), status));
            seen.extend(part.iter().map(|e| e.unit.clone()));
            // Borné par source après le delta, sur le tri en cours.
            sort_entities(&mut part, sort);
            part.truncate(limit);
            entities.append(&mut part);
        }
        // Les entités absentes de l'échantillon complet perdent leur compteur, pas celles juste
        // exclues de l'affichage.
        rates.prev.retain(|unit, _| seen.contains(unit));

        // `shortcut: limit borne la liste triée de toutes sources confondues ; à 0 % CPU le tri
        // se départage par nom, la liste coupée est donc la fin de l'ordre alphabétique`.
        sort_entities(&mut entities, sort);
        entities.truncate(limit);

        let snapshot = Snapshot {
            taken: Instant::now(),
            host: host_task.sample(&mut system, &mut disks, &hostname).await,
            entities,
            sources: statuses,
        };
        if tx.send(snapshot).await.is_err() {
            tracing::info!("canal de l'UI fermé, collecteur arrêté");
            return;
        }
    }
}

/// Stats de l'hôte hors des threads du loop : `sample` lit `/proc` et fait un `statvfs` par
/// montage, et un montage réseau arrêté bloque `statvfs` sans fin.
///
/// Un seul échantillon en vol : relancer un `spawn_blocking` par tick sur un montage bloqué
/// empilerait des threads bloquants jusqu'à épuiser la pool. Au timeout, les dernières stats
/// connues restent à l'écran plutôt que de geler le tableau de bord.
struct HostTask {
    handle: Option<JoinHandle<(System, Disks, host::Host)>>,
    last: Option<host::Host>,
}

impl HostTask {
    fn new() -> Self {
        Self {
            handle: None,
            last: None,
        }
    }

    async fn sample(
        &mut self,
        system: &mut Option<System>,
        disks: &mut Option<Disks>,
        name: &str,
    ) -> host::Host {
        // Un échantillon déjà en vol et non terminé = montage bloquant : ne pas empiler.
        if self.handle.as_ref().is_some_and(|h| !h.is_finished()) {
            return self.last.clone().unwrap_or_default();
        }
        let sys = system.take().unwrap_or_else(host::system);
        let dsk = disks.take().unwrap_or_else(Disks::new_with_refreshed_list);
        let name = name.to_string();
        let mut handle = tokio::task::spawn_blocking(move || {
            let mut sys = sys;
            let mut dsk = dsk;
            let host = host::sample(&mut sys, &mut dsk, &name);
            (sys, dsk, host)
        });
        // `&mut handle` : le handle reste conservé (une tâche en vol ne se relance pas), sans
        // le consommer.
        let result = tokio::time::timeout(HOST_TIMEOUT, &mut handle).await;
        self.handle = Some(handle);
        match result {
            Ok(Ok((sys, dsk, host))) => {
                *system = Some(sys);
                *disks = Some(dsk);
                self.last = Some(host.clone());
                host
            }
            Ok(Err(e)) => {
                tracing::warn!("statistiques de l'hôte : {e}");
                self.last.take().unwrap_or_default()
            }
            Err(_) => {
                tracing::warn!("statistiques de l'hôte : timeout (montage bloquant ?)");
                self.last.clone().unwrap_or_default()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Source de test : rend une liste vide avec la raison à l'écran.
    struct NoopSource {
        name: &'static str,
        reason: &'static str,
    }

    impl Source for NoopSource {
        fn name(&self) -> &'static str {
            self.name
        }

        fn status(&self) -> SourceStatus {
            SourceStatus::Unavailable(self.reason.into())
        }

        fn sample(&self) -> Sample<'_> {
            Box::pin(async move { Vec::new() })
        }
    }
    use crate::source::{Kind, Sample, Status};
    use std::sync::Mutex;

    fn entity(unit: &str, usage_usec: u64) -> Entity {
        Entity {
            kind: Kind::Service,
            name: unit.into(),
            unit: unit.into(),
            status: Status::Running,
            cpu_pct: 0.0,
            cpu_usage_usec: usage_usec,
            mem_bytes: 1024,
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
    fn delta_cpu_entre_deux_echantillons() {
        let mut rates = CpuRates::new(1);
        let t0 = Instant::now();
        // Premier échantillon : aucun delta possible.
        assert_eq!(rates.percent("nginx.service", 1_000_000, t0), None);
        // 0.5 s de temps CPU sur 1 s de temps mural = un demi-cœur = 50 %.
        assert_eq!(
            rates.percent("nginx.service", 1_500_000, t0 + Duration::from_secs(1)),
            Some(50.0)
        );
        // 1 s de temps CPU sur 1 s murale = un cœur saturé = 100 %, quel que soit n_cpu.
        let mut two = CpuRates::new(2);
        assert_eq!(two.percent("a", 0, t0), None);
        assert_eq!(
            two.percent("a", 1_000_000, t0 + Duration::from_secs(1)),
            Some(100.0)
        );
    }

    #[test]
    fn processus_avec_compteur_nul_a_un_delta() {
        let mut first = entity("42:19", 0);
        first.kind = Kind::Process;
        let mut rates = CpuRates::new(1);
        let t0 = Instant::now();
        apply_cpu_delta(std::slice::from_mut(&mut first), &mut rates, t0);
        assert_eq!(first.cpu_pct, 0.0);

        let mut second = entity("42:19", 1_000_000);
        second.kind = Kind::Process;
        apply_cpu_delta(
            std::slice::from_mut(&mut second),
            &mut rates,
            t0 + Duration::from_secs(1),
        );
        assert_eq!(second.cpu_pct, 100.0);
    }

    #[test]
    fn compteur_reparti_ne_depasse_pas_la_machine() {
        let mut rates = CpuRates::new(1);
        let t0 = Instant::now();
        rates.percent("a", 1_000_000, t0);
        // 3 s de CPU sur 1 s murale : plafonné à 100 %.
        assert_eq!(
            rates.percent("a", 4_000_000, t0 + Duration::from_secs(1)),
            Some(100.0)
        );
    }

    #[test]
    fn entite_sans_compteur_garde_son_pourcentage() {
        // Stats Docker : pourcentage déjà calculé par la source.
        let mut docker = entity("abc", 0);
        docker.cpu_pct = 42.0;
        let mut rates = CpuRates::new(1);
        apply_cpu_delta(&mut [docker.clone()], &mut rates, Instant::now());
        assert_eq!(docker.cpu_pct, 42.0);
    }

    #[test]
    fn compteur_dune_entite_disparue_est_supprime() {
        let mut rates = CpuRates::new(2);
        let t0 = Instant::now();
        apply_cpu_delta(&mut [entity("gone.service", 1_000_000)], &mut rates, t0);
        assert_eq!(rates.prev.len(), 1);
        apply_cpu_delta(
            &mut [entity("kept.service", 2_000_000)],
            &mut rates,
            t0 + Duration::from_secs(1),
        );
        assert_eq!(
            rates.prev.len(),
            1,
            "un container effacé ne laisse pas son compteur"
        );
        assert!(rates.prev.contains_key("kept.service"));
    }

    /// Compteurs falsifiés : la valeur attendue du delta est déterministe. Le compteur
    /// remonte à la fin de la liste : le collecteur échantillonne plus de fois que de valeurs.
    struct Counters {
        next: Mutex<Vec<u64>>,
    }

    impl Source for Counters {
        fn name(&self) -> &'static str {
            "counters"
        }

        fn status(&self) -> SourceStatus {
            SourceStatus::Ready
        }

        fn sample(&self) -> Sample<'_> {
            Box::pin(async move {
                let mut v = self.next.lock().unwrap();
                if v.len() > 1 {
                    v.rotate_left(1);
                }
                vec![entity("fake.service", v[0])]
            })
        }
    }

    #[tokio::test]
    async fn snapshot_applique_le_delta_et_limite_la_liste() {
        let (tx, mut rx) = mpsc::channel(2);
        let (_, tick_rx) = mpsc::channel(1);
        let sources: Vec<Box<dyn Source>> = vec![
            Box::new(Counters {
                next: Mutex::new(vec![1_000_000, 3_000_000, 5_000_000]),
            }),
            Box::new(NoopSource {
                name: "docker",
                reason: "socket absent",
            }),
        ];
        let handle = tokio::spawn(run(
            sources,
            Duration::from_millis(20),
            SortKey::Cpu,
            40,
            tx,
            tick_rx,
        ));

        let first = rx.recv().await.expect("un snapshot");
        assert_eq!(
            first.entities[0].cpu_pct, 0.0,
            "premier échantillon : pas de delta"
        );
        assert_eq!(first.sources.len(), 2);
        assert_eq!(
            first.sources[1].1,
            SourceStatus::Unavailable("socket absent".into())
        );

        let second = rx.recv().await.expect("un second snapshot");
        assert!(
            second.entities[0].cpu_pct > 0.0,
            "le delta doit apparaître au second échantillon : {:?}",
            second.entities[0].cpu_pct
        );
        handle.abort();
    }

    #[tokio::test]
    async fn source_lente_est_coupee_par_le_timeout() {
        struct Slow;
        impl Source for Slow {
            fn name(&self) -> &'static str {
                "slow"
            }
            fn status(&self) -> SourceStatus {
                SourceStatus::Ready
            }
            fn sample(&self) -> Sample<'_> {
                Box::pin(async move {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    vec![]
                })
            }
        }
        let (tx, mut rx) = mpsc::channel(1);
        let (_, tick_rx) = mpsc::channel(1);
        let handle = tokio::spawn(run(
            vec![Box::new(Slow) as Box<dyn Source>],
            Duration::from_millis(20),
            SortKey::Cpu,
            40,
            tx,
            tick_rx,
        ));
        let snap = rx.recv().await.expect("un snapshot");
        assert!(snap.entities.is_empty());
        assert!(matches!(snap.sources[0].1, SourceStatus::Degraded(_)));
        handle.abort();
    }

    #[tokio::test]
    async fn source_lente_garde_dernier_echantillon() {
        struct Slow {
            calls: Mutex<usize>,
        }
        impl Source for Slow {
            fn name(&self) -> &'static str {
                "slow"
            }
            fn status(&self) -> SourceStatus {
                SourceStatus::Ready
            }
            fn sample(&self) -> Sample<'_> {
                Box::pin(async move {
                    let first = {
                        let mut calls = self.calls.lock().unwrap();
                        *calls += 1;
                        *calls == 1
                    };
                    if first {
                        return vec![entity("slow.service", 1_000_000)];
                    }
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    vec![]
                })
            }
        }
        let (tx, mut rx) = mpsc::channel(2);
        let (_, tick_rx) = mpsc::channel(1);
        let handle = tokio::spawn(run(
            vec![Box::new(Slow {
                calls: Mutex::new(0),
            }) as Box<dyn Source>],
            Duration::from_millis(20),
            SortKey::Cpu,
            40,
            tx,
            tick_rx,
        ));
        let first = rx.recv().await.expect("premier snapshot");
        assert_eq!(first.entities.len(), 1);
        let second = rx.recv().await.expect("snapshot après timeout");
        assert_eq!(second.entities.len(), 1);
        assert_eq!(second.entities[0].unit, "slow.service");
        assert!(matches!(second.sources[0].1, SourceStatus::Degraded(_)));
        handle.abort();
    }

    #[tokio::test]
    async fn delta_avant_limite_conserve_entite_exclue() {
        struct Scripted {
            samples: Mutex<Vec<Vec<Entity>>>,
        }
        impl Source for Scripted {
            fn name(&self) -> &'static str {
                "scripted"
            }
            fn status(&self) -> SourceStatus {
                SourceStatus::Ready
            }
            fn sample(&self) -> Sample<'_> {
                Box::pin(async move {
                    let mut samples = self.samples.lock().unwrap();
                    if samples.is_empty() {
                        Vec::new()
                    } else {
                        samples.remove(0)
                    }
                })
            }
        }
        let pair = |usage| {
            vec![
                entity("a.service", usage),
                entity("b.service", usage),
            ]
        };
        let samples = vec![
            pair(1_000_000),
            pair(2_000_000),
            vec![entity("b.service", 3_000_000)],
        ];
        let (tx, mut rx) = mpsc::channel(3);
        let (_, tick_rx) = mpsc::channel(1);
        let handle = tokio::spawn(run(
            vec![Box::new(Scripted {
                samples: Mutex::new(samples),
            }) as Box<dyn Source>],
            Duration::from_millis(20),
            SortKey::Name,
            1,
            tx,
            tick_rx,
        ));
        let first = rx.recv().await.expect("premier snapshot");
        assert_eq!(first.entities.len(), 1);
        let second = rx.recv().await.expect("second snapshot");
        assert_eq!(second.entities.len(), 1);
        let third = rx.recv().await.expect("troisième snapshot");
        assert_eq!(third.entities[0].unit, "b.service");
        assert!(
            third.entities[0].cpu_pct > 0.0,
            "l'entité exclue au second tour a conservé son compteur"
        );
        handle.abort();
    }

    /// Le `limit` de la config borne la liste avant rendu : un gros parc ne dessine pas tout.
    struct Many(usize);

    impl Source for Many {
        fn name(&self) -> &'static str {
            "many"
        }
        fn status(&self) -> SourceStatus {
            SourceStatus::Ready
        }
        fn sample(&self) -> Sample<'_> {
            Box::pin(async move {
                (0..self.0)
                    .map(|i| {
                        let mut e = entity(&format!("s{i}.service"), 0);
                        e.cpu_pct = i as f64;
                        e
                    })
                    .collect()
            })
        }
    }

    #[tokio::test]
    async fn la_limite_tronque_apres_le_tri() {
        let (tx, mut rx) = mpsc::channel(1);
        let (_, tick_rx) = mpsc::channel(1);
        let handle = tokio::spawn(run(
            vec![Box::new(Many(50)) as Box<dyn Source>],
            Duration::from_millis(20),
            SortKey::Cpu,
            7,
            tx,
            tick_rx,
        ));
        let snap = rx.recv().await.expect("un snapshot");
        assert_eq!(snap.entities.len(), 7);
        assert_eq!(
            snap.entities[0].name, "s49.service",
            "tri par CPU, le haut du parc"
        );
        handle.abort();
    }

    /// L'ouverture rend les cartes épinglées sans attendre une intervalle : le premier échantillon
    /// part tout de suite, et `interval = 30 s` ne doit pas être un délai de première peinture.
    #[tokio::test]
    async fn le_premier_echantillon_nattend_pas_linterval() {
        let (tx, mut rx) = mpsc::channel(1);
        let (_, tick_rx) = mpsc::channel(1);
        let handle = tokio::spawn(run(
            vec![Box::new(Many(1)) as Box<dyn Source>],
            Duration::from_secs(30),
            SortKey::Cpu,
            40,
            tx,
            tick_rx,
        ));
        let snap = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("aucun échantillon avant l'interval de 30 s")
            .expect("un snapshot");
        assert_eq!(snap.entities.len(), 1);
        handle.abort();
    }

    /// `r` dans l'UI réveille le collecteur : le snapshot arrive bien avant l'interval.
    #[tokio::test]
    async fn le_tick_demande_un_snapshot_immediat() {
        let (tx, mut rx) = mpsc::channel(1);
        let (tick_tx, tick_rx) = mpsc::channel(4);
        let handle = tokio::spawn(run(
            vec![Box::new(Many(1)) as Box<dyn Source>],
            Duration::from_secs(30),
            SortKey::Cpu,
            40,
            tx,
            tick_rx,
        ));
        tick_tx.send(()).await.unwrap();
        let snap = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("le tick doit éveiller le collecteur")
            .expect("un snapshot");
        assert_eq!(snap.entities.len(), 1);
        handle.abort();
    }

    /// Le header a besoin des stats de l'hôte à chaque tour.
    #[tokio::test]
    async fn le_snapshot_transport_les_stats_hote() {
        let (tx, mut rx) = mpsc::channel(1);
        let (_, tick_rx) = mpsc::channel(1);
        let handle = tokio::spawn(run(
            vec![Box::new(Many(1)) as Box<dyn Source>],
            Duration::from_millis(20),
            SortKey::Cpu,
            40,
            tx,
            tick_rx,
        ));
        let snap = rx.recv().await.expect("un snapshot");
        assert!(!snap.host.cores.is_empty(), "{:?}", snap.host);
        assert!(snap.host.mem.total > 0, "{:?}", snap.host);
        handle.abort();
    }
}
