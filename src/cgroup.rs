//! Lecture des cgroups v2 : RAM et CPU des unités systemd ET des containers.
//! C'est la voie principale de Architecture.md : un seul walker de fichiers, aucune D-Bus,
//! aucun daemon.

use std::path::{Path, PathBuf};

use crate::source::SourceStatus;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CgroupStats {
    pub mem_bytes: u64,
    /// Compteur cumulatif : le % CPU se calcule par delta dans le collecteur.
    pub cpu_usage_usec: u64,
    pub pids: u32,
    /// Octets écrits cumulatifs (`io.stat` / `/proc/<pid>/io`). `None` : controller blkio désactivé.
    pub write_bytes: Option<u64>,
}

/// `/sys/fs/cgroup/cgroup.controllers` n'existe qu'en hiérarchie unifiée (v2).
pub fn detect_v2(root: &Path) -> bool {
    root.join("cgroup.controllers").is_file()
}

/// Statut de la hiérarchie, à afficher tel quel à l'écran.
pub fn status(root: &Path) -> SourceStatus {
    if detect_v2(root) {
        SourceStatus::Ready
    } else {
        SourceStatus::Degraded("cgroup v1 : statistiques non lues".into())
    }
}

/// Unité systemd -> candidats d'emplacement (système, puis session de l'utilisateur).
pub fn systemd_candidates(root: &Path, unit: &str) -> Vec<PathBuf> {
    vec![
        root.join("system.slice").join(unit),
        root.join("user.slice").join(unit),
    ]
}

/// Container -> candidats d'emplacement selon le driver de cgroup.
/// `shortcut: pilotes cgroupfs/libpod couverts grossièrement, à préciser si un parc concerné existe`.
pub fn container_candidates(root: &Path, id: &str) -> Vec<PathBuf> {
    let scope = format!("libpod-{id}.scope");
    let mut bases = vec![
        root.join("system.slice").join(format!("docker-{id}.scope")),
        root.join("docker").join(id),
        // Podman rootful (cgroup v2, pilote systemd) : `<id>` chez podman ≤ 3, `libpod-<id>.scope` après.
        root.join("libpod-parent").join(id),
        root.join("libpod").join(id),
        root.join("libpod-parent").join(&scope),
        root.join("libpod").join(&scope),
    ];
    if let Some(uid) = current_uid() {
        bases.extend(rootless_bases(root, uid, id));
    }
    // crun pose les processus du container dans un sous-cgroup `container/` : c'est là que
    // `cpu.stat` et `memory.current` comptent, le scope au-dessus reste à 0. D'où le fils d'abord.
    bases
        .into_iter()
        .flat_map(|b| [b.join("container"), b])
        .collect()
}

/// Chemin fourni par systemd ou `/proc/<pid>/cgroup`, relatif à `root`.
/// Un chemin absolu est interprété sous `root`, jamais comme un chemin hôte absolu.
pub fn control_group_path(root: &Path, path: &str) -> Option<PathBuf> {
    let relative = path.trim_start_matches('/');
    if relative.is_empty() || relative.split('/').any(|part| part == "..") {
        return None;
    }
    Some(root.join(relative))
}

/// Stats d'un container : le cgroup du PID est prioritaire. Si `/proc/<pid>/cgroup`
/// est lisible mais ne fournit pas de chemin v2 valide, aucun candidat deviné n'est utilisé.
pub fn container_stats(
    proc_root: &Path,
    cgroup_root: &Path,
    id: &str,
    pid: Option<i64>,
) -> Option<CgroupStats> {
    if let Some(pid) = pid
        .and_then(|pid| u32::try_from(pid).ok())
        .filter(|pid| *pid > 0)
    {
        if let Ok(text) = std::fs::read_to_string(
            proc_root.join(pid.to_string()).join("cgroup"),
        ) {
            let Some(path) = text.lines().find_map(|line| line.strip_prefix("0::")) else {
                return None;
            };
            let Some(dir) = control_group_path(cgroup_root, path) else {
                return None;
            };
            return stats_for(vec![dir]);
        }
    }
    stats_for(container_candidates(cgroup_root, id))
}

