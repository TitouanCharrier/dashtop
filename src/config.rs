//! Configuration : `$XDG_CONFIG_HOME/dashtop/config.toml`, fusion CLI > fichier > défauts.
//!
//! Le thème est stocké dès maintenant (`Theme`), son application aux styles est l'étape 5.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::source::docker::PODMAN_SOCKET;
use crate::source::SortKey;
use crate::ui::theme::Themes;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum SourceSelector {
    All,
    Systemd,
    Docker,
    Podman,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cli {
    pub config: Option<PathBuf>,
    pub theme: Option<String>,
    pub interval: Option<f64>,
    pub sources: SourceSelector,
}

impl Cli {
    /// Cli vide des tests : `main.rs` construit la sienne champ par champ.
    #[cfg(test)]
    pub fn empty() -> Self {
        Self {
            config: None,
            theme: None,
            interval: None,
            sources: SourceSelector::All,
        }
    }
}

const fn default_interval() -> f64 {
    1.0
}
fn default_theme() -> String {
    "catppuccin-mocha".into()
}
const fn default_limit() -> usize {
    // Assez haut pour la liste complète d'un desktop (services, containers + processus) : sous ce
    // seuil, une source à beaucoup d'entités évince l'autre du rendu, trié par CPU.
    200
}

// Pas de `deny_unknown_fields` ici : une clé de travers dans cette section ne doit pas faire
// tomber toute la config, elle est seulement ignorée.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DockerConfig {
    #[serde(default = "default_socket")]
    pub socket: PathBuf,
    /// Socket API de Podman, compatible avec celui de Docker : une source séparée, nommée
    /// `podman` à l'écran.
    #[serde(default = "default_podman_socket")]
    pub podman_socket: PathBuf,
}

fn default_socket() -> PathBuf {
    PathBuf::from(crate::source::docker::DOCKER_SOCKET)
}

/// Podman **rootless** : le socket API est dans `$XDG_RUNTIME_DIR/podman`, le socket rootful est
/// `/run/podman`. Une seule de ces deux lignes existe sur une machine donnée.
fn default_podman_socket() -> PathBuf {
    podman_socket_for(std::env::var_os("XDG_RUNTIME_DIR").as_deref())
}

fn podman_socket_for(xdg_runtime_dir: Option<&std::ffi::OsStr>) -> PathBuf {
    match xdg_runtime_dir {
        Some(dir) => PathBuf::from(dir).join("podman/podman.sock"),
        None => PathBuf::from(PODMAN_SOCKET),
    }
}

impl Default for DockerConfig {
    fn default() -> Self {
        Self {
            socket: default_socket(),
            podman_socket: default_podman_socket(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Sources {
    #[serde(default = "yes")]
    pub systemd: bool,
    #[serde(default = "yes")]
    pub docker: bool,
    /// Podman est activé par défaut : son socket est **racine de l'utilisateur** (rootless),
    /// absent il s'affiche en dégradation avec la commande qui l'allume.
    #[serde(default = "yes")]
    pub podman: bool,
    /// Processus Linux via `/proc`, activé par défaut.
    #[serde(default = "yes")]
    pub process: bool,
    #[serde(default)]
    pub docker_config: DockerConfig,
}

const fn yes() -> bool {
    true
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            systemd: true,
            docker: true,
            podman: true,
            process: true,
            docker_config: DockerConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub interval: f64,
    /// Nom du thème : une palette livrée (`NAMES`), ou un nom de `[themes]` ci-dessous.
    pub theme: String,
    /// Thèmes définis dans la config, dont `[themes.stylix]` écrit par le module NixOS.
    pub themes: Themes,
    pub sort: SortKey,
    pub limit: usize,
    /// Glyphes Nerd Font dans l'en-tête ; repli ASCII par défaut.
    pub icons: bool,
    pub sources: Sources,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            interval: default_interval(),
            theme: default_theme(),
            themes: Themes::new(),
            sort: SortKey::Cpu,
            limit: default_limit(),
            icons: false,
            sources: Sources::default(),
        }
    }
}

/// Forme sur le disque : tout optionnel, `deny_unknown_fields` pour signaler une clé de travers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    #[serde(default = "default_interval")]
    interval: f64,
    #[serde(default = "default_theme")]
    theme: String,
    #[serde(default)]
    sort: SortKey,
    #[serde(default = "default_limit")]
    limit: usize,
    #[serde(default)]
    icons: bool,
    /// `[themes.<nom>]` : palettes définies par l'utilisateur, ou par le module NixOS pour Stylix.
    #[serde(default)]
    themes: Themes,
    #[serde(default)]
    sources: Sources,
}

/// Config système, celle que NixOS écrit : `/etc/dashtop/config.toml`.
pub const SYSTEM_CONFIG: &str = "/etc/dashtop/config.toml";

/// Chemin de la config : celle de l'utilisateur d'abord, la config système en repli.
pub fn path() -> PathBuf {
    resolve_path(user_path().as_deref(), &PathBuf::from(SYSTEM_CONFIG))
}

/// Chemin de l'utilisateur : `None` sans `$XDG_CONFIG_HOME` ni `$HOME` — un chemin relatif au
/// répertoire courant n'est pas une config d'utilisateur.
fn user_path() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(v) => PathBuf::from(v),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
    };
    Some(base.join("dashtop").join("config.toml"))
}

