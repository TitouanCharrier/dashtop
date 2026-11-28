//! Critère d'entrée de v0 (Architecture.md) vérifié sur le vrai code : l'app démarre et rend sur
//! une machine **sans** Docker **et sans** systemd, avec la raison de chaque source à l'écran.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyModifiers};
use dashtop::app::App;
use dashtop::host::{Disk, Host, Mem};
use dashtop::source::{Entity, Kind, Snapshot, SourceStatus, Status};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn host() -> Host {
    Host {
        name: "serveur".into(),
        uptime_secs: 12_345,
        load: [0.24, 0.51, 0.4],
        cores: vec![12.5, 3.0],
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
    }
}

fn snapshot() -> Snapshot {
    Snapshot {
        taken: Instant::now(),
        host: host(),
        entities: vec![Entity {
            kind: Kind::Service,
            name: "nginx.service".into(),
            unit: "nginx.service".into(),
            status: Status::Running,
            cpu_pct: 12.5,
            cpu_usage_usec: 4_812_300,
            mem_bytes: 36_700_160,
            net_bytes: None,
            write_bytes: None,
            uptime: Some(Duration::from_secs(7_200)),
            restarts: 1,
            exit: None,
            pids: 4,
            labels: vec![],
            source: "systemd",
        }],
        sources: vec![
            ("systemd", SourceStatus::Ready),
            (
                "docker",
                SourceStatus::Unavailable("/var/run/docker.sock: permission denied".into()),
            ),
        ],
        warnings: Vec::new(),
    }
}