/// Les emplacements du slice de l'utilisateur, du plus récent (podman ≥ 4) au plus ancien.
fn rootless_bases(root: &Path, uid: u32, id: &str) -> Vec<PathBuf> {
    let base = root
        .join("user.slice")
        .join(format!("user-{uid}.slice"))
        .join(format!("user@{uid}.service"));
    let pod = format!("libpod-{id}.pod");
    let scope = format!("libpod-{id}.scope");
    vec![
        base.join("user.slice").join(&scope),
        base.join("app.slice").join(&scope),
        base.join("app.slice").join(&pod),
        base.join("app").join(&pod),
    ]
}

/// Le uid courant, lu dans `$XDG_RUNTIME_DIR` (`/run/user/1000`) : c'est celui de la session
/// systemd, donc de `podman.socket`. Absent hors session : l'API `stats` prend le relais.
fn current_uid() -> Option<u32> {
    uid_from_runtime_dir(std::env::var_os("XDG_RUNTIME_DIR").as_deref())
}

fn uid_from_runtime_dir(dir: Option<&std::ffi::OsStr>) -> Option<u32> {
    dir.and_then(|dir| Path::new(dir).file_name())
        .and_then(|tail| tail.to_string_lossy().parse().ok())
}

/// `cpu.stat` : `usage_usec 12345` (+ user_usec/system_usec, ignorés).
fn parse_usage_usec(text: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let mut it = line.split_whitespace();
        match (it.next(), it.next()) {
            (Some("usage_usec"), Some(v)) => v.parse().ok(),
            _ => None,
        }
    })
}

/// `io.stat` : somme des `wbytes=` de toutes les lignes (tous les périphériques du cgroup).
pub fn parse_wbytes(text: &str) -> Option<u64> {
    let mut total = 0u64;
    let mut found = false;
    for line in text.lines() {
        for field in line.split_whitespace() {
            if let Some(v) = field.strip_prefix("wbytes=") {
                if let Ok(n) = v.parse::<u64>() {
                    total += n;
                    found = true;
                }
            }
        }
    }
    found.then_some(total)
}

fn read_number(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Lit `memory.current`, `cpu.stat`, `pids.current`, `io.stat`. `None` si le cgroup est incomplet
/// (cgroup de très création, unités en cours d'arrêt).
pub fn read_stats(dir: &Path) -> Option<CgroupStats> {
    let mem_bytes = read_number(&dir.join("memory.current"))?;
    let cpu_usage_usec = parse_usage_usec(&std::fs::read_to_string(dir.join("cpu.stat")).ok()?)?;
    // pids.current peut manquer (controller pids désactivé) : 0 est un résultat valide.
    let pids = read_number(&dir.join("pids.current")).unwrap_or(0);
    let write_bytes = std::fs::read_to_string(dir.join("io.stat"))
        .ok()
        .and_then(|t| parse_wbytes(&t));
    Some(CgroupStats {
        mem_bytes,
        cpu_usage_usec,
        pids: pids as u32,
        write_bytes,
    })
}

/// Le premier emplacement qui existe, puis sa lecture : `None` si aucun cgroup ne correspond.
pub fn stats_for(candidates: Vec<PathBuf>) -> Option<CgroupStats> {
    candidates
        .into_iter()
        .find(|p| p.is_dir())
        .and_then(|dir| read_stats(&dir))
}

const USER_HZ: u64 = 100;
const TICK_USEC: u64 = 1_000_000 / USER_HZ;

/// Repli cgroup v1 (et unités sans cgroup lisible) : `VmRSS` et ticks CPU du PID principal.
/// `shortcut: un seul PID, pas la somme du cgroup ; à remplacer si un parc concerné existe`.
pub fn proc_stats(proc_root: &Path, pid: u32) -> Option<CgroupStats> {
    if pid == 0 {
        return None;
    }
    let dir = proc_root.join(pid.to_string());
    let status = std::fs::read_to_string(dir.join("status")).ok()?;
    let rss_kb = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|v| v.parse::<u64>().ok())?;
    let ticks = parse_ticks(&std::fs::read_to_string(dir.join("stat")).ok()?)?;
    // `write_bytes` + `cancelled_write_bytes` : l'annulé compte pour moins d'écriture.
    let io = std::fs::read_to_string(dir.join("io")).ok();
    // `write_bytes` - `cancelled_write_bytes` : l'annulé compte pour moins d'écriture.
    let write_bytes = io.as_deref().and_then(|text| {
        let write = sum_pairs(text, "write_bytes")?;
        let cancelled = sum_pairs(text, "cancelled_write_bytes").unwrap_or(0);
        Some(write.saturating_sub(cancelled))
    });
    Some(CgroupStats {
        mem_bytes: rss_kb * 1024,
        cpu_usage_usec: ticks * TICK_USEC,
        pids: 1,
        write_bytes,
    })
}

