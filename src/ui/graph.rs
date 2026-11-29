//! Graphe en aire braille, copié de btop (`src/btop_draw.cpp`, `Graph::_create`) : une cellule
//! porte deux échantillons consécutifs, chacun quantifié sur 5 niveaux, la table des 25 cellules
//! encode le passage de la valeur précédente à la valeur courante.
//!
//! L'échelle vient de l'appelant (`App::graph_scale`) et ne bouge pas d'un tick à l'autre : une
//! colonne déjà dessinée garde la même hauteur en défilant, le graphe ne se remet pas à l'échelle.

use ratatui::style::Color;

use crate::ui::theme::{self, Theme};

/// Table de btop (`graph_symbols.braille_up`) : (niveau précédent, niveau courant) sur 0..4.
const BRAILLE: [char; 25] = [
    ' ', '⢀', '⢠', '⢰', '⢸', '⡀', '⣀', '⣠', '⣰', '⣸', '⡄', '⣄', '⣤', '⣴', '⣼', '⡆', '⣆', '⣦', '⣶',
    '⣾', '⡇', '⣇', '⣧', '⣷', '⣿',
];

/// `width` cellules par `height` rangées, chaque cellule portant deux échantillons.
/// `scale` est la valeur qui remplit le graphe : l'échelle adaptative de l'entité (`App::graph_scale`),
/// la même pour toutes les séries. La série courte laisse la gauche du panneau en espace (btop).
pub fn bars(
    points: &[f64],
    width: usize,
    height: usize,
    t: &Theme,
    scale: f64,
) -> Vec<(String, Vec<Color>)> {
    if width == 0 || height == 0 || points.is_empty() {
        return Vec::new();
    }
    let count = width * 2;
    // Échelle inconnue (entité tout juste vue) : le pic de la série, en attendant l'échelle de l'app.
    let top = if scale > 0.0 {
        scale
    } else {
        points.iter().fold(0.0f64, |a, &b| a.max(b)).max(1.0)
    };
    let start = points.len().saturating_sub(count);
    let series = &points[start..];
    let pct = |v: f64| (v / top * 100.0).clamp(0.0, 100.0);
    // Marge de quantification de btop : 0,3 sur une rangée, 0,1 au-delà.
    let margin = if height == 1 { 0.3 } else { 0.1 };
    let quant = |v: f64, high: f64, low: f64, floor: usize| -> usize {
        if v >= high {
            4
        } else if v <= low {
            floor
        } else {
            ((v - low) * 4.0 / (high - low) + margin)
                .round()
                .clamp(floor as f64, 4.0) as usize
        }
    };

    let mut last = if start > 0 {
        pct(points[start - 1])
    } else {
        0.0
    };
    let off = width - series.len().div_ceil(2);
    let mut grid = vec![vec![' '; width]; height];
    let mut cellmax = vec![0.0f64; width];
    for (i, &p) in series.iter().enumerate() {
        let cur = pct(p);
        let cell = off + i / 2;
        cellmax[cell] = cellmax[cell].max(last.max(cur));
        for (h, line) in grid.iter_mut().enumerate() {
            // Btop découpe les 100 % en `height` bandes ; le zéro ne descend sous le 1er niveau
            // que dans la bande du bas (`no_zero`) : au-dessus, une colonne basse reste vide,
            // jamais un point suspendu au-dessus du vide.
            let high = if height > 1 {
                (100.0 * (height - h) as f64 / height as f64).round()
            } else {
                100.0
            };
            let low = if height > 1 {
                (100.0 * (height - h - 1) as f64 / height as f64).round()
            } else {
                0.0
            };
            let floor = usize::from(h + 1 == height);
            // btop : la moitié gauche de la toute première cellule reste vide, elle n'a pas de
            // valeur qui la précède.
            let prev_floor = if start == 0 && i == 0 { 0 } else { floor };
            line[cell] =
                BRAILLE[quant(last, high, low, prev_floor) * 5 + quant(cur, high, low, floor)];
        }
        last = cur;
    }

    grid.into_iter()
        .enumerate()
        .map(|(row, cells)| {
            let colors = (0..width)
                .map(|c| {
                    // Un caractère braille porte une seule couleur. Sur une rangée, btop teinte la
                    // cellule d'après sa valeur ; sur plusieurs rangées, la rangée entière porte la
                    // sienne : rouge en haut, vert en bas.
                    let ratio = if height == 1 {
                        cellmax[c] / 100.0
                    } else {
                        1.0 - row as f64 / height as f64
                    };
                    theme::ramp(t, ratio)
                })
                .collect();
            (cells.into_iter().collect(), colors)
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
        let rows = bars(&[100.0, 100.0, 0.0], 1, 1, &t(), 100.0);
        assert_eq!(rows[0].0.chars().next().unwrap(), '⣇');
        // Zéro plat : le premier niveau reste visible, jamais de ligne vide.
        let rows = bars(&[0.0, 0.0], 1, 1, &t(), 100.0);
        assert_eq!(rows[0].0.chars().next().unwrap(), '⣀');
    }

    #[test]
    fn le_remplissage_monte_de_la_ligne_du_bas_vers_celle_du_haut() {
        // Deux cellules sur deux rangées : mi-charge à gauche, pleine à droite.
        let rows = bars(&[0.5, 0.5, 1.0, 1.0], 2, 2, &t(), 1.0);
        assert_eq!(rows[1].0, "⣿⣿", "rangée du bas : {}", rows[1].0);
        assert_eq!(rows[0].0, " ⣿", "rangée du haut : {}", rows[0].0);
    }

    /// Btop colore la rangée entière d'après sa hauteur : rouge en haut, vert en bas.
    #[test]
    fn la_couleur_d_une_rangee_vient_de_sa_hauteur() {
        let theme = t();
        let rows = bars(&[0.0, 0.0, 100.0, 100.0], 2, 1, &theme, 100.0);
        assert_eq!(
            rows[0].1[0],
            theme::ramp(&theme, 0.0),
            "cellule basse : teinte du bas du dégradé"
        );
        assert_eq!(
            rows[0].1[1],
            theme::ramp(&theme, 1.0),
            "cellule pleine : teinte du haut du dégradé"
        );
        assert_ne!(theme::ramp(&theme, 0.0), theme::ramp(&theme, 1.0));

        let rows = bars(&[1.0; 4], 2, 2, &theme, 1.0);
        assert_eq!(rows[0].1[0], theme::ramp(&theme, 1.0), "rangée du haut");
        assert_eq!(rows[1].1[0], theme::ramp(&theme, 0.5), "rangée du bas");
    }

    /// Dégradé vertical sur trois rangées, le modèle de btop : 100, 67 puis 33.
    #[test]
    fn une_colonne_pleine_est_verte_en_bas_et_rouge_en_haut() {
        let theme = t();
        let rows = bars(&[1.0; 6], 3, 3, &theme, 1.0);
        assert_eq!(
            rows[2].1[0],
            theme::ramp(&theme, 1.0 / 3.0),
            "rangée du bas"
        );
        assert_eq!(
            rows[1].1[0],
            theme::ramp(&theme, 2.0 / 3.0),
            "rangée du milieu"
        );
        assert_eq!(rows[0].1[0], theme::ramp(&theme, 1.0), "rangée du haut");
        assert_ne!(
            rows[2].1[0], rows[0].1[0],
            "bas et haut ne se ressemblent pas"
        );
    }

    #[test]
    fn le_graphe_tient_dans_le_panneau() {
        let rows = bars(&[1.0, 2.0, 3.0, 4.0], 2, 1, &t(), 4.0);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.chars().count(), 2);
        assert_eq!(rows[0].1.len(), 2);
    }

    #[test]
    fn une_serie_vide_ne_dessine_rien() {
        assert!(bars(&[], 4, 1, &t(), 100.0).is_empty());
        assert!(bars(&[1.0], 0, 1, &t(), 100.0).is_empty());
    }

    /// Une série plus courte que le panneau laisse la gauche en espace, le présent à droite (btop).
    #[test]
    fn une_serie_courte_se_place_a_droite() {
        let rows = bars(&[0.5, 1.0], 3, 1, &t(), 1.0);
        let cells: Vec<char> = rows[0].0.chars().collect();
        assert_eq!(cells[0], ' ', "gauche : espace");
        assert_eq!(cells[2], '⣼', "droite : 0,5 puis 1,0 : {cells:?}");
    }

    /// Le graphe est une ligne continue : chaque cellule relie la valeur qui la précède à la
    /// sienne, jamais un point posé sans liaison.
    #[test]
    fn la_ligne_est_continue() {
        let rows = bars(&[1.0, 0.1, 1.0, 0.1], 2, 1, &t(), 1.0);
        assert_eq!(rows[0].0, "⣇⣇", "100 puis 10, deux fois : {}", rows[0].0);
    }

    /// Échelle collée aux données (1,3 fois la moyenne, comme btop) : une série à 77 % de son
    /// échelle monte dans la rangée du haut d'un graphe à deux rangées, elle ne végète pas en bas.
    #[test]
    fn une_serie_moyenne_remplit_les_deux_rangees() {
        let rows = bars(&[0.77, 0.77, 0.77, 0.77], 2, 2, &t(), 1.0);
        assert!(
            rows[0].0.chars().all(|c| c != ' '),
            "rangée du haut desservie : {}",
            rows[0].0
        );
    }

    /// L'échelle est celle de l'app : un pic sorti du panneau ne change pas la hauteur des
    /// colonnes voisines, le graphe défile sans se remettre à l'échelle.
    #[test]
    fn un_pic_ne_remets_pas_le_graphe_a_lechelle() {
        let seul = bars(&[25.0, 25.0], 1, 1, &t(), 100.0)[0].0.clone();
        let avec_pic = bars(&[100.0, 100.0, 25.0, 25.0], 2, 1, &t(), 100.0)[0]
            .0
            .clone();
        assert_eq!(
            seul.chars().next().unwrap(),
            avec_pic.chars().last().unwrap(),
            "25 % sur échelle fixe 100 : {seul} puis {avec_pic}"
        );
    }

    /// Graphe à deux rangées : sous la bande du haut, la rangée du haut reste vide. Un point y
    /// apparaître serait un point suspendu au-dessus du vide, ce que la version brisée dessinait.
    #[test]
    fn une_colonne_basse_ne_laisse_rien_dans_la_rangee_du_haut() {
        let rows = bars(&[20.0, 20.0, 20.0, 20.0], 2, 2, &t(), 100.0);
        assert_eq!(rows[0].0, "  ", "rangée du haut sous 50 % : {}", rows[0].0);
        assert!(
            rows[1].0.chars().all(|c| c != ' '),
            "rangée du bas : {}",
            rows[1].0
        );
    }
}
