//! Stats de l'hôte pour le header : load, CPU par cœur, RAM, swap, disque, uptime.
//!
//! Échantillonné par le collecteur (I/O), transporté par `Snapshot` : `ui` ne fait jamais
//! d'I/O (Architecture.md). sysinfo lit `/proc` et `statvfs`, que du fichier.

use std::path::Path;

use sysinfo::{CpuRefreshKind, Disks, MemoryRefreshKind, RefreshKind, System};

#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct Mem {
    pub used: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct Disk {
    pub used: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
pub struct Host {
    /// Vide = la machine ne dit rien (`/proc` absent) : le header affiche « hôte inconnu ».
    pub name: String,
    pub uptime_secs: u64,
    pub load: [f64; 3],
    /// Un pourcentage par cœur (échelle par cœur, la même que celle des entités).
    pub cores: Vec<f32>,
    pub cpu_total: f32,
    pub mem: Mem,
    pub swap: Mem,
    pub disk: Disk,
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Le `System` vit dans le collecteur entre les tours : un pourcentage CPU a besoin de la
/// mesure précédente, comme le delta du collecteur pour les entités.
pub fn init() -> (System, String) {
    (
        System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::nothing().with_cpu_usage())
                .with_memory(MemoryRefreshKind::nothing().with_ram().with_swap()),
        ),
        hostname(),
    )
}

pub fn sample(system: &mut System, name: &str) -> Host {
    system.refresh_cpu_specifics(CpuRefreshKind::nothing().with_cpu_usage());
    system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram().with_swap());

    let mut disks = Disks::new_with_refreshed_list();
    disks.refresh(false);
    // Le disque du serveur = celui qui porte « / ». Les montages séparés sont pour le détail
    // par entité, hors périmètre v0.
    let disk = disks
        .list()
        .iter()
        .find(|d| d.mount_point() == Path::new("/"))
        .map(|d| Disk {
            total: d.total_space(),
            used: d.total_space().saturating_sub(d.available_space()),
        })
        .unwrap_or_default();

    let load = System::load_average();
    Host {
        name: name.to_string(),
        uptime_secs: System::uptime(),
        load: [load.one, load.five, load.fifteen],
        cores: system.cpus().iter().map(|c| c.cpu_usage()).collect(),
        cpu_total: system.global_cpu_usage(),
        mem: Mem {
            used: system.used_memory(),
            total: system.total_memory(),
        },
        swap: Mem {
            used: system.used_swap(),
            total: system.total_swap(),
        },
        disk,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn echantillon_sur_la_machine_courante() {
        let (mut system, name) = init();
        // Le CPU a besoin de deux mesures : sysinfo demande un intervalle, le collecteur a
        // son tick (>= 50 ms) bien au-delà.
        std::thread::sleep(Duration::from_millis(250));
        let host = sample(&mut system, &name);
        assert!(host.mem.total > 0, "{host:?}");
        assert!(!host.cores.is_empty(), "{host:?}");
        // Un sandbox peut ne montrer aucun montage exploitable : le header affiche alors « - ».
        if host.disk.total == 0 {
            assert_eq!(host.disk.used, 0, "{host:?}");
        } else {
            assert!(host.disk.used <= host.disk.total, "{host:?}");
        }
        assert!(host.uptime_secs > 0);
        assert!(
            host.cpu_total >= 0.0 && host.cpu_total <= 100.0,
            "{:?}",
            host.cpu_total
        );
    }

    #[test]
    fn hostname_lu_ou_repli() {
        let (_, name) = init();
        match std::fs::read_to_string("/proc/sys/kernel/hostname") {
            Ok(s) => assert_eq!(name, s.trim()),
            Err(_) => assert!(name.is_empty(), "repli = vide, jamais de panique"),
        }
    }
}
