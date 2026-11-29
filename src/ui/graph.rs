//! Graphe en aire braille, le modèle de btop : la série est étalée sur toute la largeur du panneau
//! (plateaux quand elle est courte), la colonne est pleine du bas jusqu'au niveau.
//!
//! Pas de crate de sparkline : une grille de bits et le dégradé du thème.

use ratatui::style::Color;

use crate::ui::theme::{self, Theme};

/// Bits des points d'une cellule, par (colonne 0|1, niveau 0 = le plus bas).
/// Les points braille sont numérotés 1..6 du haut vers le bas, colonne gauche puis droite :
/// un niveau bas allume donc les points du bas (7 et 8), un niveau haut les points 1 et 2.
const DOTS: [[u16; 4]; 2] = [
    [0x0040, 0x0010, 0x0004, 0x0001],
    [0x0080, 0x0020, 0x0008, 0x0002],
];

/// `width` cellules par `height` lignes de texte : la série tient exactement dans le panneau.
/// Une cellule porte deux colonnes. Toute colonne est dessinée, sans trou dans le panneau, et
/// part de la ligne de base : jamais un point avec du vide sous lui.
pub fn bars(points: &[f64], width: usize, height: usize, t: &Theme) -> Vec<(String, Vec<Color>)> {
    let levels = height * 4;
    if width == 0 || levels == 0 || points.is_empty() {
        return Vec::new();
    }
    let cols = width * 2;
    let max = points.iter().fold(0.0f64, |a, &b| a.max(b)).max(1.0);
    let series = &points[points.len().saturating_sub(cols)..];
    let mut grid = vec![vec![0u16; width]; height];
    let mut colmax = vec![0.0f64; cols];
    for x in 0..cols {
        // Chaque colonne de l'écran reçoit un échantillon : la série courte s'étale en plateaux,
        // la série longue tient 1 pour 1 sur les dernières colonnes.
        let p = series[x * series.len() / cols];
        colmax[x] = p;
        let level = ((p / max * levels as f64).floor() as usize).min(levels - 1);
        // L'aire est remplie : tous les points sous le niveau sont allumés, comme dans btop.
        for l in 0..=level {
            grid[(levels - 1 - l) / 4][x / 2] |= DOTS[x % 2][l % 4];
        }
    }
    (0..height)
        .map(|row| {
            let mut s = String::new();
            let mut colors = Vec::with_capacity(width);
            for (c, &bits) in grid[row].iter().enumerate() {
                let v = colmax[c * 2].max(colmax[c * 2 + 1]);
                s.push(char::from_u32(0x2800 + bits as u32).unwrap_or(' '));
                // Un caractère braille porte une seule couleur : comme btop, la teinte vient de la
                // hauteur de la cellule, bornée par la valeur de la colonne. Vert en bas, orange
                // au milieu, rouge en haut ; une colonne basse reste verte jusqu'en haut.
                let ratio = (v / max).min((height - row) as f64 / height as f64);
                colors.push(theme::ramp(t, ratio));
            }
            (s, colors)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme;

    fn t() -> Theme {
        theme::resolve("nord", &theme::Themes::new())
    }

    #[test]
    fn une_colonne_pleine_allume_les_quatre_points_et_une_colonne_basse_le_point_du_bas() {
        let haut = bars(&[1.0, 1.0], 1, 1, &t())[0].0.clone();
        let bas = bars(&[0.0, 0.0], 1, 1, &t())[0].0.clone();
        assert_eq!(haut.chars().next().unwrap() as u32, 0x2800 + 0xFF);
        assert_eq!(bas.chars().next().unwrap() as u32, 0x2800 + 0xC0);
    }

    #[test]
    fn le_remplissage_monte_de_la_ligne_du_bas_vers_celle_du_haut() {
        // Deux colonnes sur deux lignes : mi-charge à gauche, pleine à droite.
        let rows = bars(&[0.5, 0.5, 1.0, 1.0], 2, 2, &t());
        assert_eq!(
            rows[1].0, "\u{28ff}\u{28ff}",
            "ligne du bas : {}",
            rows[1].0
        );
        assert_eq!(
            rows[0].0, "\u{28c0}\u{28ff}",
            "ligne du haut : {}",
            rows[0].0
        );
    }

    #[test]
    fn la_couleur_d_une_colonne_vient_de_sa_hauteur() {
        let rows = bars(&[0.0, 0.0, 90.0, 90.0], 2, 1, &t());
        let t0 = theme::ramp(&t(), 0.0);
        let t1 = theme::ramp(&t(), 1.0);
        assert_eq!(rows[0].1[0], t0, "colonne basse : teinte du bas du dégradé");
        assert_eq!(
            rows[0].1[1], t1,
            "colonne pleine : teinte du haut du dégradé"
        );
        assert_ne!(t0, t1);
    }

    /// Dégradé vertical, le modèle de btop : vert en bas, orange au milieu, rouge en haut.
    #[test]
    fn une_colonne_pleine_est_verte_en_bas_et_rouge_en_haut() {
        let theme = t();
        let rows = bars(&[1.0; 6], 3, 3, &theme);
        assert_eq!(
            rows[2].1[0],
            theme::ramp(&theme, 1.0 / 3.0),
            "rangée du bas : teinte basse"
        );
        assert_eq!(
            rows[1].1[0],
            theme::ramp(&theme, 2.0 / 3.0),
            "rangée du milieu : teinte médiane"
        );
        assert_eq!(
            rows[0].1[0],
            theme::ramp(&theme, 1.0),
            "rangée du haut : teinte haute"
        );
        assert_ne!(
            rows[2].1[0], rows[0].1[0],
            "bas et haut ne se ressemblent pas"
        );

        // Une colonne basse ne monte pas dans les teintes hautes : elle reste de sa teinte.
        let rows = bars(&[0.05, 0.05, 1.0, 0.05, 1.0, 0.05], 3, 3, &theme);
        let basse = theme::ramp(&theme, 0.05);
        for (row, (_, colors)) in rows.into_iter().enumerate() {
            assert_eq!(colors[0], basse, "colonne basse, rangée {row}");
        }
    }

    #[test]
    fn le_graphe_tient_dans_le_panneau() {
        let rows = bars(&[1.0, 2.0, 3.0, 4.0], 2, 1, &t());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.chars().count(), 2);
        assert_eq!(rows[0].1.len(), 2);
    }

    #[test]
    fn une_serie_vide_ne_dessine_rien() {
        assert!(bars(&[], 4, 1, &t()).is_empty());
        assert!(bars(&[1.0], 0, 1, &t()).is_empty());
    }

    /// Une série plus courte que le graphe s'étale sur toute la largeur : aucune colonne vide.
    #[test]
    fn une_serie_courte_remplit_tout_le_graphe() {
        let rows = bars(&[0.5, 1.0], 3, 1, &t());
        let cells: Vec<u32> = rows[0].0.chars().map(|c| c as u32).collect();
        assert_eq!(cells[0], 0x2800 + 0xFC, "gauche : plateaux de 0,5");
        assert_eq!(
            cells[2],
            0x2800 + 0xFF,
            "droite : plateaux de 1,0 : {cells:?}"
        );
    }

    /// Le tracé part de la ligne de base : une colonne basse n'allume que le point du bas, jamais
    /// un point isolé au milieu du panneau.
    #[test]
    fn le_tracé_part_de_la_ligne_de_base() {
        let rows = bars(&[1.0, 0.1, 1.0, 0.1], 2, 2, &t());
        assert_eq!(
            rows[1].0.chars().next().unwrap() as u32,
            0x2800 + 0xD5,
            "ligne du bas : pics pleins + point de base du creux"
        );
        assert_eq!(
            rows[0].0.chars().next().unwrap() as u32,
            0x2800 + 0x55,
            "ligne du haut : les pics seuls, aucun point isolé"
        );
    }
}