/// Le chemin retenu : `user` s'il existe, `system` sinon. Séparé de `path()` pour être testé.
fn resolve_path(user: Option<&Path>, system: &Path) -> PathBuf {
    match user {
        Some(u) if u.exists() => u.to_path_buf(),
        _ => system.to_path_buf(),
    }
}

/// Fichier absent, illisible ou invalide -> défauts. Un dashboard qui refuse de démarrer sur une
/// clé de config est le pire résultat possible.
fn from_file(path: &Path) -> Option<FileConfig> {
    let raw = std::fs::read_to_string(path).ok()?;
    match toml::from_str::<FileConfig>(&raw) {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::warn!(path = %path.display(), "config invalide, défauts appliqués: {e}");
            None
        }
    }
}

pub fn load(cli: &Cli) -> Config {
    let path = cli.config.clone().unwrap_or_else(path);
    let file = from_file(&path);

    let mut cfg = match file {
        Some(f) => Config {
            interval: f.interval,
            theme: f.theme,
            sort: f.sort,
            limit: f.limit,
            icons: f.icons,
            themes: f.themes,
            sources: f.sources,
        },
        None => Config::default(),
    };

    if let Some(t) = &cli.theme {
        cfg.theme = t.clone();
    }
    if let Some(i) = cli.interval {
        cfg.interval = i;
    }
    match cli.sources {
        SourceSelector::All => {}
        SourceSelector::Systemd => {
            cfg.sources.docker = false;
            cfg.sources.podman = false;
            cfg.sources.process = false;
        }
        SourceSelector::Docker => {
            cfg.sources.systemd = false;
            cfg.sources.podman = false;
            cfg.sources.process = false;
        }
        SourceSelector::Podman => {
            cfg.sources.systemd = false;
            cfg.sources.docker = false;
            cfg.sources.process = false;
        }
    }
    cfg
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("dashtop-config-tests").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config.toml")
    }

    fn write(name: &str, content: &str) -> PathBuf {
        let p = tmp(name);
        std::fs::write(&p, content).unwrap();
        p
    }

    fn load_at(path: &Path) -> Config {
        let cli = Cli {
            config: Some(path.to_path_buf()),
            ..Cli::empty()
        };
        load(&cli)
    }

    #[test]
    fn fichier_absent_donne_les_defauts() {
        let cfg = load_at(Path::new("/non/existant/dashtop.toml"));
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn fichier_casse_donne_les_defauts() {
        let p = write("casse", "interval = \"une chaine\"\ninconnue = 3\n");
        let cfg = load_at(&p);
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn cle_inconnue_donne_les_defauts() {
        let p = write("cle", "interval = 2.0\ntheme = \"nord\"\nkylo = 1\n");
        let cfg = load_at(&p);
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn minimal_ne_change_que_ce_quil_dit() {
        let p = write("minimal", "interval = 0.5\n");
        let cfg = load_at(&p);
        let d = Config::default();
        assert_eq!(cfg.interval, 0.5);
        assert_eq!(cfg.theme, d.theme);
        assert_eq!(cfg.limit, d.limit);
        assert_eq!(cfg.sort, SortKey::Cpu);
        assert!(cfg.sources.systemd && cfg.sources.docker && cfg.sources.process);
    }

    #[test]
    fn complet_se_charge_entierement() {
        let p = write(
            "complet",
            r#"
interval = 2.5
theme = "gruvbox-dark"
sort = "mem"
limit = 12
icons = true

[sources]
systemd = true
docker = false
podman = true

[sources.docker_config]
socket = "/run/docker.sock"
podman_socket = "/run/user/1000/podman/podman.sock"
"#,
        );
        let cfg = load_at(&p);
        assert_eq!(cfg.interval, 2.5);
        assert_eq!(cfg.theme, "gruvbox-dark");
        assert_eq!(cfg.sort, SortKey::Mem);
        assert_eq!(cfg.limit, 12);
        assert!(cfg.icons, "icons = true lu");
        assert!(cfg.sources.systemd);
        assert!(!cfg.sources.docker);
        assert!(cfg.sources.podman);
        assert_eq!(
            cfg.sources.docker_config.socket.display().to_string(),
            "/run/docker.sock"
        );
        assert_eq!(
            cfg.sources
                .docker_config
                .podman_socket
                .display()
                .to_string(),
            "/run/user/1000/podman/podman.sock"
        );
    }

    /// Podman est allumé par défaut : son socket rootless est cherché dans `$XDG_RUNTIME_DIR`,
    /// le socket rootful sert de repli.
    #[test]
    fn podman_est_allume_et_son_socket_suivant_xdg_runtime_dir() {
        let cfg = load_at(Path::new("/non/existant/dashtop.toml"));
        assert!(
            cfg.sources.podman,
            "Podman est collecté sans rien configurer"
        );
        let sans = podman_socket_for(None).display().to_string();
        let ici = podman_socket_for(std::env::var_os("XDG_RUNTIME_DIR").as_deref())
            .display()
            .to_string();
        let avec = podman_socket_for(Some(std::ffi::OsStr::new("/run/user/1000")))
            .display()
            .to_string();
        assert_eq!(
            sans, "/run/podman/podman.sock",
            "sans session : socket rootful"
        );
        assert_eq!(avec, "/run/user/1000/podman/podman.sock", "rootless");
        assert_eq!(
            cfg.sources
                .docker_config
                .podman_socket
                .display()
                .to_string(),
            ici,
            "le défaut suit la machine courante"
        );
    }

    #[test]
    fn source_podman_neteigne_que_les_autres() {
        let cli = Cli {
            config: Some(PathBuf::from("/non/existant/dashtop.toml")),
            sources: SourceSelector::Podman,
            ..Cli::empty()
        };
        let cfg = load(&cli);
        assert!(cfg.sources.podman);
        assert!(!cfg.sources.docker, "--source podman éteint Docker");
        assert!(!cfg.sources.systemd, "--source podman éteint systemd");
        assert!(!cfg.sources.process, "--source podman éteint aussi les processus");

        let cli = Cli {
            sources: SourceSelector::Docker,
            ..Cli::empty()
        };
        let cfg = load(&cli);
        assert!(cfg.sources.docker);
        assert!(!cfg.sources.podman, "--source docker éteint Podman");
        assert!(!cfg.sources.process, "--source docker éteint aussi les processus");
    }

    #[test]
    fn themes_de_la_config_sont_lus() {
        let p = write(
            "themes",
            r##"theme = "stylix"

[themes.stylix]
base = "nord"
ink = "#ff0000"
bad = "00ff00"
"##,
        );
        let cfg = load_at(&p);
        assert_eq!(
            cfg.theme, "stylix",
            "le nom du thème sert de clé dans [themes]"
        );
        let spec = cfg.themes.get("stylix").expect("[themes.stylix] lu");
        assert_eq!(spec.base, "nord");
        assert_eq!(spec.ink.as_deref(), Some("#ff0000"));
        assert!(
            spec.bg.is_none(),
            "champ absent : la palette de départ reste en place"
        );
        assert_eq!(cfg.themes.len(), 1);
    }

    #[test]
    fn config_systeme_en_repli_de_la_config_utilisateur() {
        let dir = std::env::temp_dir()
            .join("dashtop-config-tests")
            .join("paths");
        std::fs::create_dir_all(&dir).unwrap();
        let user = dir.join("user.toml");
        let system = dir.join("system.toml");
        assert_eq!(
            resolve_path(None, &system),
            system,
            "absente : la config système"
        );
        std::fs::write(&user, "interval = 3.0\n").unwrap();
        assert_eq!(resolve_path(Some(&user), &system), user, "la sienne gagne");
        std::fs::remove_file(&user).unwrap();
    }

    #[test]
    fn source_impose_par_le_cli_eteigne_les_autres() {
        let p = write("selector", "[sources]\npodman = true\n");
        let cli = Cli {
            config: Some(p),
            sources: SourceSelector::Systemd,
            ..Cli::empty()
        };
        let cfg = load(&cli);
        assert!(cfg.sources.systemd);
        assert!(!cfg.sources.docker);
        assert!(!cfg.sources.podman, "--source systemd éteint aussi Podman");
        assert!(!cfg.sources.process, "--source systemd éteint aussi les processus");
    }

    #[test]
    fn cli_pass_devant_le_fichier() {
        let p = write("cli", "interval = 2.5\ntheme = \"gruvbox-dark\"\n");
        let cli = Cli {
            config: Some(p),
            theme: Some("tokionight".into()),
            interval: Some(0.25),
            sources: SourceSelector::Docker,
        };
        let cfg = load(&cli);
        assert_eq!(cfg.theme, "tokionight");
        assert_eq!(cfg.interval, 0.25);
        assert!(!cfg.sources.systemd);
        assert!(cfg.sources.docker);
    }
}
