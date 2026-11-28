//! Petit ascii art des cartes épinglées : un coup d'œil et on sait quelle carte c'est.
//!
//! Table de mots-clés → 3 lignes, largeur ≤ 13. Le nom de l'entité décide, jamais le thème.
//! Repli par type d'entité : engrenage pour un service, caisson pour un container.

use crate::source::Kind;

/// 3 lignes, 13 colonnes maximum (la colonne de droite de la carte prend le reste).
const ART: &[(&str, [&str; 3])] = &[
    ("docker", ["   __[]__  ", " <()()()()>", "  ~~~~~~~  "]),
    ("podman", ["   __[]__  ", " <()()()()>", "  ^ ^ ^ ^  "]),
    ("compose", ["  .--.--.  ", "  |  |  |  ", "  '--'--'  "]),
    ("nginx", ["    ____    ", "   |_  _|   ", "  _|__|__   "]),
    (
        "traefik",
        ["   /\\ /\\   ", "  /  \\  \\  ", "  \\__/__/  "],
    ),
    ("redis", ["   .---.   ", "  ( R R )  ", "   '---'   "]),
    (
        "postgres",
        ["   __(.)<   ", "   (   ^ )  ", "    \\___/   "],
    ),
    ("mysql", ["   __(.)~   ", "   (   v )  ", "    \\___/   "]),
    ("mariadb", ["   __(.)~   ", "   (   v )  ", "    \\___/   "]),
    (
        "grafana",
        ["    /\\      ", "   /  \\__   ", "   \\__/ \\   "],
    ),
    (
        "prometheus",
        ["   \\|||/   ", "   (o o)   ", "  (     )   "],
    ),
    ("loki", ["    |\\|    ", "    | |    ", "    |/|    "]),
    ("node", ["    \\  /   ", "     ()__  ", "    /  \\   "]),
    ("python", ["   __ __   ", "  / \\ V /  ", "  \\_/ \\_/  "]),
    ("java", ["    \\~/    ", "    | )    ", "   /_/     "]),
    ("gitea", ["   .--.    ", "  (==) \\   ", "   '--'\\   "]),
    ("vault", ["   __[]__  ", "   |  ||   ", "   |__||   "]),
    ("ssh", ["    ___|   ", "   |   _   ", "   |_|__   "]),
];

const SERVICE: [&str; 3] = ["    \\ | /    ", "   - o -    ", "    / | \\   "];
const CONTAINER: [&str; 3] = ["   .-----.   ", "   | o-o |   ", "   '-----'   "];

/// Les 3 lignes de la carte. Le premier mot-clé rencontré dans le nom gagne.
pub fn badge(name: &str, kind: Kind) -> &'static [&'static str; 3] {
    let needle = name.to_lowercase();
    ART.iter()
        .find(|(key, _)| needle.contains(key))
        .map(|(_, art)| art)
        .unwrap_or(match kind {
            Kind::Service => &SERVICE,
            Kind::Container => &CONTAINER,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_mots_cles_reconnaissent_les_noms_usuels() {
        assert_eq!(badge("nginx.service", Kind::Service)[1], "   |_  _|   ");
        assert_eq!(
            badge("postgres", Kind::Container),
            badge("db-postgres-1", Kind::Container)
        );
        assert_eq!(badge("Docker", Kind::Container)[2], "  ~~~~~~~  ");
    }

    #[test]
    fn le_repli_depend_du_type_dentite() {
        assert_eq!(badge("bluetooth.service", Kind::Service), &SERVICE);
        assert_eq!(badge("chaussette", Kind::Container), &CONTAINER);
    }

    #[test]
    fn lart_tient_sur_treize_colonnes() {
        for (_, art) in ART {
            for line in art.iter() {
                assert!(line.chars().count() <= 13, "{line}");
                assert_eq!(art.len(), 3);
            }
        }
    }
}
