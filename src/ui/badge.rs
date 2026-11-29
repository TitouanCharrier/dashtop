//! L'ascii art des cartes : la première lettre du nom, en points braille.
//!
//! Dessins repris de `smbraille.tlf` (TOIlet, Sam Hocevar, 2006, licence WTFPL) : une lettre =
//! 2 rangées de 1 à 3 cellules braille. Une cellule = 2 points sur 3, donc 3 cellules tiennent
//! 6 points de large dans 3 colonnes de terminal.

/// Table de lettres : le premier caractère alphanumérique du nom décide, jamais le thème.
const GLYPHS: &[(char, [&str; 2])] = &[
    ('A', ["⣎⣱", "⠇⠸"]),
    ('B', ["⣏⡱", "⠧⠜"]),
    ('C', ["⡎⠑", "⠣⠔"]),
    ('D', ["⡏⢱", "⠧⠜"]),
    ('E', ["⣏⡉", "⠧⠤"]),
    ('F', ["⣏⡉", "⠇ "]),
    ('G', ["⡎⠑", "⠣⠝"]),
    ('H', ["⣇⣸", "⠇⠸"]),
    ('I', ["⡇", "⠇"]),
    ('J', ["⠈⢹", "⠣⠜"]),
    ('K', ["⣇⠜", "⠇⠱"]),
    ('L', ["⡇", "⠧⠤"]),
    ('M', ["⡷⢾", "⠇⠸"]),
    ('N', ["⡷⣸", "⠇⠹"]),
    ('O', ["⡎⢱", "⠣⠜"]),
    ('P', ["⣏⡱", "⠇ "]),
    ('Q', ["⡎⢱", "⠣⠪"]),
    ('R', ["⣏⡱", "⠇⠱"]),
    ('S', ["⢎⡑", "⠢⠜"]),
    ('T', ["⢹⠁", "⠸ "]),
    ('U', ["⡇⢸", "⠣⠜"]),
    ('V', ["⡇⢸", "⠸⠃"]),
    ('W', ["⡇⢸", "⠟⠻"]),
    ('X', ["⢇⡸", "⠇⠸"]),
    ('Y', ["⢇⢸", " ⠇"]),
    ('Z', ["⢉⠝", "⠮⠤"]),
    ('0', ["⣎⣵", "⠫⠜"]),
    ('1', ["⢺", "⠼⠄"]),
    ('2', ["⠊⡱", "⠮⠤"]),
    ('3', ["⢉⡹", "⠤⠜"]),
    ('4', ["⢇⣸", "⠸"]),
    ('5', ["⣏⡉", "⠤⠜"]),
    ('6', ["⣎⡁", "⠣⠜"]),
    ('7', ["⠉⡹", "⠸"]),
    ('8', ["⢎⡱", "⠣⠜"]),
    ('9', ["⢎⣱", "⠠⠜"]),
];

/// L'art de la carte : 2 rangées de 3 cellules, les lettres étroites sont complétées à droite.
/// Repli : un point d'interrogation, une lettre hors table (accents, cyrillique) ne s'invente pas.
pub fn badge(name: &str) -> [String; 2] {
    let letter = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('?')
        .to_ascii_uppercase();
    match GLYPHS.iter().find(|(l, _)| *l == letter) {
        Some((_, rows)) => [pad(rows[0]), pad(rows[1])],
        None => ["?".to_string(), String::new()],
    }
}

/// Une rangée ramenée à 3 cellules, complétée d'espaces à droite.
fn pad(row: &str) -> String {
    let mut out: String = row.chars().take(3).collect();
    while out.chars().count() < 3 {
        out.push(' ');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'art est complété à 3 cellules ; ce qui compte est ce qui est dessiné.
    fn art(name: &str) -> [String; 2] {
        let rows = badge(name);
        [
            rows[0].trim_end().to_string(),
            rows[1].trim_end().to_string(),
        ]
    }

    #[test]
    fn la_lettre_vient_du_nom() {
        assert_eq!(art("nginx.service"), ["⡷⣸", "⠇⠹"]);
        assert_eq!(art("grafana"), ["⡎⠑", "⠣⠝"]);
        assert_eq!(art("1password"), ["⢺", "⠼⠄"]);
        assert_eq!(art("_private"), ["⣏⡱", "⠇"]);
    }

    #[test]
    fn une_lettre_hors_table_saffiche_comme_telle() {
        assert_eq!(badge("Éole"), ["?", ""]);
        assert_eq!(badge("..."), ["?", ""]);
    }

    #[test]
    fn chaque_rangee_tient_sur_trois_cellules() {
        for (letter, _) in GLYPHS {
            for line in badge(&letter.to_string()).iter() {
                assert_eq!(line.chars().count(), 3, "{letter} : {line}");
            }
        }
    }
}
