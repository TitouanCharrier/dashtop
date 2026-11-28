//! Graphe braille de la série : U+2800, 2 échantillons et 4 niveaux par cellule.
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
    let mut colmax = vec![0.0f64; cols];
    for (x, &p) in points[start..].iter().enumerate() {
        let level = ((p / max * levels as f64).floor() as usize).min(levels - 1);
        colmax[x] = colmax[x].max(p);
        grid[(levels - 1 - level) / 4][x / 2] |= DOTS[x % 2][level % 4];
    }
    let max_col = colmax.iter().fold(0.0f64, |a, &b| a.max(b));
    (0..height)
        .map(|row| {
            let mut s = String::new();
            let mut colors = Vec::with_capacity(width);
            for (c, &bits) in grid[row].iter().enumerate() {
                let idx = c * 2;
                let v = colmax[idx].max(colmax[idx + 1]);
                let ratio = if max_col > 0.0 { v / max_col } else { 0.0 };
                s.push(char::from_u32(0x2800 + bits as u32).unwrap_or(' '));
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
    fn un_niveau_bas_allume_les_points_du_bas_et_un_niveau_haut_ceux_du_haut() {
        let bas = sparkline(&[0.0, 0.0], 1, 1, &t())[0].0.clone();
        let haut = sparkline(&[1.0, 1.0], 1, 1, &t())[0].0.clone();
        assert_eq!(bas.chars().next().unwrap() as u32, 0x2800 + 0xC0);
        assert_eq!(haut.chars().next().unwrap() as u32, 0x2800 + 0x03);
    }

    #[test]
    fn un_point_montant_monte_dans_la_cellule() {
        let bas = sparkline(&[0.0], 1, 1, &t())[0].0.clone();
        let haut = sparkline(&[1.0], 1, 1, &t())[0].0.clone();
        // Le point bas touche la ligne du bas de la cellule, le point haut la ligne du haut.
        assert_eq!(bas.chars().next().unwrap() as u32 & 0x03, 0);
        assert_eq!(haut.chars().next().unwrap() as u32 & 0xC0, 0);
    }

    #[test]
    fn le_graphe_tient_dans_le_panneau_et_se_degrade_sur_la_largeur() {
        let rows = sparkline(&[1.0, 2.0, 3.0, 4.0], 2, 1, &t());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.chars().count(), 2);
        assert_eq!(rows[0].1.len(), 2);
    }

    #[test]
    fn une_serie_vide_ne_dessine_rien() {
        assert!(sparkline(&[], 4, 1, &t()).is_empty());
        assert!(sparkline(&[1.0], 0, 1, &t()).is_empty());
    }
}
