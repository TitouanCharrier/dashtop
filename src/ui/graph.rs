//! Graphe en aire braille, copié de btop (`src/btop_draw.cpp`, table `braille_up`) : une cellule
//! porte deux échantillons consécutifs, chacun quantifié sur 5 niveaux, la table des 25 cellules
//! encode le passage de la valeur précédente à la valeur courante. Le zéro reste visible dans la
//! rangée du bas (`graph_no_zero`), et une série courte laisse la gauche du panneau en espace.

use ratatui::style::Color;

use crate::ui::theme::{self, Theme};

/// Table de btop : (valeur précédente, valeur courante) toutes deux sur 0..4 → cellule braille.
/// En `&'static str` : une cellule par Span, et `char::to_string` allouerait par cellule à
/// chaque redraw.
const BRAILLE: [&str; 25] = [
    " ", "⢀", "⢠", "⢰", "⢸", "⡀", "⣀", "⣠", "⣰", "⣸", "⡄", "⣄", "⣤", "⣴", "⣼", "⡆", "⣆", "⣦", "⣶",
    "⣾", "⡇", "⣇", "⣧", "⣷", "⣿",
];

/// `width` cellules par `height` lignes de texte, chaque cellule portant deux échantillons.
/// Le dégradé de la cellule suit la plus haute de ses deux valeurs, comme dans btop.
pub fn bars(
    points: &[f64],
    width: usize,
    height: usize,
    t: &Theme,
) -> Vec<(Vec<&'static str>, Vec<Color>)> {
    if width == 0 || height == 0 || points.is_empty() {
        return Vec::new();
    }
    let count = width * 2;
    let start = points.len().saturating_sub(count);
    let series = &points[start..];
    // L'échelle porte sur la fenêtre affichée, pas sur toute la série : un pic hors écran ne doit
    // pas aplatisser le graphe courant.
    let max = series.iter().fold(1.0f64, |a, &b| a.max(b));
    let pct = |v: f64| v / max * 100.0;
    let ramp = theme::Ramp::new(t);
    // Btop : marge 0,3 sur une ligne, 0,1 au-delà. `graph_no_zero` ne vaut que pour la rangée du bas
    // (`horizon == height - 1`) : dans les rangées du haut, une valeur sous sa bande reste vide, sans
    // quoi chaque rangée se dessine comme un graphe d'une ligne posé au-dessus du suivant.
    let m = if height == 1 { 0.3 } else { 0.1 };
    let quant = |v: f64, high: f64, low: f64, floor: usize| -> usize {
        if v >= high {
            4
        } else if v <= low {
            floor
        } else {
            ((v - low) * 4.0 / (high - low) + m)
                .round()
                .clamp(floor as f64, 4.0) as usize
        }
    };
    let mut last = if start > 0 {
        pct(points[start - 1])
    } else {
        0.0
    };
    // Série courte : le présent reste à droite, la gauche du panneau reste vide (btop).
    let off = width - series.len().div_ceil(2);
    let mut grid = vec![vec![" "; width]; height];
    let mut cellmax = vec![0.0f64; width];
    // Bandes de chaque rangée : bornes fixes, calculées une fois (pas par point ni par rangée).
    let bands: Vec<(f64, f64)> = (0..height)
        .map(|h| {
            if height > 1 {
                (
                    (100.0 * (height - h) as f64 / height as f64).round(),
                    (100.0 * (height - h - 1) as f64 / height as f64).round(),
                )
            } else {
                (100.0, 0.0)
            }
        })
        .collect();
    for (i, &p) in series.iter().enumerate() {
        let cur = pct(p);
        let cell = off + i / 2;
        cellmax[cell] = cellmax[cell].max(last.max(cur));
        for (h, line) in grid.iter_mut().enumerate() {
            let (high, low) = bands[h];
            let floor = if h == height - 1 { 1 } else { 0 };
            line[cell] = BRAILLE[quant(last, high, low, floor) * 5 + quant(cur, high, low, floor)];
        }
        last = cur;
    }
    grid.into_iter()
        .enumerate()
        .map(|(row, cells)| {
            let colors = (0..width)
                .map(|c| {
                    // Un caractère braille porte une seule couleur : la teinte vient de la valeur
                    // de la cellule, bornée par la rangée (vert en bas, rouge en haut).
                    let ratio = (cellmax[c] / 100.0).min((height - row) as f64 / height as f64);
                    ramp.color(ratio)
                })
                .collect();
            (cells, colors)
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

    /// La cellule encode le passage de la valeur précédente à la courante, table de btop.
    #[test]
    fn la_cellule_encode_les_deux_valeurs_voisines() {
        // 100 puis 0 : colonne gauche pleine, droite au premier niveau.
        let rows = bars(&[100.0, 100.0, 0.0], 1, 1, &t());
        assert_eq!(rows[0].0[0].chars().next().unwrap(), '⣇');
        // Zéro plat : le premier niveau reste visible, jamais de ligne vide.
        let rows = bars(&[0.0, 0.0], 1, 1, &t());
        assert_eq!(rows[0].0[0].chars().next().unwrap(), '⣀');
    }

    /// Un graphe de deux rangées se remplit du bas vers le haut : mi-charge = une rangée, charge
    /// pleine = les deux. La rangée du haut rend la valeur vide au-dessus de sa bande, jamais un
    /// premier niveau (btop : `graph_no_zero` ne vaut que pour la rangée du bas).
    #[test]
    fn le_remplissage_monte_de_la_ligne_du_bas_vers_celle_du_haut() {
        // Deux cellules sur deux lignes : mi-charge à gauche, pleine à droite.
        let rows = bars(&[0.5, 0.5, 1.0, 1.0], 2, 2, &t());
        assert_eq!(
            rows[1].0.concat(),
            "⣿⣿",
            "ligne du bas : {}",
            rows[1].0.concat()
        );
        assert_eq!(
            rows[0].0.concat(),
            " ⣿",
            "ligne du haut : {}",
            rows[0].0.concat()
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
        assert_eq!(rows[0].0.len(), 2);
        assert_eq!(rows[0].1.len(), 2);
    }

    #[test]
    fn une_serie_vide_ne_dessine_rien() {
        assert!(bars(&[], 4, 1, &t()).is_empty());
        assert!(bars(&[1.0], 0, 1, &t()).is_empty());
    }

    /// Une série plus courte que le panneau laisse la gauche en espace, le présent à droite (btop).
    #[test]
    fn une_serie_courte_se_place_a_droite() {
        let rows = bars(&[0.5, 1.0], 3, 1, &t());
        let cells: Vec<char> = rows[0].0.iter().flat_map(|s| s.chars()).collect();
        assert_eq!(cells[0], ' ', "gauche : espace");
        assert_eq!(cells[2], '⣼', "droite : 0,5 puis 1,0 : {cells:?}");
    }

    /// Un pic hors de la fenêtre affichée ne doit pas étirer l'échelle et aplatisser le graphe.
    #[test]
    fn un_pic_hors_fenetre_n_aplatit_pas_le_graphe() {
        // Pic il y a 5 points ; la fenêtre (width 2 = 4 points) ne le contient pas.
        let points: Vec<f64> = vec![5.0; 5]
            .into_iter()
            .chain([100.0])
            .chain(vec![5.0; 4])
            .collect();
        let rows = bars(&points, 2, 1, &t());
        assert_eq!(
            rows[0].0[0].chars().next().unwrap(),
            '⣿',
            "5.0 = plein de la fenêtre, pas 5 % de l'échelle étirée par le pic : {}",
            rows[0].0.concat()
        );
    }

    /// Le graphe est une ligne continue : chaque cellule relie la valeur qui la précède à la
    /// sienne, jamais un point posé sans liaison.
    #[test]
    fn la_ligne_est_continue() {
        let rows = bars(&[1.0, 0.1, 1.0, 0.1], 2, 1, &t());
        assert_eq!(
            rows[0].0.concat(),
            "⣇⣇",
            "100 puis 10, deux fois : {}",
            rows[0].0.concat()
        );
    }
}
