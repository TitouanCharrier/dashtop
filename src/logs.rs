//! Logs à la demande : `journalctl` en subprocess (jamais lié, Architecture.md) et logs de
//! container via l'API. Tout est borné : nombre de lignes, durée, et le fils est tué si le
//! panneau est fermé avant la fin (`kill_on_drop`).
//!
//! Jamais lus par frame : un seul appel par ouverture de panneau (Architecture.md).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use bollard::container::LogsOptions;
use bollard::Docker;
use futures_util::StreamExt;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::time::timeout;

use crate::config::Config;
use crate::source::{Entity, Kind, SourceStatus};

/// Lignes rendues par ouverture de panneau : au-delà, ce n'est plus un panneau mais un pager.
const MAX_LINES: usize = 200;
const MAX_BYTES: usize = 1024 * 1024;
const JOURNAL_TIMEOUT: Duration = Duration::from_secs(3);
const LOGS_TIMEOUT: Duration = Duration::from_secs(5);

/// Sonde journal, exécutée une fois au démarrage : lignes 5 et 6 de la matrice de dégradation,
/// affichées avant toute ouverture de panneau.
///
/// `shortcut: une sonde unique au démarrage, à rendre périodique si l'utilisateur change de
/// groupes sans redémarrer`.
pub async fn probe() -> SourceStatus {
    match run(&["-n", "1", "-q"]).await {
        Ok(_) => SourceStatus::Ready,
        Err(reason) => SourceStatus::Unavailable(format!("journalctl : {reason}")),
    }
}

/// `journalctl -u X -n 200 -o json` : les 200 dernières lignes de l'unité.
pub async fn journal(unit: &str) -> Result<Vec<String>, String> {
    let last = MAX_LINES.to_string();
    let rows = run(&["-u", unit, "-n", &last, "-o", "json", "-q"]).await?;
    Ok(rows.iter().map(line).collect())
}

/// Logs d'un container : `tail` + `timestamps`, bornés à `MAX_LINES` lignes, tout l'historique.
/// Le flux est fini (`follow: false`), il se termine donc avec la requête.
pub async fn container(socket: &Path, id: &str) -> Result<Vec<String>, String> {
    let docker =
        Docker::connect_with_socket(&socket.to_string_lossy(), 5, bollard::API_DEFAULT_VERSION)
            .map_err(|e| format!("{} : {e}", socket.display()))?;
    let options = LogsOptions::<String> {
        follow: false,
        stdout: true,
        stderr: true,
        timestamps: true,
        tail: MAX_LINES.to_string(),
        ..Default::default()
    };
    let mut stream = docker.logs(id, Some(options));
    let collected = timeout(LOGS_TIMEOUT, async {
        let mut lines = Vec::new();
        let mut bytes = 0usize;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("logs de {id} : {e}"))?;
            let text = chunk.to_string();
            if text.len() > MAX_BYTES {
                return Err::<Vec<String>, String>(format!("logs de {id} : sortie trop volumineuse"));
            }
            for line in text.lines() {
                if lines.len() >= MAX_LINES {
                    return Ok::<Vec<String>, String>(lines);
                }
                if bytes + line.len() + 1 > MAX_BYTES {
                    return Err::<Vec<String>, String>(
                        format!("logs de {id} : sortie trop volumineuse"),
                    );
                }
                bytes += line.len() + 1;
                lines.push(line.to_string());
            }
        }
        Ok::<Vec<String>, String>(lines)
    })
    .await;
    match collected {
        Ok(Ok(lines)) => Ok(lines),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(format!("logs de {id} : plus de {} s", LOGS_TIMEOUT.as_secs())),
    }
}

/// Où prendre les logs de cette entité, selon sa source. Un panneau qui n'a rien à lire le dit.
pub fn socket_for(cfg: &Config, entity: &Entity) -> Option<PathBuf> {
    match entity.source {
        "docker" if cfg.sources.docker => Some(cfg.sources.docker_config.socket.clone()),
        "podman" if cfg.sources.podman => Some(cfg.sources.docker_config.podman_socket.clone()),
        _ => None,
    }
}