fn screen(app: &App, w: u16, h: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal
        .draw(|frame| dashtop::ui::render(frame, app))
        .unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

#[test]
fn rend_une_liste_de_services() {
    let mut app = App::new();
    app.apply(snapshot());
    let screen = screen(&app, 80, 24);
    assert!(screen.contains("nginx.service"), "{screen}");
    assert!(screen.contains("35.0Mi"), "{screen}");
    assert!(screen.contains("Services"), "{screen}");
    // L'état d'une source absente est lisible à l'écran, pas dans un fichier de log.
    assert!(screen.contains("docker x /var/run/docker.sock"), "{screen}");
}

/// Header de l'hôte : load, CPU, RAM, swap, disque, uptime, état des sources.
#[test]
fn le_header_affiche_l_hote() {
    let mut app = App::new();
    app.apply(snapshot());
    let screen = screen(&app, 100, 24);
    for expected in [
        "serveur",
        "load 0.24 0.51 0.40",
        "cpu 7.8%",
        "ram 2.0Gi/8.0Gi",
        "swap 0B/2.0Gi",
        "disque 20.0Gi/90.0Gi",
        "up 3h25",
        "cœurs 12 3",
    ] {
        assert!(screen.contains(expected), "{expected} : {screen}");
    }
}

/// Cas du critère : ni Docker ni systemd.
#[test]
fn rend_une_liste_vide_sans_paniquer() {
    let mut app = App::new();
    let mut snap = snapshot();
    snap.entities = Vec::new();
    snap.sources = vec![
        (
            "systemd",
            SourceStatus::Unavailable("D-Bus indisponible".into()),
        ),
        ("docker", SourceStatus::Unavailable("socket absent".into())),
    ];
    app.apply(snap);
    let screen = screen(&app, 80, 24);
    assert!(screen.contains("dashtop"), "{screen}");
    assert!(screen.contains("entités 0"), "{screen}");
    assert!(screen.contains("systemd x D-Bus indisponible"), "{screen}");
    assert!(screen.contains("docker x socket absent"), "{screen}");
    // Les deux situations du tableau sont nommées à l'écran.
    assert!(screen.contains("pas de D-Bus/systemd"), "{screen}");
    assert!(screen.contains("docker.sock absent"), "{screen}");
}

#[test]
fn navigation_et_onglets_ne_paniquent_pas_sur_liste_vide() {
    let mut app = App::new();
    for _ in 0..10 {
        app.move_selection(1);
        app.move_selection(-1);
        app.next_tab();
    }
    assert!(screen(&app, 80, 24).contains("dashtop"));
}

/// Les touches du case 47, sur le vrai gestionnaire de la boucle.
#[test]
fn toutes_les_cles_de_v0_tombent() {
    let (tick_tx, mut tick_rx) = tokio::sync::mpsc::channel(4);
    let mut app = App::new();
    app.apply(snapshot());
    app.entities.push(Entity {
        kind: Kind::Container,
        name: "grafana".into(),
        unit: "9f1c".into(),
        status: Status::Running,
        cpu_pct: 4.0,
        cpu_usage_usec: 10,
        mem_bytes: 2048,
        net_bytes: None,
        write_bytes: None,
        uptime: Some(Duration::from_secs(60)),
        restarts: 0,
        exit: None,
        pids: 1,
        labels: vec![],
        source: "docker",
    });
    // La navigation teste les deux kinds : l'onglet Logs les affiche tous.
    app.tab = dashtop::app::Tab::Logs;
    macro_rules! k {
        ($c:expr) => {
            dashtop::handle_key(&mut app, $c, KeyModifiers::NONE, &tick_tx)
        };
    }

    k!(KeyCode::Char('j'));
    assert_eq!(app.selected, 1);
    k!(KeyCode::Char('k'));
    assert_eq!(app.selected, 0);
    k!(KeyCode::Char('G'));
    assert_eq!(app.selected, 1);
    k!(KeyCode::Char('g'));
    assert_eq!(app.selected, 0);
    k!(KeyCode::Tab);
    assert_eq!(app.tab, dashtop::app::Tab::Services);
    k!(KeyCode::BackTab);
    assert_eq!(app.tab, dashtop::app::Tab::Logs);
    k!(KeyCode::Char('s'));
    assert_eq!(app.sort, dashtop::source::SortKey::Mem);
    let theme = app.theme.name;
    k!(KeyCode::Char('t'));
    assert_ne!(app.theme.name, theme, "t change de thème");

    // `Entrée` lit les logs dans l'onglet Logs, donne le détail des services.
    k!(KeyCode::Enter);
    assert!(app.logs_open.is_some(), "Entrée ouvre le panneau de logs");
    k!(KeyCode::Enter);
    assert!(app.logs_open.is_none(), "Entrée referme le panneau");
    k!(KeyCode::Tab);
    k!(KeyCode::Enter);
    assert!(app.detail);
    k!(KeyCode::Enter);
    assert!(!app.detail);
    k!(KeyCode::Char('?'));
    assert!(app.help);
    k!(KeyCode::Char('?'));
    assert!(!app.help);

    // `/` ouvre la saisie : les caractères vont dans le filtre, pas dans la liste.
    app.tab = dashtop::app::Tab::Logs;
    k!(KeyCode::Char('/'));
    assert!(app.filtering);
    for c in ['g', 'r', 'a', 'f'] {
        k!(KeyCode::Char(c));
    }
    assert_eq!(app.filter, "graf");
    assert_eq!(app.rows().len(), 1, "le filtre porte sur la liste");
    k!(KeyCode::Esc);
    assert!(!app.filtering && app.filter.is_empty());

    // `r` réveille le collecteur : un tick est posé sur le canal.
    k!(KeyCode::Char('r'));
    assert_eq!(tick_rx.try_recv(), Ok(()), "le collecteur reçoit le tick");

    k!(KeyCode::Char('q'));
    assert!(!app.running, "q quitte");
}

/// Les vraies sources (systemd + docker + podman) dans le vrai collecteur, rendues sur un écran de
/// test : une machine sans D-Bus et sans socket conteneur est le chemin normal, pas une exception.
#[tokio::test]
async fn les_vraies_sources_traversent_le_collecteur() {
    let cfg = dashtop::Config::default();
    let (tx, mut rx) = tokio::sync::mpsc::channel(2);
    let (_, tick_rx) = tokio::sync::mpsc::channel(1);
    let handle = tokio::spawn(dashtop::collector::run(
        dashtop::sources(&cfg),
        Duration::from_millis(100),
        cfg.sort,
        cfg.limit,
        tx,
        tick_rx,
    ));
    let snap = tokio::time::timeout(Duration::from_secs(15), rx.recv())
        .await
        .expect("les sources doivent rendre la main")
        .expect("un snapshot");
    handle.abort();
    assert_eq!(snap.sources.len(), 3, "{:?}", snap.sources);

    let mut app = App::start(&cfg, dashtop::logs::probe().await);
    app.apply(snap);
    for (w, h) in [(80, 24), (200, 50)] {
        let s = screen(&app, w, h);
        assert!(s.contains("dashtop"), "{w}x{h} : {s}");
    }

    let screen = screen(&app, 100, 30);
    // Le nom du chemin cherché est à l'écran : c'est là que l'utilisateur comprend.
    assert!(screen.contains("docker x /var/run/docker.sock"), "{screen}");
    assert!(screen.contains("systemd x"), "{screen}");
    assert!(screen.contains("dégradation"), "{screen}");
    // Le header de l'hôte vient du collecteur, pas de l'écran de test.
    assert!(screen.contains("load"), "{screen}");
    assert!(screen.contains("disque"), "{screen}");
    assert!(app.host.mem.total > 0, "{:?}", app.host);
}

#[test]
fn une_panique_journale_et_rend_le_terminal() {
    let log = std::env::temp_dir().join("dashtop-panic-hook-test.log");
    let _ = std::fs::remove_file(&log);
    dashtop::install_panic_hook(log.clone());

    assert!(
        catch_unwind(AssertUnwindSafe(|| panic!("boom de test"))).is_err(),
        "la panique doit être interceptée"
    );

    let journal = std::fs::read_to_string(&log).expect("le journal de panique doit exister");
    assert!(journal.contains("boom de test"), "{journal}");
    let _ = std::fs::remove_file(&log);
}

/// Cas 57 : la lecture d'un log est une tâche séparée. 30 rendus pendant qu'elle est en cours.
/// `shortcut: mesure sur le backend de test (≈ 5 ms/frame ici), pas sur un vrai terminal ; à
/// mesurer sur un terminal réel quand le rendu grossit (graphes de l'étape 7)`.
#[tokio::test]
async fn ouverture_dun_log_ne_degrade_pas_le_framerate() {
    let cfg = dashtop::Config::default();
    let mut app = App::start(&cfg, SourceStatus::Ready);
    app.apply(snapshot());
    app.home = false;
    app.tab = dashtop::app::Tab::Logs;
    app.toggle_logs();
    assert!(app.logs_open.is_some(), "Entrée ouvre le panneau");

    let entity = app.current().cloned().unwrap();
    let reading = tokio::spawn(async move { dashtop::logs::fetch(&cfg, &entity).await });

    let start = Instant::now();
    for _ in 0..30 {
        screen(&app, 100, 30);
    }
    let per_frame = start.elapsed() / 30;
    assert!(
        per_frame < Duration::from_millis(20),
        "une frame pendant la lecture du log : {per_frame:?}"
    );
    assert!(
        app.log_lines.is_empty(),
        "le rendu n'attend jamais la lecture"
    );

    // La lecture se termine de son côté : lignes lues, ou raison bornée par le timeout.
    match reading.await.unwrap() {
        Ok(lines) => assert!(lines.len() <= 200, "{lines:?}"),
        Err(reason) => assert!(!reason.is_empty(), "la raison doit être affichable"),
    }
}

fn service(name: &str, cpu: f64) -> Entity {
    Entity {
        kind: Kind::Service,
        name: name.into(),
        unit: name.into(),
        status: Status::Running,
        cpu_pct: cpu,
        cpu_usage_usec: 0,
        mem_bytes: 36_700_160,
        net_bytes: None,
        write_bytes: None,
        uptime: Some(Duration::from_secs(7_200)),
        restarts: 1,
        exit: None,
        pids: 4,
        labels: vec![],
        source: "systemd",
    }
}

/// Cas 43 (1000 entités) mesuré avec les graphes de l'étape 7 : 5 % d'un cœur = 50 ms par tick.
#[test]
fn mille_entites_rendent_sous_5_pct_dun_coeur() {
    let mut app = App::new();
    let entities: Vec<Entity> = (0..1000)
        .map(|i| service(&format!("svc{i}.service"), 1.0))
        .collect();

    let start = Instant::now();
    for _ in 0..20 {
        let mut snap = snapshot();
        snap.entities = entities.clone();
        app.apply(snap);
        screen(&app, 100, 30);
    }
    let per_tick = start.elapsed() / 20;
    assert!(
        per_tick < Duration::from_millis(50),
        "1000 entités, apply + rendu : {per_tick:?}"
    );
    assert_eq!(app.series.len(), 1000, "chaque entité a sa série");
}

/// Cas 52 : à 80×24 comme à 200×50, les mêmes informations sont à l'écran.
#[test]
fn rendu_stable_en_80x24_et_200x50() {
    let mut app = App::new();
    app.host = host();
    app.sources = vec![
        ("systemd", SourceStatus::Ready),
        (
            "docker",
            SourceStatus::Unavailable("/var/run/docker.sock: permission denied".into()),
        ),
    ];
    app.entities = vec![
        service("nginx.service", 12.5),
        service("worker.service", 3.0),
        service("grafana.service", 1.0),
    ];
    app.series.insert(
        "nginx.service".into(),
        (0..120)
            .map(|i| [i as f64 % 40.0, i as f64 * 1024.0, i as f64, i as f64 * 2.0])
            .collect(),
    );
    app.warnings = vec![("nginx.service".into(), "worker exited".into())];

    for (w, h) in [(80, 24), (200, 50)] {
        let s = screen(&app, w, h);
        for expected in [
            "dashtop",
            "load",
            "nginx.service",
            "cœurs",
            "graphe nginx.service",
            "docker.sock",
        ] {
            assert!(s.contains(expected), "{w}x{h} — {expected} : {s}");
        }
    }
}

/// Le parcours demandé : `/` ouvre la recherche sur les services et containers actifs, `Entrée`
/// épingle, l'accueil affiche la carte avec ses trois graphes et ses logs.
#[test]
fn la_recherche_epingle_puis_laccueil_affiche_la_carte() {
    let (tick_tx, _tick_rx) = tokio::sync::mpsc::channel(4);
    let mut app = dashtop::App::start(&dashtop::Config::default(), SourceStatus::Ready);
    app.apply(snapshot());
    app.entities.push(Entity {
        kind: Kind::Container,
        name: "grafana".into(),
        unit: "9f1c".into(),
        status: Status::Running,
        cpu_pct: 4.0,
        cpu_usage_usec: 10,
        mem_bytes: 2048,
        net_bytes: Some(5_000),
        write_bytes: Some(900),
        uptime: Some(Duration::from_secs(60)),
        restarts: 0,
        exit: None,
        pids: 1,
        labels: vec![],
        source: "docker",
    });
    macro_rules! k {
        ($c:expr) => {
            dashtop::handle_key(&mut app, $c, KeyModifiers::NONE, &tick_tx)
        };
    }

    assert!(app.home, "l'app démarre sur l'accueil");
    let vide = screen(&app, 120, 40);
    assert!(vide.contains("aucune carte épinglée"), "{vide}");

    k!(KeyCode::Char('/'));
    assert!(app.picker && app.filtering, "/ ouvre la zone de recherche");
    let zone = screen(&app, 120, 40);
    assert!(zone.contains("épingler sur l'accueil"), "{zone}");
    assert!(
        zone.contains("nginx.service") && zone.contains("grafana"),
        "{zone}"
    );

    for c in ['g', 'r', 'a', 'f'] {
        k!(KeyCode::Char(c));
    }
    assert_eq!(app.filter, "graf");
    k!(KeyCode::Enter);
    assert_eq!(app.pinned, ["grafana"], "Entrée épingle la ligne courante");
    assert!(
        app.picker,
        "la zone reste ouverte pour épingler d'autres lignes"
    );
    k!(KeyCode::Esc);
    assert!(
        !app.picker && app.filter.is_empty(),
        "Échap referme la zone"
    );

    assert_eq!(app.rows().len(), 1);
    assert_eq!(
        app.logs_open.as_deref(),
        Some("9f1c"),
        "la carte lit la sélection"
    );
    app.set_logs("9f1c", Ok(vec!["grafana: listening on :3000".into()]));
    let carte = screen(&app, 120, 40);
    for expected in [
        "grafana",
        "/  \\",
        "cpu   4.0%",
        "net",
        "io",
        "grafana: listening on :3000",
    ] {
        assert!(carte.contains(expected), "{expected} : {carte}");
    }

    k!(KeyCode::Enter);
    assert!(app.detail, "Entrée agrandit les logs de la carte");
    k!(KeyCode::Char('h'));
    assert!(!app.home, "h rend la liste");
    assert!(
        screen(&app, 120, 40).contains("nom"),
        "la liste reprend l'écran"
    );
    k!(KeyCode::Char('h'));
    k!(KeyCode::Char('d'));
    assert!(app.pinned.is_empty(), "d vide l'accueil");
    assert!(screen(&app, 120, 40).contains("aucune carte épinglée"));
}
