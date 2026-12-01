//! L'ascii art des cartes : le nom entier, dessiné en demi-blocs (`▀ ▄ █`).
//!
//! Un demi-bloc = un point de large sur deux de haut : un signe tient 5 colonnes sur 6 points, en
//! 3 rangées de terminal, avec des pleins sur toutes les polices. Grille 5×6 dessinée à la main,
//! dans l'esprit de `smbraille.tlf` (TOIlet, Sam Hocevar, 2006, licence WTFPL).

/// Table des signes : le nom décide, jamais le thème. Un signe = 6 lignes de 5 points, `#` =
/// allumé ; les lignes 2 et 3 tiennent dans la même rangée de terminal (moitié haute, moitié basse).
/// Les trois derniers signes sont les séparateurs des noms d'unités et de containers.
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
    ('.', [".....", ".....", ".....", ".....", ".....", "..#.."]),
    ('-', [".....", ".....", "#####", "#####", ".....", "....."]),
    ('_', [".....", ".....", ".....", ".....", "#####", "#####"]),
];

/// Nom sans signe de la table (accents, cyrillique, symboles) : un point d'interrogation.
const UNKNOWN: [&str; 6] = [".###.", "#...#", "...#.", "..#..", ".....", "..#.."];

const COLS: usize = 5;
/// Une signe de l'art occupe 5 colonnes plus une de séparateur.
const SIGN_W: usize = COLS + 1;

/// L'art de la carte : le nom entier en 3 rangées. `width` est la largeur d'écran disponible, en
/// colonnes de terminal : ce qui ne tient pas tombe, le nom entier se lit dans le titre de la carte.
pub fn badge(name: &str, width: usize) -> [String; 3] {
    let mut art = [String::new(), String::new(), String::new()];
    for (i, c) in name.chars().take(width / SIGN_W).enumerate() {
        if i > 0 {
            for line in art.iter_mut() {
                line.push(' ');
            }
        }
        for (row, pair) in grid(c).chunks(2).enumerate() {
            for col in 0..COLS {
                art[row].push(cell(pair[0], pair[1], col));
            }
        }
    }
    art
}

fn grid(c: char) -> &'static [&'static str; 6] {
    let upper = c.to_ascii_uppercase();
    match GLYPHS.iter().find(|(l, _)| *l == upper) {
        Some((_, rows)) => rows,
        None => &UNKNOWN,
    }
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
    fn le_nom_entier_se_dessine_signe_apres_signe() {
        // « ng » de nginx.service : la lettre N puis la lettre G, séparées d'une case.
        assert_eq!(
            badge("nginx.service", 12),
            ["█▄  █ ▄▀▀▀▀", "█▀▄ █ █  ▀█", "█  ▀█ ▀▄▄▄█"]
        );
    }

    #[test]
    fn la_lettre_seule_tient_cinq_colonnes() {
        assert_eq!(badge("nginx.service", 6), ["█▄  █", "█▀▄ █", "█  ▀█"]);
        assert_eq!(badge("grafana", 6), ["▄▀▀▀▀", "█  ▀█", "▀▄▄▄█"]);
        assert_eq!(badge("1password", 6), [" ▄█  ", "  █  ", " ▄█▄ "]);
        // Séparateur puis lettre : « _p » de _private.
        assert_eq!(
            badge("_private", 12),
            ["      █▀▀▀▄", "      █▄▄▄▀", "█████ █    "]
        );
    }

    /// Les séparateurs des noms d'unités et de containers sont dessinés, pas des points
    /// d'interrogation : « nginx.service » et « api-legacy » gardent leur nom lisible.
    #[test]
    fn les_separateurs_sont_dessines() {
        assert_eq!(badge(".", 6), ["     ", "     ", "  ▄  "]);
        assert_eq!(badge("-", 6), ["     ", "█████", "     "]);
        assert_eq!(badge("_", 6), ["     ", "     ", "█████"]);
    }

    #[test]
    fn un_signe_hors_table_saffiche_comme_tel() {
        assert_eq!(badge("Éole", 6), badge("~", 6));
        assert_eq!(badge("Éole", 6), ["▄▀▀▀▄", "  ▄▀ ", "  ▄  "]);
    }

    /// Le nom plus long que la place disponible : l'art s'arrête à la dernière signe complète,
    /// jamais une signe coupée ni une rangée plus large que la place.
    #[test]
    fn lart_sarrete_a_la_derniere_signe_complete() {
        let art = badge("grafana", 17);
        for line in &art {
            assert_eq!(line.chars().count(), 11, "2 signes = 5 + 1 + 5 : {line}");
        }
        assert!(badge("grafana", 5).iter().all(|l| l.is_empty()));
    }

    #[test]
    fn une_signe_tient_cinq_colonnes_sur_trois_rangees() {
        for (letter, _) in GLYPHS {
            let art = badge(&letter.to_string(), SIGN_W);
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
        assert_eq!(tracés.len(), 39 * 6 + 6);
        for (letter, row) in tracés {
            assert_eq!(row.chars().count(), COLS, "{letter} : {row}");
            assert!(
                row.chars().all(|c| c == '#' || c == '.'),
                "{letter} : {row}"
            );
        }
    }
}
