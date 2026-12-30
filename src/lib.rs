//! Bibliothèque de `dashtop`. Le binaire (`src/main.rs`) ne fait que la brancher.
//! Les tests d'intégration (`tests/`) passent par ici, ce qui vérifie le critère
//! « démarre et rend sans Docker et sans systemd » sur le vrai code.

use std::collections::HashSet;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crossterm::event::{Event, EventStream, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use futures_util::StreamExt;
use ratatui::{backend::CrosstermBackend, Terminal};
use tokio::sync::mpsc;

pub mod app;
pub mod cgroup;
pub mod collector;
pub mod config;
pub mod host;
pub mod layout;
pub mod logs;
pub mod source;
pub mod ui;

pub use app::App;
pub use config::Config;

/// Lectures de logs menées en parallèle pour peupler les cartes épinglées à l'ouverture :
/// chaque lecture est un `journalctl`, on n'en lance pas un par carte d'un coup.
const MAX_LOG_READS: usize = 4;

/// Sources demandées par la config. Une source absente de la machine reste dans la liste :
/// c'est son `SourceStatus` qui explique à l'écran pourquoi elle n'a rien.
pub fn sources(cfg: &Config) -> Vec<Box<dyn source::Source>> {
    let mut out: Vec<Box<dyn source::Source>> = Vec::new();
    if cfg.sources.systemd {
        out.push(Box::new(source::systemd::SystemdSource::default()));
    }
    if cfg.sources.docker {
        out.push(Box::new(source::docker::DockerSource::new(
            "docker",
            cfg.sources.docker_config.socket.clone(),
        )));
    }
    if cfg.sources.podman {
        out.push(Box::new(source::docker::DockerSource::new(
            "podman",
            cfg.sources.docker_config.podman_socket.clone(),
        )));
    }
    if cfg.sources.process {
        out.push(Box::new(source::process::ProcessSource::default()));
    }
    out
}

/// Le chemin d'un snapshot vers l'écran. La boucle ne rend que le dernier snapshot reçu.
pub async fn run(
    cfg: &Config,
    rx: &mut mpsc::Receiver<source::Snapshot>,
    tick: &mpsc::Sender<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    crossterm::terminal::enable_raw_mode()?;
    execute!(io::stdout(), crossterm::terminal::EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;

    // La sonde de journal lance `journalctl` : elle n'attend pas le premier rendu, l'écran démarre
    // pendant qu'elle tourne et la ligne se met à jour à son retour.
    let mut app = App::start(
        cfg,
        source::SourceStatus::Unavailable("journal : en cours".into()),
    );
    let mut probe = tokio::spawn(logs::probe());
    let mut probed = false;
    // Lecture des logs : une tâche par ouverture de panneau. Le rendu n'attend jamais une lecture.
    let (log_tx, mut log_rx) = mpsc::channel::<(String, Result<Vec<String>, String>)>(8);
    let mut fetching: Option<(String, tokio::task::JoinHandle<()>)> = None;
    // Une clé reste en vol jusqu'à la réception de son résultat, même si son handle est fini.
    let mut reading = HashSet::new();
    // Lectures d'arrière-plan des autres cartes épinglées, et ce qui a déjà été lu.
    let mut pool: Vec<(String, tokio::task::JoinHandle<()>)> = Vec::new();
    // EventStream impl futures_util::Stream (feature `event-stream` de crossterm).
    let mut keys = EventStream::new();
    let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;

    loop {
        terminal.draw(|frame| ui::render(frame, &app))?;

        tokio::select! {
            event = keys.next() => match event {
                Some(Ok(Event::Key(key))) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
                    handle_key(&mut app, key.code, key.modifiers, tick);
                }
                // Resize : ratatui recalcule la surface dès le draw suivant (auto_resize).
                Some(Ok(_)) => {}
                Some(Err(e)) => {
                    tracing::warn!("événement terminal: {e}");
                    app.running = false;
                }
                None => app.running = false,
            },
            snapshot = rx.recv() => match snapshot {
                Some(s) => app.apply(s),
                None => app.running = false,
            },
            read = log_rx.recv() => {
                if let Some((unit, out)) = read {
                    reading.remove(&unit);
                    app.set_logs(&unit, out);
                }
            },
            // Garde obligatoire : le loop repoll `probe`, et tokio panique (« polled after
            // completion ») sur une tâche dont le résultat a déjà été lu.
            probe_status = &mut probe, if !probed => {
                probed = true;
                match probe_status {
                    Ok(status) => app.logs = status,
                    Err(e) => app.logs = source::SourceStatus::Unavailable(format!("journal : {e}")),
                }
            },
            _ = sigint.recv() => app.running = false,
            _ = sigterm.recv() => app.running = false,
        }

        // Une migration de layout ancien peut aussi demander une écriture après un snapshot.
        if app.layout_dirty {
            app.layout_dirty = false;
            let pins = app.pinned.clone();
            tokio::task::spawn_blocking(move || layout::save_pins(&pins));
        }

        if !app.running {
            break;
        }

        // Panneau de logs : un seul subprocess par ouverture, tué dès que le panneau se ferme
        // (`kill_on_drop` dans `logs::run`, Architecture.md « jamais lu par frame »).
        let want = app.logs_open.clone();
        if fetching.as_ref().map(|(u, _)| u.as_str()) != want.as_deref() {
            if let Some((unit, handle)) = fetching.take() {
                reading.remove(&unit);
                handle.abort();
            }
            if let (Some(open), Some(entity)) = (want.clone(), app.current().cloned()) {
                let cfg = cfg.clone();
                let tx = log_tx.clone();
                reading.insert(open.clone());
                fetching = Some((
                    open.clone(),
                    tokio::spawn(async move {
                        let out = logs::fetch(&cfg, &entity).await;
                        let _ = tx.send((open, out)).await;
                    }),
                ));
            }
        }

        // Les autres cartes épinglées se lisent en arrière-plan, une fois chacune : la grille est
        // peuplée dès l'ouverture au lieu d'attendre que chaque carte soit sélectionnée.
        // Un handle fini attend son résultat : sa clé reste dans `reading` jusqu'à ce message.
        pool.retain(|(unit, handle)| !(handle.is_finished() && !reading.contains(unit)));
        // Le pool plein arrête la boucle : cloner les cartes restantes pour les ignorer coûte
        // des allocations à chaque frappe (maintenir une touche relance ce loop des dizaines de fois).
        if pool.len() < MAX_LOG_READS {
            for idx in app.rows() {
                let entity = &app.entities[idx];
                if entity.kind == source::Kind::Process {
                    continue;
                }
                if want.as_deref() == Some(entity.unit.as_str())
                    || reading.contains(&entity.unit)
                    || app.card_logs.contains_key(&entity.unit)
                    || app.card_log_errors.contains_key(&entity.unit)
                {
                    continue;
                }
                let entity = entity.clone();
                let cfg = cfg.clone();
                let tx = log_tx.clone();
                let unit = entity.unit.clone();
                reading.insert(unit.clone());
                pool.push((
                    unit.clone(),
                    tokio::spawn(async move {
                        let out = logs::fetch(&cfg, &entity).await;
                        let _ = tx.send((unit, out)).await;
                    }),
                ));
                if pool.len() >= MAX_LOG_READS {
                    break;
                }
            }
        }
    }

    restore_terminal()?;
    tracing::info!("arrêté proprement");
    Ok(())
}

/// Toutes les touches de v0 (case 47). La saisie du filtre capte les caractères quand
/// `filtering` est actif.
pub fn handle_key(app: &mut App, code: KeyCode, modifiers: KeyModifiers, tick: &mpsc::Sender<()>) {
    if app.filtering {
        match code {
            KeyCode::Char(c) => app.push_filter(c),
            KeyCode::Backspace => app.pop_filter(),
            // Zone de recherche ouverte : les flèches changent de ligne sans toucher au filtre.
            KeyCode::Down => app.move_picker(1),
            KeyCode::Up => app.move_picker(-1),
            // Échap et Entrée quittent la saisie ; Entrée laisse le filtre en place.
            KeyCode::Esc => {
                app.close_picker();
            }
            // Dans la zone de recherche, Entrée épingle la ligne courante et la zone reste ouverte.
            KeyCode::Enter if app.picker => app.toggle_pin(),
            KeyCode::Enter => app.filtering = false,
            _ => {}
        }
        return;
    }

    // Le sélecteur de thème s'efface dès qu'on touche à autre chose que `t`.
    if app.theme_notice && !matches!(code, KeyCode::Char('t')) {
        app.theme_notice = false;
    }

    // Saisie de la recherche dans les logs de la carte agrandie (`/`) : les caractères y vont.
    if app.log_search {
        match code {
            KeyCode::Char(c) => app.log_query.push(c),
            KeyCode::Backspace => {
                app.log_query.pop();
            }
            KeyCode::Esc => {
                app.log_query.clear();
                app.log_search = false;
            }
            // Entrée : la saisie se ferme, le défilement se place sur la première correspondance.
            KeyCode::Enter => {
                app.log_search = false;
                app.jump_logs(false);
                app.jump_log_match(true);
            }
            _ => {}
        }
        return;
    }

    match (code, modifiers) {
        (KeyCode::Char('q'), _) => app.running = false,
        // Carte agrandie : `j`/`k` parcourent les logs ; dans la grille, ils changent de carte.
        (KeyCode::Char('j') | KeyCode::Down, _) if app.detail => app.scroll_logs(1),
        (KeyCode::Char('k') | KeyCode::Up, _) if app.detail => app.scroll_logs(-1),
        // Grille posée en colonne : ↑↓ descendent d'une carte, ←→ sautent une colonne, soit les
        // rangées posées au rendu.
        (KeyCode::Char('j') | KeyCode::Down, _) => app.move_selection(1),
        (KeyCode::Char('k') | KeyCode::Up, _) => app.move_selection(-1),
        (KeyCode::Char('h') | KeyCode::Left, _) => {
            let rows = app.card_grid.get().1 as isize;
            app.move_selection(-rows)
        }
        (KeyCode::Char('l') | KeyCode::Right, _) => {
            let rows = app.card_grid.get().1 as isize;
            app.move_selection(rows)
        }
        (KeyCode::Char('g'), KeyModifiers::NONE) | (KeyCode::PageUp, _) if app.detail => {
            app.jump_logs(false)
        }
        (KeyCode::Char('G') | KeyCode::PageDown, _) if app.detail => app.jump_logs(true),
        (KeyCode::Char('g'), KeyModifiers::NONE) | (KeyCode::Char('g'), KeyModifiers::CONTROL) => {
            app.jump(true)
        }
        (KeyCode::Char('G') | KeyCode::PageDown, _) => app.jump(false),
        (KeyCode::PageUp, _) => app.jump(true),
        // Recherche dans les logs de la carte agrandie : `/`, `n`/`N` suivent les correspondances.
        (KeyCode::Char('/'), _) if app.detail => app.log_search = true,
        (KeyCode::Char('n'), _) if app.detail => app.jump_log_match(true),
        (KeyCode::Char('N'), _) if app.detail => app.jump_log_match(false),
        (KeyCode::Char('s'), _) => app.cycle_sort(),
        (KeyCode::Char('t'), _) => app.cycle_theme(),
        (KeyCode::Char('r'), _) => {
            // Le collecteur est réveillé : le prochain échantillon est immédiat.
            let _ = tick.try_send(());
        }
        (KeyCode::Char('?'), _) => app.help = !app.help,
        // `Entrée` : la carte sélectionnée en grand, les autres effacées, le header conservé.
        (KeyCode::Enter, _) => app.toggle_detail(),
        // Recherche-épinglage : la zone s'ouvre sur `/`, gelée à l'ordre du tri de ce moment-là.
        (KeyCode::Char('/'), _) => app.open_picker(),
        (KeyCode::Esc, _) if app.detail => app.detail = false,
        (KeyCode::Esc, _) if app.picker => app.close_picker(),
        (KeyCode::Char('d'), _) => app.clear_pins(),
        _ => {}
    }
}

/// Remet le terminal en état : appelé à la sortie ET depuis le hook de panic.
pub fn restore_terminal() -> io::Result<()> {
    crossterm::terminal::disable_raw_mode()?;
    execute!(io::stdout(), crossterm::terminal::LeaveAlternateScreen)
}

/// Hook de panic : journal, puis terminal rendu exploitable en mode TUI, puis message sur stderr.
/// En mode `--json`, aucune séquence terminal ne doit être écrite sur stdout.
pub fn install_panic_hook(log: PathBuf, terminal: bool) {
    std::panic::set_hook(Box::new(move |info| {
        if terminal {
            let _ = restore_terminal();
        }
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic sans message".into());
        let where_ = info
            .location()
            .map(ToString::to_string)
            .unwrap_or_else(|| "inconnu".into());
        let _ = append_log(&log, &format!("panic: {payload} à {where_}\n"));
        eprintln!(
            "dashtop a paniqué : {payload} à {where_}\njournal : {}",
            log.display()
        );
    }));
}

/// `$XDG_STATE_HOME/dashtop`, défaut `$HOME/.local/state/dashtop`.
/// `None` refuse une base vide ou relative : ne jamais écrire dans le répertoire courant.
pub fn log_dir() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_STATE_HOME") {
        Some(v) if v.is_empty() => return None,
        Some(v) => PathBuf::from(v),
        None => {
            let home = std::env::var_os("HOME")?;
            if home.is_empty() {
                return None;
            }
            PathBuf::from(home).join(".local").join("state")
        }
    };
    if !base.is_absolute() {
        return None;
    }
    Some(base.join("dashtop"))
}

