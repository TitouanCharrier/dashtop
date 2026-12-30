//! Source des processus Linux via `/proc`, sans subprocess et sans nouvelle dépendance.
//! Le collecteur calcule le delta CPU ; cette source fournit les compteurs cumulatifs.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::source::{lock, Entity, Kind, Sample, Source, SourceStatus, Status};

/// `/proc/<pid>/stat` exprime les temps CPU en ticks USER_HZ.
/// `shortcut: USER_HZ = 100 sur Linux ; à remplacer par sysconf si l'hôte utilise une autre valeur`.
const USER_HZ: u64 = 100;
const TICK_USEC: u64 = 1_000_000 / USER_HZ;
/// Borne la commande affichée ; les arguments au-delà ne sont pas nécessaires à la carte.
const CMDLINE_MAX: u64 = 4096;
const COMMAND_DISPLAY_CHARS: usize = 120;

pub struct ProcessSource {
    pub proc_root: PathBuf,
    status: Mutex<SourceStatus>,
    in_flight: Arc<AtomicBool>,
}

impl Default for ProcessSource {
    fn default() -> Self {
        Self::new(PathBuf::from("/proc"))
    }
}

impl ProcessSource {
    pub fn new(proc_root: PathBuf) -> Self {
        Self {
            proc_root,
            status: Mutex::new(SourceStatus::Unavailable("non collecté".into())),
            in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    fn set_status(&self, status: SourceStatus) {
        *lock(&self.status) = status;
    }
}

impl Source for ProcessSource {
    fn name(&self) -> &'static str {
        "process"
    }

    fn status(&self) -> SourceStatus {
        lock(&self.status).clone()
    }

    fn sample(&self) -> Sample<'_> {
        if self.in_flight.swap(true, Ordering::AcqRel) {
            self.set_status(SourceStatus::Degraded("collecte /proc déjà en cours".into()));
            return Box::pin(async move { Vec::new() });
        }
        let root = self.proc_root.clone();
        let in_flight = self.in_flight.clone();
        let handle = tokio::task::spawn_blocking(move || {
            let _guard = InFlightGuard(in_flight);
            collect(&root)
        });
        Box::pin(async move {
            match handle.await {
                Ok((entities, status)) => {
                    self.set_status(status);
                    entities
                }
                Err(e) => {
                    self.set_status(SourceStatus::Degraded(format!("collecte /proc : {e}")));
                    Vec::new()
                }
            }
        })
    }
}

/// Relâche le drapeau même si la lecture panique ou si le futur est abandonné.
struct InFlightGuard(Arc<AtomicBool>);

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct ProcStat {
    state: char,
    comm: String,
    utime: u64,
    stime: u64,
    starttime: u64,
}

/// Les champs après `)` commencent à l'état (champ 3 de proc(5)). `rfind` gère une commande
/// contenant des espaces ou des parenthèses.
fn parse_stat(stat: &str) -> Option<ProcStat> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    if close <= open {
        return None;
    }
    let comm = stat.get(open + 1..close)?.to_string();
    let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    let field = |n: usize| fields.get(n - 3).and_then(|s| s.parse::<u64>().ok());
    Some(ProcStat {
        state: fields.first()?.chars().next()?,
        comm,
        utime: field(14)?,
        stime: field(15)?,
        starttime: field(22)?,
    })
}

fn status_of(state: char) -> Status {
    match state {
        'R' | 'S' | 'D' | 'I' => Status::Running,
        'T' | 't' => Status::Unknown,
        'Z' | 'X' => Status::Exited,
        _ => Status::Unknown,
    }
}

/// `VmRSS` est déjà exprimé en KiB dans `status` : pas d'hypothèse sur la taille d'une page.
fn rss_bytes(status: &str) -> Option<u64> {
    status.lines().find_map(|line| {
        let rest = line.strip_prefix("VmRSS:")?;
        let mut fields = rest.split_whitespace();
        let value = fields.next()?.parse::<u64>().ok()?;
        match fields.next()? {
            "kB" => Some(value.saturating_mul(1024)),
            _ => None,
        }
    })
}

fn read_text(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{} : {e}", path.display())),
    }
}

fn read_cmdline(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{} : {e}", path.display())),
    };
    let mut bytes = Vec::new();
    file.take(CMDLINE_MAX)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{} : {e}", path.display()))?;
    Ok(Some(bytes))
}

/// Commande lisible et bornée pour le titre, le picker et le JSON.
fn command_display(comm: &str, cmdline: Option<Vec<u8>>) -> String {
    let command = match cmdline {
        Some(bytes) if !bytes.is_empty() => String::from_utf8_lossy(&bytes).replace('\0', " "),
        _ => comm.to_string(),
    };
    let command: String = command
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let command = command.trim();
    let command = if command.is_empty() { comm } else { command };
    let mut display: String = command.chars().take(COMMAND_DISPLAY_CHARS).collect();
    if command.chars().count() > COMMAND_DISPLAY_CHARS {
        display.push('…');
    }
    display
}

