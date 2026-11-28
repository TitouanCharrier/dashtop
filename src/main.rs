//! Binaire `dashtop` : arguments, journal, collecte, puis boucle de la lib.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use clap::{Parser, ValueEnum};
use dashtop::clamp_interval;
use dashtop::config::{Cli, SourceSelector};
use tokio::sync::mpsc;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SourceArg {
    Systemd,
    Docker,
    Podman,
}

#[derive(Debug, Parser)]
#[command(
    name = "dashtop",
    about = "Dashboard TUI des services et containers du serveur"
)]
struct Args {
    /// Chemin du fichier de configuration (défaut : $XDG_CONFIG_HOME/dashtop/config.toml)
    #[arg(long)]
    config: Option<PathBuf>,

    /// Thème, devant la configuration
    #[arg(long)]
    theme: Option<String>,

    /// Secondes entre deux échantillons
    #[arg(long)]
    interval: Option<f64>,

    /// Une seule source
    #[arg(long, value_enum)]
    source: Option<SourceArg>,

    /// Un échantillon sur stdout en JSON, puis sortie : pour scripter, sans terminal
    #[arg(long)]
    json: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let cli = Cli {
        config: args.config,
        theme: args.theme,
        interval: args.interval,
        sources: match args.source {
            None => SourceSelector::All,
            Some(SourceArg::Systemd) => SourceSelector::Systemd,
            Some(SourceArg::Docker) => SourceSelector::Docker,
            Some(SourceArg::Podman) => SourceSelector::Podman,
        },
    };
    let cfg = dashtop::config::load(&cli);

    std::fs::create_dir_all(dashtop::log_dir())?;
    init_tracing(&dashtop::log_path())?;
    dashtop::install_panic_hook(dashtop::log_path());

    if args.json {
        return export_json(&cfg).await;
    }

    let (tx, mut rx) = mpsc::channel(1);
    // Canal de rafraîchissement immédiat : `r` dans l'UI réveille le collecteur.
    let (tick_tx, tick_rx) = mpsc::channel(1);
    tokio::spawn(dashtop::collector::run(
        dashtop::sources(&cfg),
        clamp_interval(cfg.interval),
        cfg.sort,
        cfg.limit,
        tx,
        tick_rx,
    ));

    let result = dashtop::run(&cfg, &mut rx, &tick_tx).await;
    // Filet de sécurité si `run` sort sur une erreur : jamais un shell en mode raw.
    let _ = dashtop::restore_terminal();
    result
}

/// `dashtop --json` : un échantillon du collecteur, une ligne de JSON sur stdout, puis sortie.
/// Pas de terminal, pas de loop : c'est la sortie d'un script.
async fn export_json(cfg: &dashtop::Config) -> Result<(), Box<dyn std::error::Error>> {
    #[derive(serde::Serialize)]
    struct Export<'a> {
        /// Époque Unix : `Snapshot.taken` est une horloge monotone, sans sens hors du processus.
        published: u64,
        #[serde(flatten)]
        snapshot: &'a dashtop::source::Snapshot,
    }

    let (tx, mut rx) = mpsc::channel(1);
    let (_tick_tx, tick_rx) = mpsc::channel(1);
    let handle = tokio::spawn(dashtop::collector::run(
        dashtop::sources(cfg),
        clamp_interval(cfg.interval),
        cfg.sort,
        cfg.limit,
        tx,
        tick_rx,
    ));
    let snapshot = tokio::time::timeout(std::time::Duration::from_secs(30), rx.recv())
        .await
        .map_err(|_| "aucun échantillon du collecteur en 30 s")?
        .ok_or("collecteur clos")?;
    handle.abort();

    let export = Export {
        published: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
        snapshot: &snapshot,
    };
    serde_json::to_writer(io::stdout().lock(), &export)?;
    println!();
    Ok(())
}

/// Journal partagé entre les threads de tracing.
#[derive(Clone)]
struct LogWriter(Arc<Mutex<std::fs::File>>);

impl Write for LogWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).flush()
    }
}

impl<'a> MakeWriter<'a> for LogWriter {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn init_tracing(path: &Path) -> io::Result<()> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn,dashtop=info"));
    // Un second try_init (re-init, tests) n'est pas une raison de refuser de démarrer.
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(LogWriter(Arc::new(Mutex::new(file))))
        .with_ansi(false)
        .try_init()
        .ok();
    Ok(())
}