pub fn log_path() -> Option<PathBuf> {
    log_dir().map(|dir| dir.join("dashtop.log"))
}

fn no_follow_options() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    options.custom_flags(libc::O_NOFOLLOW);
    options
}

/// Écriture qui refuse un lien symbolique final, y compris entre la vérification et l'ouverture.
pub fn write_no_follow(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = no_follow_options()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    file.write_all(bytes)
}

pub fn open_append_no_follow(path: &Path) -> io::Result<std::fs::File> {
    no_follow_options().create(true).append(true).open(path)
}

pub fn open_read_no_follow(path: &Path) -> io::Result<std::fs::File> {
    no_follow_options().read(true).open(path)
}

pub fn append_log(path: &Path, line: &str) -> io::Result<()> {
    let mut file = open_append_no_follow(path)?;
    file.write_all(line.as_bytes())
}

/// Borne l'intervalle à [0,05 s ; 24 h] et remplace les valeurs non finies par la valeur par
/// défaut, pour ne jamais paniquer dans `Duration::from_secs_f64`.
pub fn clamp_interval(secs: f64) -> Duration {
    let secs = if secs.is_finite() {
        secs.clamp(0.05, 86_400.0)
    } else {
        1.0
    };
    Duration::from_secs_f64(secs)
}

#[cfg(test)]
mod tests {
    use crate::clamp_interval;
    use std::time::Duration;

