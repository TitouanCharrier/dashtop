//! L'ascii art des cartes : la première lettre du nom, dessinée en demi-blocs (`▀ ▄ █`).
//!
//! Un demi-bloc = un point de large sur deux de haut : la lettre tient dans 5 colonnes sur 6
//! points, en 3 rangées de terminal, avec des pleins sur toutes les polices. Grille 5×6 dessinée
//! à la main, dans l'esprit de `smbraille.tlf` (TOIlet, Sam Hocevar, 2006, licence WTFPL).

/// Table de lettres : le premier caractère alphanumérique du nom décide, jamais le thème.
/// Une lettre = 6 lignes de 5 points, `#` = allumé ; les lignes 2 et 3 tiennent dans la même
/// rangée de terminal (moitié haute, moitié basse).
const GLYPHS: &[(char, [&str; 6])] = &[
    ('A', [".###.", "#...#", "#...#", "#####", "#...#", "#...#"]),
    ('B', ["####.", "#...#", "####.", "#...#", "#...#", "####."]),
    ('C', [".####", "#....", "#....", "#....", "#....", ".####"]),
    ('D', ["####.", "#...#", "#...#", "#...#", "#...#", "####."]),
    ('E', ["#####", "#....", "####.", "#....", "#....", "#####"]),
    ('F', ["#####", "#....", "####.", "#....", "#....", "#...."]),
    ('G', [".####", "#....", "#..##", "#...#", "#...#", ".####"]),
    ('H', ["#...#", "#...#", "#####", "#...#", "#...#", "#...#"]),
    ('I', [".###.", "..#..", "..#..", "..#..", "..#..", ".###."]),
    ('J', ["..###", "...#.", "...#.", "...#.", "#..#.", ".##.."]),
    ('K', ["#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#."]),
    ('L', ["#....", "#....", "#....", "#....", "#....", "#####"]),
    ('M', ["#...#", "##.##", "#.#.#", "#...#", "#...#", "#...#"]),
    ('N', ["#...#", "##..#", "##..#", "#.#.#", "#..##", "#...#"]),
    ('O', [".###.", "#...#", "#...#", "#...#", "#...#", ".###."]),
    ('P', ["####.", "#...#", "#...#", "####.", "#....", "#...."]),
    ('Q', [".###.", "#...#", "#...#", "#...#", "#.#.#", ".##.#"]),
    ('R', ["####.", "#...#", "#...#", "####.", "#.#..", "#..##"]),
    ('S', [".####", "#....", "###..", "...##", "....#", "####."]),
    ('T', ["#####", "..#..", "..#..", "..#..", "..#..", "..#.."]),
    ('U', ["#...#", "#...#", "#...#", "#...#", "#...#", ".###."]),
    ('V', ["#...#", "#...#", "#...#", "#...#", ".#.#.", "..#.."]),
    ('W', ["#...#", "#...#", "#...#", "#.#.#", "#.#.#", ".#.#."]),
    ('X', ["#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#"]),
    ('Y', ["#...#", "#...#", ".#.#.", "..#..", "..#..", "..#.."]),
    ('Z', ["#####", "....#", "...#.", "..#..", ".#...", "#####"]),
    ('0', [".###.", "#...#", "#..##", "#.#.#", "##..#", ".###."]),
    ('1', ["..#..", ".##..", "..#..", "..#..", "..#..", ".###."]),
    ('2', [".###.", "#...#", "....#", "...#.", "..#..", "#####"]),
    ('3', ["####.", "....#", ".###.", "....#", "....#", "####."]),
    ('4', ["...##", "..#.#", ".#..#", "#####", "...#.", "...#."]),
    ('5', ["#####", "#....", "####.", "....#", "#...#", ".###."]),
    ('6', ["..###", ".#...", "#....", "####.", "#...#", ".###."]),
    ('7', ["#####", "....#", "...#.", "..#..", ".#...", ".#..."]),
    ('8', [".###.", "#...#", ".###.", "#...#", "#...#", ".###."]),
    ('9', [".###.", "#...#", "#...#", ".####", "...#.", "..#.."]),
];

/// Nom sans lettre ni chiffre, lettre hors table (accents, cyrillique) : un point d'interrogation.
const UNKNOWN: [&str; 6] = [".###.", "#...#", "...#.", "..#..", ".....", "..#.."];

const COLS: usize = 5;

/// L'art de la carte : 3 rangées de 5 colonnes, 5 points de large sur 6 de haut.
pub fn badge(name: &str) -> [String; 3] {
    let letter = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('?')
        .to_ascii_uppercase();
    let grid = match GLYPHS.iter().find(|(l, _)| *l == letter) {
        Some((_, rows)) => rows,
        None => &UNKNOWN,
    };
    let mut art = [String::new(), String::new(), String::new()];
    for (row, pair) in grid.chunks(2).enumerate() {
        for col in 0..COLS {
            art[row].push(cell(pair[0], pair[1], col));
        }
    }
    art
}

/// Une cellule de demi-bloc : le point du haut et celui du bas.
fn cell(top: &str, bottom: &str, col: usize) -> char {
    match (lit(top, col), lit(bottom, col)) {
        (true, true) => '█',
        (true, false) => '▀',
        (false, true) => '▄',
        (false, false) => ' ',
    }
}

fn lit(row: &str, col: usize) -> bool {
    row.as_bytes().get(col) == Some(&b'#')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_lettre_vient_du_nom() {
        assert_eq!(badge("nginx.service"), ["█▄  █", "█▀▄ █", "█  ▀█"]);
        assert_eq!(badge("grafana"), ["▄▀▀▀▀", "█  ▀█", "▀▄▄▄█"]);
        assert_eq!(badge("1password"), [" ▄█  ", "  █  ", " ▄█▄ "]);
        assert_eq!(badge("_private"), ["█▀▀▀▄", "█▄▄▄▀", "█    "]);
    }

    #[test]
    fn une_lettre_hors_table_saffiche_comme_telle() {
        assert_eq!(badge("Éole"), badge("..."));
        assert_eq!(badge("Éole"), ["▄▀▀▀▄", "  ▄▀ ", "  ▄  "]);
    }

    #[test]
    fn une_lettre_tient_cinq_colonnes_sur_trois_rangees() {
        for (letter, _) in GLYPHS {
            let art = badge(&letter.to_string());
            assert_eq!(art.len(), 3, "{letter}");
            for line in &art {
                assert_eq!(line.chars().count(), COLS, "{letter} : {line}");
            }
        }
    }

    /// La table est de la place de grille : un tracé mal recopié se voit ici.
    #[test]
    fn chaque_trace_est_une_grille_de_30_points() {
        let mut tracés: Vec<(char, &str)> = Vec::new();
        for (letter, rows) in GLYPHS {
            for row in rows {
                tracés.push((*letter, *row));
            }
        }
        for row in UNKNOWN {
            tracés.push(('?', row));
        }
        assert_eq!(tracés.len(), 36 * 6 + 6);
        for (letter, row) in tracés {
            assert_eq!(row.chars().count(), COLS, "{letter} : {row}");
            assert!(
                row.chars().all(|c| c == '#' || c == '.'),
                "{letter} : {row}"
            );
        }
    }
}
