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
    /// Ce que dashtop se coûte à lui-même (CPU, RAM, threads, pid, commande) : lu dans /proc/self.
    pub proc_cpu_pct: f64,
    pub proc_mem_bytes: u64,
    pub proc_threads: u64,
    pub proc_pid: u32,
    pub proc_cmd: String,
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Le processus dashtop, lu dans /proc/self : son CPU, sa RAM, ses threads, sa commande.
///
/// `shortcut: % CPU moyen depuis le démarrage du processus (utime+stime ÷ temps écoulé), pas
/// l'instantané de l'intervalle ; à deltaïser si le header doit suivre les pics.`
fn self_proc() -> (f64, u64, u64, String) {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    // Les 2 premiers champs sont `pid (comm)` : la commande peut contenir des espaces et des
    // parenthèses, on coupe après la dernière.
    let fields: Vec<&str> = match stat.rfind(')') {
        Some(i) => stat.get(i + 2..).unwrap_or_default().split(' ').collect(),
        None => Vec::new(),
    };
    // Numérotation de proc(5) : utime 14e, stime 15e, num_threads 20e, starttime 22e champ.
    let field = |n: usize| fields.get(n - 3).and_then(|s| s.parse::<f64>().ok());
    let (Some(utime), Some(stime), Some(start)) = (field(14), field(15), field(22)) else {
        return (0.0, 0, 0, String::new());
    };
    // USER_HZ vaut 100 sur toutes les architectures Linux ; la page de RSS vaut 4096 o (x86_64, arm64).
    let cpu_secs = (utime + stime) / 100.0;
    let elapsed = (System::uptime() as f64 - start / 100.0).max(1.0);
    let rss_pages = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split(' ').nth(1).and_then(|p| p.parse::<u64>().ok()))
        .unwrap_or(0);
    (
        cpu_secs / elapsed * 100.0,
        rss_pages * 4096,
        field(20).unwrap_or(0.0) as u64,
        std::fs::read_to_string("/proc/self/cmdline")
            .unwrap_or_default()
            .replace('\0', " "),
    )
}

/// Le `System` et la liste des `Disks` vivent dans le collecteur entre les tours : un pourcentage
/// CPU a besoin de la mesure précédente, comme le delta du collecteur pour les entités, et un
/// `statvfs` par montage à chaque tick coûte des milliers de syscalls sur un serveur bien monté.
pub fn system() -> System {
    System::new_with_specifics(
        RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing().with_cpu_usage())
            .with_memory(MemoryRefreshKind::nothing().with_ram().with_swap()),
    )
}

pub fn init() -> (System, Disks, String) {
    (system(), Disks::new_with_refreshed_list(), hostname())
}

pub fn sample(system: &mut System, disks: &mut Disks, name: &str) -> Host {
    system.refresh_cpu_specifics(CpuRefreshKind::nothing().with_cpu_usage());
    system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram().with_swap());

    // Un seul scan par tick : rescanne /proc/mounts, resurveille les montages existants et retire
    // ceux qui ont disparu (`remove_not_listed_disks = true`), comme un `new_with_refreshed_list`.
    disks.refresh(true);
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
    let (proc_cpu_pct, proc_mem_bytes, proc_threads, proc_cmd) = self_proc();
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
        proc_cpu_pct,
        proc_mem_bytes,
        proc_threads,
        proc_pid: std::process::id(),
        proc_cmd,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn le_processus_dashtop_se_mesure_lui_meme() {
        let (cpu, ram, threads, cmd) = self_proc();
        // Le binaire de test se lit lui-même : il a de la RAM et au moins un thread.
        assert!(ram > 100 * 1024, "{ram}");
        assert!(threads >= 1, "{threads}");
        assert!((0.0..=100.0).contains(&cpu), "{cpu}");
        assert!(!cmd.is_empty(), "{cmd}");
    }

    #[test]
    fn echantillon_sur_la_machine_courante() {
        let (mut system, mut disks, name) = init();
        // Le CPU a besoin de deux mesures : sysinfo demande un intervalle, le collecteur a
        // son tick (>= 50 ms) bien au-delà.
        std::thread::sleep(Duration::from_millis(250));
        let host = sample(&mut system, &mut disks, &name);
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
        let (_, _, name) = init();
        match std::fs::read_to_string("/proc/sys/kernel/hostname") {
            Ok(s) => assert_eq!(name, s.trim()),
            Err(_) => assert!(name.is_empty(), "repli = vide, jamais de panique"),
        }
    }
}
