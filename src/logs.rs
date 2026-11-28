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
use futures::{StreamExt, TryStreamExt};
use serde_json::Value;
use tokio::process::Command;
use tokio::time::timeout;

use crate::config::Config;
use crate::source::{Entity, Kind, SourceStatus};

/// Lignes rendues par ouverture de panneau : au-delà, ce n'est plus un panneau mais un pager.
pub const MAX_LINES: usize = 200;
const JOURNAL_TIMEOUT: Duration = Duration::from_secs(3);
const LOGS_TIMEOUT: Duration = Duration::from_secs(5);

/// Le journal est-il accessible sur cet hôte ? (panneau de logs, matrice de dégradation)
pub fn available(status: &SourceStatus) -> bool {
    matches!(status, SourceStatus::Ready)
}

/// Sonde journal, exécutée une fois au démarrage : lignes 5 et 6 de la matrice de dégradation,
/// affichées avant toute ouverture de panneau.
///
/// `shortcut: une sonde unique au démarrage, à rendre périodique si l'utilisateur change de
/// groupes sans redémarrer`.
pub async fn probe() -> SourceStatus {
    match run(&["-n".into(), "1".into(), "-q".into()]).await {
        Ok(_) => SourceStatus::Ready,
        Err(reason) => SourceStatus::Unavailable(format!("journalctl : {reason}")),
    }
}

/// `journalctl -u X -n 200 -o json` : les 200 dernières lignes de l'unité.
pub async fn journal(unit: &str) -> Result<Vec<String>, String> {
    let rows = run(&[
        "-u".into(),
        unit.into(),
        "-n".into(),
        MAX_LINES.to_string(),
        "-o".into(),
        "json".into(),
        "-q".into(),
    ])
    .await?;
    Ok(rows.iter().map(line).collect())
}

/// `journalctl --since "5 min ago" -p warning` pour les unités suivies : le poll de l'étape
/// d'incidents. Les unités non listées par le journal sont ignorées.
///
/// `shortcut: un subprocess par tour de collecte (>= 50 ms), fenêtre fixe de 5 min ; à remonter
/// sur un flux `journalctl -f` si le parc est suivi en continu`.
pub async fn warnings(units: &[String]) -> Vec<(String, String)> {
    if units.is_empty() {
        return Vec::new();
    }
    let mut args = vec![
        "--since".into(),
        "5 min ago".into(),
        "-p".into(),
        "warning".into(),
        "-n".into(),
        MAX_LINES.to_string(),
        "-o".into(),
        "json".into(),
        "-q".into(),
    ];
    for u in units.iter().take(64) {
        args.push("-u".into());
        args.push(u.clone());
    }
    match run(&args).await {
        Ok(rows) => rows
            .iter()
            .filter_map(|row| {
                let unit = text(row, "_SYSTEMD_UNIT")?;
                let msg = text(row, "MESSAGE")?;
                Some((unit, msg))
            })
            .collect(),
        Err(e) => {
            tracing::debug!("poll journal : {e}");
            Vec::new()
        }
    }
}

/// Logs d'un container : `tail` + `since` + `timestamps`, bornés à `MAX_LINES` lignes. Le flux est
/// fini (`follow: false`), il se termine donc avec la requête. `since = 0` = tout l'historique.
pub async fn container(socket: &Path, id: &str, since: i64) -> Result<Vec<String>, String> {
    let docker =
        Docker::connect_with_socket(&socket.to_string_lossy(), 5, bollard::API_DEFAULT_VERSION)
            .map_err(|e| format!("{} : {e}", socket.display()))?;
    let options = LogsOptions::<String> {
        follow: false,
        stdout: true,
        stderr: true,
        timestamps: true,
        since,
        tail: MAX_LINES.to_string(),
        ..Default::default()
    };
    let stream = docker.logs(id, Some(options));
    let lines = timeout(LOGS_TIMEOUT, stream.take(MAX_LINES).try_collect::<Vec<_>>())
        .await
        .map_err(|_| format!("logs de {id} : plus de {} s", LOGS_TIMEOUT.as_secs()))?
        .map_err(|e| format!("logs de {id} : {e}"))?;
    Ok(lines
        .iter()
        .map(|l| l.to_string())
        .flat_map(|chunk| chunk.lines().map(str::to_string).collect::<Vec<_>>())
        .take(MAX_LINES)
        .collect())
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
            Some(socket) => container(&socket, &entity.unit, 0).await,
            None => Err(format!(
                "source {} sans socket configuré : pas de logs",
                entity.source
            )),
        },
    }
}

/// `journalctl` en subprocess : timeout, sortie bornée, fils tué si le futur est abandonné.
async fn run(args: &[String]) -> Result<Vec<Value>, String> {
    let child = Command::new("journalctl")
        .arg("--no-pager")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn();
    let child = match child {
        Ok(c) => c,
        Err(e) => return Err(format!("absent sur cet hôte ({e})")),
    };

    let out = match timeout(JOURNAL_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => return Err(format!("illisible : {e}")),
        Err(_) => return Err("trop long (plus de 3 s)".into()),
    };

    if !out.status.success() {
        let reason = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(match out.status.code() {
            // Un code non nul sans message (journalctl refusé par le journal) : nommer le code.
            Some(c) if reason.is_empty() => format!("code {c}"),
            Some(_) => reason,
            None => "interrompu".into(),
        });
    }

    let mut rows = Vec::new();
    for raw in String::from_utf8_lossy(&out.stdout).lines().take(MAX_LINES) {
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
        0..=1 => "alerte",
        2 => "critique",
        3 => "erreur",
        4 => "avert",
        _ => "",
    };
    if level.is_empty() {
        format!("{stamp} {message}")
    } else {
        format!("{stamp} [{level}] {message}")
    }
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
    use std::time::Instant;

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
        assert_eq!(available(&status), matches!(status, SourceStatus::Ready));
        if !available(&status) {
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
    async fn le_poll_de_warnings_ne_bloque_pas_indefiniment() {
        let start = Instant::now();
        let out = warnings(&["non-existante.service".into()]).await;
        assert!(
            start.elapsed() < JOURNAL_TIMEOUT + Duration::from_millis(200),
            "borné par le timeout : {:?}",
            start.elapsed()
        );
        assert!(out.len() <= MAX_LINES);
    }

    #[tokio::test]
    async fn container_sans_socket_le_dit() {
        let out = container(Path::new("/tmp/pas-de-socket"), "abc", 0).await;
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
