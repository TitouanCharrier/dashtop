//! Les cartes épinglées et leur ordre : `~/.local/state/dashtop/layout.toml`.
//!
//! Pas la config de l'utilisateur : `$XDG_CONFIG_HOME/dashtop/config.toml` s'écrit à la main, y
//! coller l'état de l'UI à chaque épinglage écraserait commentaires et réglages. Le journal est déjà
//! dans `$XDG_STATE_HOME`, l'état de l'UI va avec.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

/// L'état restauré à l'ouverture : les noms épinglés, dans l'ordre de la grille.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    #[serde(default)]
    pins: Vec<String>,
}

pub fn layout_path() -> Option<PathBuf> {
    crate::log_dir().map(|dir| dir.join("layout.toml"))
}

/// Le fichier d'état n'a pas pu être lu au démarrage : la grille vide qui en résulte n'est pas
/// un choix de l'utilisateur. Écrire effacerait ses épinglages, donc rien n'est écrit tant que
/// dure la session ; la session suivante, le fichier redevenu lisible, les retrouvera.
static LOST: AtomicBool = AtomicBool::new(false);

/// Écrit l'ordre courant. Un échec d'écriture est journalisé, jamais fatal : le TUI rendu passe.
pub fn save_pins(pins: &[String]) {
    if LOST.load(Ordering::Relaxed) {
        tracing::warn!("layout.toml : épinglages illisibles au démarrage, aucun écrit");
        return;
    }
    let text = match toml::to_string_pretty(&Layout {
        pins: pins.to_vec(),
    }) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("layout.toml : {e}");
            return;
        }
    };
    let Some(path) = layout_path() else {
        tracing::warn!("layout.toml : chemin d'état vide ou relatif, aucun écrit");
        return;
    };
    // Le répertoire d'état peut avoir été vidé depuis le démarrage : l'écrire passe avant.
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    // Écriture atomique : une écriture coupée laisse un fichier tronqué, qui se relit en erreur.
    let tmp = path.with_extension("toml.tmp");
    if let Err(e) = crate::write_no_follow(&tmp, text.as_bytes())
        .and_then(|()| std::fs::rename(&tmp, &path))
    {
        tracing::warn!("layout.toml : {e}");
    }
}

/// Les noms épinglés à l'ouverture.
pub fn load_pins() -> Vec<String> {
    let Some(path) = layout_path() else {
        tracing::warn!("layout.toml : chemin d'état vide ou relatif, grille vide");
        LOST.store(true, Ordering::Relaxed);
        return Vec::new();
    };
    match read_pins(&path) {
        Some(pins) => pins,
        None => {
            LOST.store(true, Ordering::Relaxed);
            Vec::new()
        }
    }
}

/// `None` = le fichier est là mais illisible : la grille vide est une dégradation, pas un choix.
fn read_pins(path: &Path) -> Option<Vec<String>> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(e) => {
            tracing::warn!("{} : {e}", path.display());
            return None;
        }
    };
    match toml::from_str::<Layout>(&text) {
        // Les entrées sont relues telles quelles : App accepte les noms anciens et les clés
        // stables `source:unité`, sans tronquer un container nommé « x.service ».
        Ok(l) => Some(l.pins),
        Err(e) => {
            // Un layout.toml de travers = grille vide, et le journal dit lequel.
            tracing::warn!("{} : {e}", path.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dashtop-layout-{name}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("layout.toml")
    }

    #[test]
    fn aller_retour_conserve_lordre_des_cartes() {
        let path = temp("roundtrip");
        let pins = vec![
            "nginx".to_string(),
            "ssh".to_string(),
            "postgres".to_string(),
        ];
        std::fs::write(
            &path,
            toml::to_string_pretty(&Layout { pins: pins.clone() }).unwrap(),
        )
        .unwrap();
        assert_eq!(read_pins(&path).expect("layout lu"), pins);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    /// Les layouts anciens gardent leur orthographe : la résolution se fait dans `App`.
    #[test]
    fn un_epingle_avec_son_extension_retrouve_sa_carte() {
        let path = temp("migration");
        std::fs::write(&path, "pins = [\"nginx.service\", \"grafana\"]\n").unwrap();
        assert_eq!(
            read_pins(&path).expect("layout lu"),
            ["nginx.service", "grafana"]
        );
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn absent_de_travers_ou_dun_autre_fichier_restent_vides() {
        let path = temp("absent");
        assert!(read_pins(&path).expect("absent : grille vide").is_empty());
        std::fs::write(&path, "pins = [ \"nginx\"").unwrap();
        assert!(
            read_pins(&path).is_none(),
            "tronqué : rien n'est écrit ensuite"
        );
        std::fs::write(&path, "theme = \"nord\"").unwrap();
        assert!(
            read_pins(&path).is_none(),
            "un autre fichier : rien n'est écrit ensuite"
        );
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn ce_qui_est_ecrit_se_relit_tel_quel() {
        let pins = vec!["a:b/c".into(), "container 1".into(), "\"culotte\"".into()];
        let text = toml::to_string_pretty(&Layout { pins: pins.clone() }).unwrap();
        assert_eq!(toml::from_str::<Layout>(&text).unwrap().pins, pins);
    }

    #[test]
    fn louverture_repart_sur_les_cartes_enregistrees() {
        // `save_pins` et `load_pins` n'ont pas de chemin en argument : c'est l'état XDG. Un seul test
        // touche la variable d'environnement, et il la rend avant de rendre la main.
        let dir = std::env::temp_dir().join("dashtop-layout-save");
        std::fs::remove_dir_all(&dir).ok();
        let saved = std::env::var_os("XDG_STATE_HOME");
        std::env::set_var("XDG_STATE_HOME", &dir);

        let pins = vec!["nginx".into(), "ssh".into()];
        save_pins(&pins);
        assert_eq!(load_pins(), pins);
        let app = crate::App::start(
            &crate::Config::default(),
            crate::source::SourceStatus::Ready,
        );
        assert_eq!(app.pinned, pins);

        save_pins(&[]);
        assert!(load_pins().is_empty());

        match saved {
            Some(v) => std::env::set_var("XDG_STATE_HOME", v),
            None => std::env::remove_var("XDG_STATE_HOME"),
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