pub async fn fetch(cfg: &Config, entity: &Entity) -> Result<Vec<String>, String> {
    match entity.kind {
        Kind::Service => journal(&entity.unit).await,
        Kind::Container => match socket_for(cfg, entity) {
            Some(socket) => container(&socket, &entity.unit).await,
            None => Err(format!(
                "source {} sans socket configuré : pas de logs",
                entity.source
            )),
        },
        Kind::Process => Err("logs des processus non disponibles".into()),
    }
}

async fn read_bounded<R>(reader: &mut R) -> Result<Vec<u8>, String>
where
    R: AsyncRead + Unpin,
{
    let mut bytes = Vec::new();
    let mut limited = reader.take((MAX_BYTES + 1) as u64);
    limited
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| format!("lecture illisible : {e}"))?;
    if bytes.len() > MAX_BYTES {
        Err("sortie trop volumineuse".into())
    } else {
        Ok(bytes)
    }
}

/// `journalctl` en subprocess : timeout, sortie bornée, fils tué si le futur est abandonné.
async fn run(args: &[&str]) -> Result<Vec<Value>, String> {
    // Chemins absolus : ne jamais résoudre un exécutable via un `PATH` contrôlé.
    const PROGRAMS: [&str; 3] = [
        "/usr/bin/journalctl",
        "/bin/journalctl",
        "/run/current-system/sw/bin/journalctl",
    ];
    let mut child = None;
    for program in PROGRAMS {
        match Command::new(program)
            .arg("--no-pager")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(c) => {
                child = Some(c);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("journalctl : {e}")),
        }
    }
    let Some(mut child) = child else {
        return Err("journalctl : absent sur cet hôte".into());
    };

    let result = timeout(JOURNAL_TIMEOUT, async {
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "stdout absent".to_string())?;
        let mut stderr = child
            .stderr
            .take()
            .ok_or_else(|| "stderr absent".to_string())?;
        let (out, err) = tokio::join!(
            read_bounded(&mut stdout),
            read_bounded(&mut stderr)
        );
        let out = out?;
        let err = err?;
        let status = child.wait().await.map_err(|e| format!("attente illisible : {e}"))?;
        Ok::<(std::process::ExitStatus, Vec<u8>, Vec<u8>), String>((status, out, err))
    })
    .await;
    let (status, out, err) = match result {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err("trop long (plus de 3 s)".into()),
    };

    if !status.success() {
        let reason = String::from_utf8_lossy(&err).trim().to_string();
        return Err(match status.code() {
            // Un code non nul sans message (journalctl refusé par le journal) : nommer le code.
            Some(c) if reason.is_empty() => format!("code {c}"),
            Some(_) => reason,
            None => "interrompu".into(),
        });
    }

    let mut rows = Vec::new();
    for raw in String::from_utf8_lossy(&out).lines().take(MAX_LINES) {
        match serde_json::from_str::<Value>(raw) {
            Ok(v) => rows.push(v),
            // Une ligne de bruit du journal ne doit pas vider le panneau : elle passe en texte.
            Err(_) => rows.push(Value::String(raw.to_string())),
        }
    }
    Ok(rows)
}

/// Ligne affichée : heure (UTC) + priorité + message.
/// `shortcut: heure UTC, pas le fuseau de l'hôte ; à caler sur `/etc/localtime` en v1.5`.
fn line(row: &Value) -> String {
    let message = match row {
        Value::String(s) => s.clone(),
        row => text(row, "MESSAGE").unwrap_or_else(|| "-".into()),
    };
    let stamp = row
        .get("__REALTIME_TIMESTAMP")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u64>().ok())
        .map(|micros| {
            let secs = micros / 1_000_000 % 86_400;
            format!("{:02}:{:02}", (secs / 3600) % 24, (secs / 60) % 60)
        })
        .unwrap_or_else(|| "--:--".into());
    let priority = row
        .get("PRIORITY")
        .and_then(Value::as_str)
        .unwrap_or("5")
        .parse::<u8>()
        .unwrap_or(5);
    let level = match priority {
        0..=1 => "[alerte] ",
        2 => "[critique] ",
        3 => "[erreur] ",
        4 => "[avert] ",
        _ => "",
    };
    format!("{stamp} {level}{message}")
}

fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key).and_then(|v| match v {
        Value::String(s) => Some(s.clone()),
        // `MESSAGE` arrive parfois en tableau d'octets (journal binaire).
        Value::Array(bytes) => {
            let bytes: Vec<u8> = bytes
                .iter()
                .filter_map(|b| b.as_u64().map(|b| b as u8))
                .collect();
            String::from_utf8(bytes).ok()
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn lecture_bornee_refuse_un_depassement() {
        let (mut tx, mut rx) = tokio::io::duplex(MAX_BYTES + 2);
        let writer = tokio::spawn(async move {
            tx.write_all(&vec![b'x'; MAX_BYTES + 1]).await.unwrap();
        });
        assert!(read_bounded(&mut rx).await.is_err());
        writer.await.unwrap();
    }

    #[tokio::test]
    async fn la_sonde_repond_sans_paniquer() {
        // Machine sans systemd : `journalctl` est absent, la sonde le dit, c'est tout.
        let status = probe().await;
        assert!(
            matches!(
                status,
                SourceStatus::Ready | SourceStatus::Degraded(_) | SourceStatus::Unavailable(_)
            ),
            "{status:?}"
        );
        if !matches!(status, SourceStatus::Ready) {
            assert!(
                !status.message().is_empty(),
                "la raison doit être affichable"
            );
            assert!(
                status.message().contains("journalctl"),
                "{}",
                status.message()
            );
        }
    }

    #[tokio::test]
    async fn journal_absent_nomme_le_probleme() {
        // Sur une machine sans journal, `journalctl -u` échoue : le panneau affiche la raison.
        let out = journal("systemd-journald.service").await;
        match out {
            Ok(lines) => assert!(lines.len() <= MAX_LINES),
            Err(reason) => assert!(!reason.is_empty(), "la raison doit être affichable"),
        }
    }

    #[tokio::test]
    async fn container_sans_socket_le_dit() {
        let out = container(Path::new("/tmp/pas-de-socket"), "abc").await;
        assert!(out.is_err());
        assert!(out.unwrap_err().contains("pas-de-socket"));
    }

    #[test]
    fn lignes_json_formatees() {
        let row: Value = serde_json::from_str(
            r#"{"__REALTIME_TIMESTAMP":"1701390000123456","PRIORITY":"3","MESSAGE":"boom de test"}"#,
        )
        .unwrap();
        assert_eq!(line(&row), "00:20 [erreur] boom de test");

        // MESSAGE en tableau d'octets (journal binaire) : décodé, pas de ligne vide.
        let raw: Value = serde_json::from_str(r#"{"MESSAGE":[104,105],"PRIORITY":"6"}"#).unwrap();
        assert_eq!(line(&raw), "--:-- hi");

        // Une ligne qui n'est pas du JSON reste du texte, horodatage en tête de colonne.
        let noisy = Value::String("chowntime: pas du json".into());
        assert_eq!(line(&noisy), "--:-- chowntime: pas du json");

        let empty = Value::Object(serde_json::Map::new());
        assert_eq!(line(&empty), "--:-- -");
    }

    #[test]
    fn la_source_de_lentite_designe_le_socket() {
        let cfg = Config::default();
        let mut e = Entity {
            kind: Kind::Container,
            name: "grafana".into(),
            unit: "9f1c".into(),
            status: crate::source::Status::Running,
            cpu_pct: 0.0,
            cpu_usage_usec: 0,
            mem_bytes: 0,
            net_bytes: None,
            write_bytes: None,
            uptime: None,
            restarts: 0,
            exit: None,
            pids: 0,
            labels: vec![],
            source: "docker",
        };
        assert_eq!(
            socket_for(&cfg, &e),
            Some(cfg.sources.docker_config.socket.clone())
        );
        e.source = "systemd";
        assert_eq!(
            socket_for(&cfg, &e),
            None,
            "un service lit le journal, pas un socket"
        );
        e.source = "podman";
        assert_eq!(
            socket_for(&cfg, &e),
            Some(cfg.sources.docker_config.podman_socket.clone()),
            "podman est activé par défaut"
        );
    }
}
