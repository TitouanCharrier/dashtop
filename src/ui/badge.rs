//! L'ascii art de la carte : la première lettre du nom, encadrée. Un coup d'œil et on sait
//! quelle carte c'est, sans table de mots-clés à maintenir ni repli à deviner.
//!
//! 3 lignes, 13 colonnes (la colonne de droite de la carte prend le reste).

/// La lettre qui commence le nom : le premier caractère alphanumérique, « ? » si le nom n'en a
/// pas. Les digits comptent (`1password` -> `1`).
pub fn badge(name: &str) -> [String; 3] {
    let letter = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('?')
        .to_ascii_uppercase();
    [
        "    +---+    ".to_string(),
        format!("    | {letter} |    "),
        "    +---+    ".to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_lettre_vient_du_nom() {
        assert_eq!(badge("nginx.service")[1].trim(), "| N |");
        assert_eq!(badge("Postgres")[1].trim(), "| P |");
        assert_eq!(badge("1password")[1].trim(), "| 1 |");
        assert_eq!(badge("_private")[1].trim(), "| P |");
        assert_eq!(badge("...")[1].trim(), "| ? |");
    }

    #[test]
    fn lart_tient_sur_treize_colonnes() {
        for name in ["nginx.service", "", "un-nom-plus-long-que-treize"] {
            for line in badge(name).iter() {
                assert_eq!(line.chars().count(), 13, "{line}");
            }
        }
    }
}