    #[test]
    fn ecriture_refuse_un_lien_symbolique() {
        let root = std::env::temp_dir().join(format!("dashtop-nofollow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("target");
        let link = root.join("link");
        std::fs::write(&target, b"original").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(crate::write_no_follow(&link, b"changed").is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        let plain = root.join("plain");
        crate::write_no_follow(&plain, b"ok").unwrap();
        assert_eq!(std::fs::read(&plain).unwrap(), b"ok");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn intervalle_toujours_fini_et_borne() {
        assert_eq!(clamp_interval(f64::NAN), Duration::from_secs(1));
        assert_eq!(clamp_interval(f64::INFINITY), Duration::from_secs(1));
        assert_eq!(clamp_interval(-1.0), Duration::from_millis(50));
        assert_eq!(clamp_interval(1e30), Duration::from_secs(86_400));
    }

    /// Le loop de `run` repoll `&mut probe` à chaque tour : sans la garde, tokio panique dès que
    /// le résultat de la sonde est lu (« JoinHandle polled after completion »).
    #[tokio::test]
    async fn la_sonde_lue_une_fois_ne_rend_pas_panique() {
        let mut probe = tokio::spawn(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            7u8
        });
        let mut probed = false;
        let mut got: Option<u8> = None;
        for _ in 0..5 {
            tokio::select! {
                v = &mut probe, if !probed => {
                    probed = true;
                    got = v.ok();
                }
                _ = tokio::time::sleep(Duration::from_millis(5)) => {}
            }
        }
        // Sonde plus lente que le premier tour : le résultat est bien arrivé à l'écran.
        assert_eq!(got, Some(7));
    }
}