fn process_entity(dir: &Path, pid: u32) -> Result<Option<Entity>, String> {
    let stat = match read_text(&dir.join("stat"))? {
        Some(stat) => stat,
        None => return Ok(None),
    };
    let stat = parse_stat(&stat)
        .ok_or_else(|| format!("{} : stat de processus invalide", dir.display()))?;
    let status = match read_text(&dir.join("status"))? {
        Some(status) => status,
        None => return Ok(None),
    };
    let mem_bytes = rss_bytes(&status)
        .ok_or_else(|| format!("{} : VmRSS absent", dir.display()))?;
    let cmdline = read_cmdline(&dir.join("cmdline"))?;
    let command = command_display(&stat.comm, cmdline);
    let ticks = stat.utime.saturating_add(stat.stime);
    let cpu_usage_usec = ticks.saturating_mul(TICK_USEC);
    Ok(Some(Entity {
        kind: Kind::Process,
        name: format!("{command} [{pid}]"),
        // Le temps de démarrage distingue deux processus qui réutilisent le même PID.
        unit: format!("{pid}:{}", stat.starttime),
        status: status_of(stat.state),
        cpu_pct: 0.0,
        cpu_usage_usec,
        mem_bytes,
        net_bytes: None,
        write_bytes: None,
        uptime: None,
        restarts: 0,
        exit: None,
        pids: 1,
        labels: Vec::new(),
        source: "process",
    }))
}

fn collect(root: &Path) -> (Vec<Entity>, SourceStatus) {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) => {
            return (
                Vec::new(),
                SourceStatus::Unavailable(format!("{} : {e}", root.display())),
            )
        }
    };
    let mut entities = Vec::new();
    let mut error = None;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                if error.is_none() {
                    error = Some(format!("{} : {e}", root.display()));
                }
                continue;
            }
        };
        let name = entry.file_name();
        let name = name.to_str().unwrap_or_default();
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        match process_entity(&entry.path(), pid) {
            Ok(Some(entity)) => entities.push(entity),
            Ok(None) => {}
            Err(reason) => {
                if error.is_none() {
                    error = Some(reason);
                }
            }
        }
    }
    let status = match error {
        Some(reason) => SourceStatus::Degraded(reason),
        None => SourceStatus::Ready,
    };
    (entities, status)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dashtop-process-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_process(root: &Path, pid: u32, starttime: u64) {
        let dir = root.join(pid.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let stat = format!(
            "{pid} (worker (test)) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 {starttime} 20 21 22 23 24"
        );
        std::fs::write(dir.join("stat"), stat).unwrap();
        std::fs::write(
            dir.join("status"),
            "Name:\tworker\nState:\tS (sleeping)\nVmRSS:\t25 kB\n",
        )
        .unwrap();
        std::fs::write(dir.join("cmdline"), b"worker\0--serve\0").unwrap();
    }

    #[test]
    fn stat_gestion_des_parentheses_et_compteurs() {
        let stat = "42 (worker (test)) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24";
        let parsed = parse_stat(stat).expect("stat lisible");
        assert_eq!(parsed.comm, "worker (test)");
        assert_eq!(parsed.state, 'S');
        assert_eq!(parsed.utime, 11);
        assert_eq!(parsed.stime, 12);
        assert_eq!(parsed.starttime, 19);
    }

    #[test]
    fn processus_a_identite_stable_cpu_et_ram() {
        let root = fixture("entity");
        write_process(&root, 42, 19);
        let entities = collect(&root).0;
        assert_eq!(entities.len(), 1);
        let e = &entities[0];
        assert_eq!(e.kind, Kind::Process);
        assert_eq!(e.name, "worker --serve [42]");
        assert_eq!(e.unit, "42:19");
        assert_eq!(e.cpu_usage_usec, 230_000);
        assert_eq!(e.mem_bytes, 25 * 1024);
        assert_eq!(e.source, "process");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn commande_est_bornee_et_nettoyee() {
        let command = command_display(
            "worker",
            Some(vec![b'a'; COMMAND_DISPLAY_CHARS + 10]),
        );
        assert_eq!(command.chars().count(), COMMAND_DISPLAY_CHARS + 1);
        assert!(command.ends_with('…'));

        let command = command_display("worker", Some(b"worker\0--serve\n".to_vec()));
        assert_eq!(command, "worker --serve");
    }

    #[test]
    fn vm_rss_absent_est_une_degradation_explicite() {
        let root = fixture("no-rss");
        write_process(&root, 42, 19);
        std::fs::write(
            root.join("42/status"),
            "Name:\tworker\nState:\tS (sleeping)\n",
        )
        .unwrap();
        let (entities, status) = collect(&root);
        assert!(entities.is_empty());
        assert!(matches!(status, SourceStatus::Degraded(_)));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reutilisation_du_pid_ne_reutilise_pas_la_cle() {
        let root = fixture("pid-reuse");
        write_process(&root, 42, 19);
        let first = collect(&root).0.remove(0);
        write_process(&root, 42, 20);
        let second = collect(&root).0.remove(0);
        assert_ne!(first.unit, second.unit);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn source_proc_est_lue_hors_du_rendu() {
        let root = fixture("sample");
        write_process(&root, 42, 19);
        let source = ProcessSource::new(root.clone());
        let entities = source.sample().await;
        assert_eq!(entities.len(), 1);
        assert!(matches!(source.status(), SourceStatus::Ready));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn proc_absent_est_une_degradation_explicite() {
        let root = std::env::temp_dir().join("dashtop-proc-absent-test");
        let (entities, status) = collect(&root);
        assert!(entities.is_empty());
        assert!(matches!(status, SourceStatus::Unavailable(_)));
    }
}
