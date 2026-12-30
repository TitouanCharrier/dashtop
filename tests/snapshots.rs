//! Cas 58 : un snapshot `insta` par état du dashboard (vide / plein / dégradé), vue unique :
//! les cartes épinglées, puis les logs agrandis par `Entrée`.
//! Regénération : `INSTA_UPDATE=always cargo nextest run`.

use std::time::{Duration, Instant};

use dashtop::app::App;
use dashtop::host::{Disk, Host, Mem};
use dashtop::source::{Entity, ExitInfo, Kind, Snapshot, SourceStatus, Status};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn entity(kind: Kind, name: &str, status: Status) -> Entity {
    Entity {
        kind,
        name: name.into(),
        unit: name.into(),
        status,
        cpu_pct: 12.5,
        cpu_usage_usec: 0,
        mem_bytes: 36_700_160,
        net_bytes: None,
        write_bytes: None,
        uptime: Some(Duration::from_secs(7_200)),
        restarts: 1,
        exit: None,
        pids: 4,
        labels: vec![],
        source: match kind {
            Kind::Service => "systemd",
            Kind::Container => "docker",
            Kind::Process => "process",
        },
    }
}

fn host() -> Host {
    Host {
        name: "serveur".into(),
        uptime_secs: 12_345,
        load: [0.24, 0.51, 0.4],
        cores: vec![12.5, 3.0, 1.0, 0.5, 2.0, 4.0, 0.0, 0.0, 1.5, 2.5, 3.5, 6.0],
        cpu_total: 7.75,
        mem: Mem {
            used: 2 * 1024u64.pow(3),
            total: 8 * 1024u64.pow(3),
        },
        swap: Mem {
            used: 0,
            total: 2 * 1024u64.pow(3),
        },
        disk: Disk {
            used: 20 * 1024u64.pow(3),
            total: 90 * 1024u64.pow(3),
        },
        proc_cpu_pct: 2.1,
        proc_mem_bytes: 320 * 1024u64.pow(2),
        proc_threads: 3,
        proc_pid: 4242,
        proc_cmd: "dashtop".into(),
    }
}

fn snapshot() -> Snapshot {
    Snapshot {
        taken: Instant::now(),
        host: host(),
        entities: vec![
            entity(Kind::Service, "nginx.service", Status::Running),
            {
                let mut e = entity(Kind::Service, "worker.service", Status::Running);
                e.restarts = 3;
                e
            },
            entity(Kind::Container, "grafana", Status::Running),
            {
                let mut e = entity(Kind::Container, "api-legacy", Status::Exited);
                e.exit = Some(ExitInfo {
                    code: Some(137),
                    oom_killed: true,
                    finished: Some("2026-11-28T09:00:00Z".into()),
                });
                e.uptime = None;
                e
            },
        ],
        sources: vec![
            ("systemd", SourceStatus::Ready),
            ("docker", SourceStatus::Ready),
        ],
    }
}

/// Un tour de collecteur dégradé : rien d'accessible, tout est dit à l'écran.
fn snapshot_degrade() -> Snapshot {
    Snapshot {
        taken: Instant::now(),
        host: Host::default(),
        entities: vec![entity(Kind::Container, "api-legacy", Status::Exited)],
        sources: vec![
            (
                "systemd",
                SourceStatus::Unavailable("D-Bus système : introuvable".into()),
            ),
            (
                "docker",
                SourceStatus::Unavailable("/var/run/docker.sock: Permission denied".into()),
            ),
            ("podman", SourceStatus::Unavailable("No such file".into())),
        ],
    }
}

fn app(etat: &str) -> App {
    let mut app = App::new();
    // Cartes de référence : un service, un container, un container mort.
    app.pinned = vec![
        "nginx.service".into(),
        "grafana".into(),
        "api-legacy".into(),
    ];
    match etat {
        "vide" => {
            app.apply(snapshot_empty());
        }
        "plein" => {
            // Le graphe a une série remplie et visible : 120 échantillons, comme après deux minutes.
            for i in 0..120 {
                let mut snap = snapshot();
                for e in &mut snap.entities {
                    e.cpu_pct = 8.0 + 6.0 * (i as f64 / 12.0).sin().abs();
                }
                app.apply(snap);
            }
        }
        _ => {
            app.logs = SourceStatus::Unavailable("journalctl : absent sur cet hôte".into());
            app.apply(snapshot_degrade());
        }
    }
    app.log_lines = vec!["10:00 worker started".into(), "10:01 ready".into()];
    app
}

fn snapshot_empty() -> Snapshot {
    Snapshot {
        taken: Instant::now(),
        host: host(),
        entities: Vec::new(),
        sources: vec![
            ("systemd", SourceStatus::Ready),
            ("docker", SourceStatus::Ready),
        ],
    }
}

fn render(app: &App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal
        .draw(|frame| dashtop::ui::render(frame, app))
        .unwrap();
    let cells = terminal.backend().buffer().content();
    cells
        .chunks(100)
        .map(|row| {
            row.iter()
                .map(|c| c.symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<String>>()
        .join("\n")
}

/// 3 états × 2 panneaux (cartes, logs agrandis par `Entrée`) = 6 images de référence.
#[test]
fn un_snapshot_par_etat_et_par_panneau() {
    for etat in ["vide", "plein", "degrade"] {
        for detail in [false, true] {
            let mut app = app(etat);
            app.detail = detail;
            let name = format!("{}-{}", etat, if detail { "logs" } else { "cartes" });
            insta::assert_snapshot!(name.as_str(), render(&app));
        }
    }
}
