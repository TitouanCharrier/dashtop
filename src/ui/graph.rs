//! Graphe braille de la série : U+2800, 2 échantillons et 4 niveaux par cellule.
//!
//! Pas de crate de sparkline : une grille de bits et le dégradé du thème.

use ratatui::style::Color;

use crate::ui::theme::{self, Theme};

/// Bits des points d'une cellule braille, par (colonne 0|1, niveau 0 = le plus bas).
const DOTS: [[u16; 4]; 2] = [
    [0x0008, 0x0004, 0x0002, 0x0001],
    [0x0200, 0x0100, 0x0080, 0x0040],
];

/// `width` cellules par `height` lignes de texte : la série tient exactement dans le panneau.
/// Une cellule porte deux échantillons ; sa couleur vient du maximum de sa colonne.
pub fn sparkline(
    points: &[f64],
    width: usize,
    height: usize,
    t: &Theme,
) -> Vec<(String, Vec<Color>)> {
    let levels = height * 4;
    if width == 0 || levels == 0 || points.is_empty() {
        return Vec::new();
    }
    let cols = width * 2;
    let max = points.iter().fold(0.0f64, |a, &b| a.max(b)).max(1.0);
    let start = points.len().saturating_sub(cols);
    let mut grid = vec![vec![0u16; width]; height];
    let mut colmax = vec![0.0f64; width];
    for (x, &v) in points[start..].iter().enumerate() {
        let ratio = (v / max).clamp(0.0, 1.0);
        let level = (ratio * (levels - 1) as f64).round() as usize;
        grid[height - 1 - level / 4][x / 2] |= DOTS[x % 2][level % 4];
        colmax[x / 2] = colmax[x / 2].max(ratio);
    }
    grid.iter()
        .map(|row| {
            let text = row
                .iter()
                .map(|bits| char::from_u32(0x2800 + u32::from(*bits)).unwrap_or(' '))
                .collect::<String>();
            (
                text,
                (0..width).map(|i| theme::ramp(t, colmax[i])).collect(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_cellule_vaut_deux_echantillons_quatre_niveaux() {
        // 2 points, 1 cellule, 1 ligne : le plus haut des deux allume son niveau.
        let (line, colors) = sparkline(&[0.0, 100.0], 1, 1, &Theme::default()).remove(0);
        assert_eq!(line.chars().count(), 1);
        // Niveau haut de la 2e colonne = dot 4 (U+2800 | 0x0040), plus le point bas de la 1re.
        assert_eq!(line.chars().next().unwrap() as u32, 0x2800 + 0x0048);
        assert_eq!(colors.len(), 1);
        assert_eq!(
            colors[0],
            theme::ramp(&Theme::default(), 1.0),
            "colonne à 100 % = dégradé plein"
        );
    }

    #[test]
    fn la_serie_au_dela_de_la_largeur_est_coupee() {
        let points: Vec<f64> = (0..1000).map(|i| i as f64).collect();
        let (line, _) = sparkline(&points, 10, 1, &Theme::default()).remove(0);
        assert_eq!(line.chars().count(), 10);
        // Les 20 derniers points sont dessinés, le min de la fenêtre est celle du point 980.
        let (_, colors) = sparkline(&points, 10, 1, &Theme::default()).remove(0);
        assert_eq!(colors[0], theme::ramp(&Theme::default(), 980.0 / 999.0));
    }

    #[test]
    fn vide_et_etroit_ne_paniquent_pas() {
        assert!(sparkline(&[], 10, 1, &Theme::default()).is_empty());
        assert!(sparkline(&[1.0], 0, 1, &Theme::default()).is_empty());
        assert!(sparkline(&[1.0], 4, 0, &Theme::default()).is_empty());
    }

    #[test]
    fn valeur_nulle_garde_un_point_en_bas() {
        // Une série plate à 0 : le graphe reste visible, il ne devient pas une ligne vide.
        let (line, colors) = sparkline(&[0.0, 0.0, 0.0, 0.0], 2, 1, &Theme::default()).remove(0);
        assert!(
            line.chars().all(|c| c as u32 != 0x2800),
            "aucune cellule vide : {line}"
        );
        assert_eq!(colors[0], theme::ramp(&Theme::default(), 0.0));
    }

    #[test]
    fn linterpolation_de_degrade() {
        // Le dégradé dépend du terminal (RGB vrai ou 3 paliers ANSI) : on compare les paliers
        // entre eux, pas à une palette.
        let t = Theme::default();
        assert_eq!(
            theme::ramp(&t, -1.0),
            theme::ramp(&t, 0.0),
            "hors bornes : piqué"
        );
        assert_eq!(theme::ramp(&t, 2.0), theme::ramp(&t, 1.0));
        assert_ne!(theme::ramp(&t, 0.0), theme::ramp(&t, 1.0));
        let mid = theme::ramp(&t, 0.5);
        assert_ne!(mid, theme::ramp(&t, 0.0));
        assert_ne!(mid, theme::ramp(&t, 1.0));
    }
}
