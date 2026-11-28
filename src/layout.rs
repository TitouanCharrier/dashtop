//! Les cartes épinglées et leur ordre : `~/.local/state/dashtop/layout.toml`.
//!
//! Pas la config de l'utilisateur : `$XDG_CONFIG_HOME/dashtop/config.toml` s'écrit à la main, y
//! coller l'état de l'UI à chaque épinglage écraserait commentaires et réglages. Le journal est déjà
//! dans `$XDG_STATE_HOME`, l'état de l'UI va avec.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// L'état restauré à l'ouverture : les noms épinglés, dans l'ordre de la grille.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Layout {
    #[serde(default)]
    pins: Vec<String>,
}

pub fn layout_path() -> PathBuf {
    crate::log_dir().join("layout.toml")
}

/// Écrit l'ordre courant. Un échec d'écriture est journalisé, jamais fatal : le TUI rendu passe.
pub fn save_pins(pins: &[String]) {
    let text = match toml::to_string_pretty(&Layout {
        pins: pins.to_vec(),
    }) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("layout.toml : {e}");
            return;
        }
    };
    if let Err(e) = std::fs::write(layout_path(), text) {
        tracing::warn!("layout.toml : {e}");
    }
}

/// Les noms épinglés à l'ouverture.
pub fn load_pins() -> Vec<String> {
    read_pins(&layout_path())
}

fn read_pins(path: &Path) -> Vec<String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            tracing::warn!("{} : {e}", path.display());
            return Vec::new();
        }
    };
    match toml::from_str::<Layout>(&text) {
        Ok(l) => l.pins,
        Err(e) => {
            // Un layout.toml de travers = grille vide, et le journal dit lequel.
            tracing::warn!("{} : {e}", path.display());
            Vec::new()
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
        assert_eq!(read_pins(&path), pins);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn absent_de_travers_ou_dun_autre_fichier_restent_vides() {
        let path = temp("absent");
        assert!(read_pins(&path).is_empty());
        std::fs::write(&path, "pins = [ \"nginx\"").unwrap();
        assert!(read_pins(&path).is_empty());
        std::fs::write(&path, "theme = \"nord\"").unwrap();
        assert!(read_pins(&path).is_empty());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn ce_qui_est_ecrit_se_relit_tel_quel() {
        let pins = vec!["a:b/c".into(), "container 1".into(), "\"culotte\"".into()];
        let text = toml::to_string_pretty(&Layout { pins: pins.clone() }).unwrap();
        assert_eq!(toml::from_str::<Layout>(&text).unwrap().pins, pins);
    }
}