/// Somme des valeurs de `key` dans un fichier « clé valeur » par ligne (`/proc/<pid>/io`).
/// Une valeur qui ne se lit pas donne `None` : rien n'est compté à moitié.
fn sum_pairs(text: &str, key: &str) -> Option<u64> {
    let mut total = 0u64;
    let mut found = false;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if let (Some(k), Some(v)) = (it.next(), it.next()) {
            if k == key {
                total += v.parse::<u64>().ok()?;
                found = true;
            }
        }
    }
    found.then_some(total)
}

/// `utime` (champ 14) et `stime` (champ 15) de `/proc/<pid>/stat`, en ticks.
fn parse_ticks(stat: &str) -> Option<u64> {
    // Le champ `comm` est entre parenthèses et peut contenir des espaces et des parenthèses.
    let tail = stat.rsplit_once(')')?.1;
    let mut fields = tail.split_whitespace();
    for _ in 0..11 {
        fields.next()?;
    }
    let utime: u64 = fields.next()?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime + stime)
}

#[cfg(test)]
fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("cgroup")
}

#[cfg(test)]
fn proc_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("proc")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecte_v2() {
        assert!(detect_v2(&fixture()));
        assert!(!detect_v2(&fixture().join("system.slice")));
    }

    #[test]
    fn chemin_unite_systemd() {
        let c = systemd_candidates(Path::new("/sys/fs/cgroup"), "nginx.service");
        assert_eq!(
            c,
            [
                PathBuf::from("/sys/fs/cgroup/system.slice/nginx.service"),
                PathBuf::from("/sys/fs/cgroup/user.slice/nginx.service"),
            ]
        );
    }

    #[test]
    fn chemin_container_driver_systemd() {
        let c = container_candidates(Path::new("/sys/fs/cgroup"), "abc123");
        assert_eq!(
            c[0],
            PathBuf::from("/sys/fs/cgroup/system.slice/docker-abc123.scope/container"),
            "le sous-cgroup de crun est cherché avant le scope"
        );
        assert!(
            c.contains(&PathBuf::from("/sys/fs/cgroup/libpod/abc123")),
            "Podman rootful, podman ≤ 3"
        );
        assert!(
            c.contains(&PathBuf::from(
                "/sys/fs/cgroup/libpod-parent/libpod-abc123.scope"
            )),
            "Podman rootful, podman ≥ 4"
        );
    }

    #[test]
    fn control_group_absolu_est_rebase_et_traversal_refuse() {
        let root = fixture();
        assert_eq!(
            control_group_path(&root, "/system.slice/nginx.service"),
            Some(root.join("system.slice/nginx.service"))
        );
        assert_eq!(control_group_path(&root, "../outside"), None);
    }

    #[test]
    fn container_pid_fournit_le_chemin_exact() {
        let s = container_stats(&proc_fixture(), &fixture(), "abc123", Some(42)).unwrap();
        assert_eq!(s.mem_bytes, 36_700_160);
        assert_eq!(s.cpu_usage_usec, 4_812_300);
    }

    #[test]
    fn chemin_container_podman_rootless() {
        let base = "/sys/fs/cgroup/user.slice/user-1000.slice/user@1000.service";
        assert_eq!(
            rootless_bases(Path::new("/sys/fs/cgroup"), 1000, "abc123"),
            [
                PathBuf::from(format!("{base}/user.slice/libpod-abc123.scope")),
                PathBuf::from(format!("{base}/app.slice/libpod-abc123.scope")),
                PathBuf::from(format!("{base}/app.slice/libpod-abc123.pod")),
                PathBuf::from(format!("{base}/app/libpod-abc123.pod")),
            ]
        );
        use std::ffi::OsStr;
        assert_eq!(
            uid_from_runtime_dir(Some(OsStr::new("run/user/1000"))),
            Some(1000)
        );
        assert_eq!(
            uid_from_runtime_dir(None),
            None,
            "hors session systemd : repli sur l'API stats"
        );
        assert_eq!(uid_from_runtime_dir(Some(OsStr::new("/run/user"))), None);
    }

    #[test]
    fn podman_rootless_est_lu_dans_son_sous_cgroup() {
        // Le cas de la machine réelle : podman ≥ 4 rootless, `…/user.slice/libpod-<id>.scope/container`.
        // Sans ce chemin, les cartes restent à 0 et la source appelle une API qui répond mal.
        let root = std::env::temp_dir().join("dashtop-cgroup-podman");
        let dirs = rootless_bases(&root, 1000, "abc123");
        let container = dirs[0].join("container");
        std::fs::create_dir_all(&container).unwrap();
        std::fs::write(container.join("memory.current"), "4096\n").unwrap();
        std::fs::write(container.join("cpu.stat"), "usage_usec 1234\n").unwrap();
        std::fs::write(container.join("pids.current"), "7\n").unwrap();

        let dirs = dirs
            .into_iter()
            .flat_map(|b| [b.join("container"), b])
            .collect();
        let s = stats_for(dirs).unwrap();
        assert_eq!((s.mem_bytes, s.cpu_usage_usec, s.pids), (4096, 1234, 7));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn lit_les_trois_compteurs() {
        let s = read_stats(&fixture().join("system.slice/nginx.service")).unwrap();
        assert_eq!(s.mem_bytes, 36_700_160);
        assert_eq!(s.cpu_usage_usec, 4_812_300);
        assert_eq!(s.pids, 4);
    }

    #[test]
    fn ignore_les_autres_lignes_de_cpu_stat() {
        assert_eq!(
            parse_usage_usec("user_usec 10\nsystem_usec 2\nusage_usec 99\n"),
            Some(99)
        );
        assert_eq!(parse_usage_usec("core_cost 5"), None);
    }

    #[test]
    fn cgroup_incomplet_est_none() {
        assert!(read_stats(&fixture().join("system.slice/incomplet.service")).is_none());
    }

    #[test]
    fn pids_absent_vaut_zero() {
        let s = read_stats(&fixture().join("system.slice/sans-pids.service")).unwrap();
        assert_eq!(s.pids, 0);
    }

    #[test]
    fn localise_le_premier_chemin_existant() {
        let dir = stats_for(systemd_candidates(&fixture(), "nginx.service"));
        assert!(dir.is_some());
        assert!(stats_for(systemd_candidates(&fixture(), "absent.service")).is_none());
    }

    #[test]
    fn repli_proc_sur_le_pid_principal() {
        let s = proc_stats(&proc_fixture(), 42).unwrap();
        assert_eq!(s.mem_bytes, 1234 * 1024);
        // 250 + 120 ticks à 100 Hz = 370 * 10 000 usec.
        assert_eq!(s.cpu_usage_usec, 3_700_000);
    }

    #[test]
    fn repli_proc_ignore_pid_zero_et_stat_complexe() {
        assert!(proc_stats(&proc_fixture(), 0).is_none());
        // Le même contenu avec un nom de programme contenant des espaces et des parenthèses.
        assert_eq!(
            parse_ticks("42 (my (app) daemon) S 1 42 0 0 -1 0 0 0 0 0 250 120 0 0 20 0 4 0"),
            Some(370)
        );
        assert!(parse_ticks("42 (x) S 1 42").is_none());
    }
}
