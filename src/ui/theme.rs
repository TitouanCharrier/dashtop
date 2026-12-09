//! Thèmes : les palettes de bashtop, un thème nommé quelconque défini dans la config, cycle
//! clavier `t`.
//!
//! Les noms et les couleurs viennent des thèmes livrés avec bashtop (`themes/index.txt` :
//! default_black, flat-remix, flat-remix-light, greyscale, gruvbox_dark, monokai, nord,
//! solarized_dark, whiteout), plus catppuccin-mocha. `main_bg` d'un thème bashtop laissé vide =
//! fond du terminal (`Color::Reset`), comme chez lui.
//!
//! `selected` : bashtop donne un fond *et* un texte ; l'UI n'a qu'un fond, pris contrasté avec
//! `ink`. `good`/`warn`/`bad` n'existent pas chez bashtop (statuts dashtop), pris dans la palette.

use ratatui::style::Color;
use serde::Deserialize;

/// `ink` = texte principal, `muted` = texte secondaire, `accent` = titres et raccourcis,
/// `selected` = fond de la ligne sélectionnée, `bg` = fond des panneaux.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Nom du thème, tel qu'il s'écrit dans `config.toml` et au sélecteur `t`.
    pub name: &'static str,
    pub bg: Color,
    pub ink: Color,
    pub muted: Color,
    pub accent: Color,
    pub selected: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
}

/// Les thèmes disponibles, dans l'ordre du cycle `t`.
pub const NAMES: [&str; 10] = [
    "catppuccin-mocha",
    "default_black",
    "flat-remix",
    "flat-remix-light",
    "greyscale",
    "gruvbox_dark",
    "monokai",
    "nord",
    "solarized_dark",
    "whiteout",
];

// nom, bg (vide = fond du terminal), ink, muted, accent, selected, good, warn, bad
const PALETTES: [&[&str; 9]; 10] = [
    &[
        "catppuccin-mocha",
        "1e1e2e",
        "cdd6f4",
        "45475a",
        "89b4fa",
        "313244",
        "a6e3a1",
        "f9e2af",
        "f38ba8",
    ],
    &[
        "default_black",
        "000000",
        "cccccc",
        "404040",
        "909090",
        "505050",
        "0de756",
        "ffdf5f",
        "ff5f5f",
    ],
    &[
        "flat-remix",
        "",
        "e6e6e6",
        "5c5f66",
        "367bf0",
        "1f2125",
        "2bc764",
        "fef602",
        "e1324b",
    ],
    &[
        "flat-remix-light",
        "e4e4e7",
        "272a34",
        "80848e",
        "367bf0",
        "9db2ff",
        "2bc764",
        "a07800",
        "e1324b",
    ],
    &[
        "greyscale",
        "000000",
        "bbbbbb",
        "303030",
        "909090",
        "505050",
        "c8c8c8",
        "909090",
        "606060",
    ],
    &[
        "gruvbox_dark",
        "1d2021",
        "a89984",
        "665c54",
        "d79921",
        "3c3836",
        "b8bb26",
        "fabd2f",
        "fb4934",
    ],
    &[
        "monokai", "", "f8f8f2", "75715e", "f92672", "3e3d37", "a6e22e", "e6db74", "f92672",
    ],
    &[
        "nord", "2e3440", "d8dee9", "4c566a", "88c0d0", "3b4252", "a3be8c", "ebcb8b", "bf616a",
    ],
    &[
        "solarized_dark",
        "002b36",
        "eee8d5",
        "586e75",
        "b58900",
        "073642",
        "859900",
        "b58900",
        "dc322f",
    ],
    &[
        "whiteout", "ffffff", "303030", "a0a0a0", "284d75", "bbd4ee", "03521d", "6b5a00", "7e2626",
    ],
];

/// Thème défini dans `config.toml` (`[themes.moi]`) ou écrit par Stylix : tous les champs sont
/// optionnels, ce qui manque vient du thème nommé `base`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ThemeSpec {
    pub bg: Option<String>,
    pub ink: Option<String>,
    pub muted: Option<String>,
    pub accent: Option<String>,
    pub selected: Option<String>,
    pub good: Option<String>,
    pub warn: Option<String>,
    pub bad: Option<String>,
    /// Palette de départ, "nord" par exemple. Le thème reste un thème connu, simplement retouché.
    #[serde(default)]
    pub base: String,
}

pub type Themes = std::collections::HashMap<String, ThemeSpec>;

/// Résout un thème nommé : la table `[themes]` de la config d'abord, les palettes livrées ensuite,
/// le défaut en dernier avec un `tracing::warn` (règle n°3 : on affiche, on ne panique pas).
pub fn resolve(name: &str, custom: &Themes) -> Theme {
    if let Some(spec) = custom.get(name) {
        let base = resolve_builtin(if spec.base.is_empty() {
            NAMES[0]
        } else {
            &spec.base
        })
        .unwrap_or_else(|| resolve_builtin(NAMES[0]).unwrap());
        return apply(base, name, spec);
    }
    match resolve_builtin(name) {
        Some(t) => t,
        None => {
            tracing::warn!("thème « {name} » inconnu, « {} » appliqué", NAMES[0]);
            resolve_builtin(NAMES[0]).unwrap()
        }
    }
}

fn resolve_builtin(name: &str) -> Option<Theme> {
    PALETTES.iter().find(|p| p[0] == name).map(|p| Theme {
        name: p[0],
        bg: color(p[1]),
        ink: color(p[2]),
        muted: color(p[3]),
        accent: color(p[4]),
        selected: color(p[5]),
        good: color(p[6]),
        warn: color(p[7]),
        bad: color(p[8]),
    })
}

fn apply(mut t: Theme, name: &str, spec: &ThemeSpec) -> Theme {
    let merge = |slot: &mut Color, hex: &Option<String>| {
        if let Some(hex) = hex {
            *slot = color(hex);
        }
    };
    merge(&mut t.bg, &spec.bg);
    merge(&mut t.ink, &spec.ink);
    merge(&mut t.muted, &spec.muted);
    merge(&mut t.accent, &spec.accent);
    merge(&mut t.selected, &spec.selected);
    merge(&mut t.good, &spec.good);
    merge(&mut t.warn, &spec.warn);
    merge(&mut t.bad, &spec.bad);
    // Le nom affiché au sélecteur `t` reste celui de la config, pas celui de la palette de départ.
    Theme {
        name: Box::leak(name.to_string().into_boxed_str()),
        ..t
    }
}

/// Hex `RRGGBB` ou `#RRGGBB` (Stylix rend les deux selon l'attribut utilisé), `#cc` à deux
/// chiffres comme dans les fichiers de thème de bashtop. Chaîne vide = fond du terminal.
fn color(hex: &str) -> Color {
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.is_empty() {
        return Color::Reset;
    }
    let Ok(n) = u32::from_str_radix(hex, 16) else {
        tracing::warn!("couleur « {hex} » illisible, couleur du terminal gardée");
        return Color::Reset;
    };
    match hex.len() {
        2 => {
            let v = n as u8;
            Color::Rgb(v, v, v)
        }
        6 => Color::Rgb(
            ((n >> 16) & 0xff) as u8,
            ((n >> 8) & 0xff) as u8,
            (n & 0xff) as u8,
        ),
        _ => {
            tracing::warn!("couleur « {hex} » : 6 chiffres attendus, couleur du terminal gardée");
            Color::Reset
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        resolve(NAMES[0], &Themes::new())
    }
}

/// Le cycle `t` ne traverse que les palettes livrées : un thème de la config se choisit par son
/// nom, pas en tournant.
pub fn cycle(name: &str) -> Theme {
    let i = NAMES.iter().position(|n| *n == name).unwrap_or(0);
    resolve(NAMES[(i + 1) % NAMES.len()], &Themes::new())
}

/// Dégradé bonne -> mauvaise pour les graphes : RGB vrai, ou 3 paliers ANSI sur un terminal sans
/// truecolor (`ratatui` ne convertit pas les couleurs vraies).
pub fn ramp(theme: &Theme, t: f64) -> Color {
    Ramp::new(theme).color(t)
}

/// Les deux extrémités du dégradé, calculées une fois : `ramp` refait RGB→HSV à chaque appel,
/// or les graphes l'appellent par cellule (largeur × rangées × cartes, à chaque redraw).
/// Le dégradé passe par la **teinte**, sur le chemin court du cercle chromatique (vert -> jaune
/// -> orange -> rouge) : les palettes sont des pastels, le milieu en RGB donne un beige lisible.
pub struct Ramp {
    h1: f64,
    s1: f64,
    v1: f64,
    h2: f64,
    s2: f64,
    v2: f64,
    truecolor: bool,
}

impl Ramp {
    pub fn new(theme: &Theme) -> Self {
        let (h1, s1, v1) = rgb_to_hsv(theme.good);
        let (h2, s2, v2) = rgb_to_hsv(theme.bad);
        Self {
            h1,
            s1,
            v1,
            h2,
            s2,
            v2,
            truecolor: supports_truecolor(),
        }
    }

    /// La couleur de `t` dans 0..1, hors bornes comprises. Identique bit à bit à `ramp`.
    pub fn color(&self, t: f64) -> Color {
        if self.truecolor {
            let t = t.clamp(0.0, 1.0);
            hsv_to_rgb(
                hue_arc(self.h1, self.h2, t),
                self.s1 + (self.s2 - self.s1) * t,
                self.v1 + (self.v2 - self.v1) * t,
            )
        } else {
            ansi_ramp(t)
        }
    }
}

/// Dégradé en 3 paliers, pour les terminaux 8 couleurs.
fn ansi_ramp(t: f64) -> Color {
    let t = t.clamp(0.0, 1.0);
    if t < 1.0 / 3.0 {
        Color::Green
    } else if t < 2.0 / 3.0 {
        Color::Yellow
    } else {
        Color::Red
    }
}

/// Chemin court du cercle chromatique entre deux teintes, non replié sur 0..360 : la pente est
/// monotone quand on avance dans le dégradé.
fn hue_arc(h1: f64, h2: f64, t: f64) -> f64 {
    h1 + (((h2 - h1 + 540.0) % 360.0) - 180.0) * t
}

/// Le terminal accepte-t-il les couleurs vraies ? `COLORTERM` est la convention ; sans lui,
/// `TERM=dumb` et l'absence de `TERM` sont tenus pour 8 couleurs.
fn supports_truecolor() -> bool {
    static TRUECOLOR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TRUECOLOR.get_or_init(|| match std::env::var("COLORTERM").as_deref() {
        Ok("truecolor" | "24bit") => true,
        Ok(_) => false,
        Err(_) => std::env::var("TERM").is_ok_and(|term| term != "dumb"),
    })
}

/// RGB -> teinte (0..360), saturation (0..1), valeur (0..1).
fn rgb_to_hsv(c: Color) -> (f64, f64, f64) {
    let (r, g, b) = rgb(c);
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let min = r.min(g).min(b);
    let max = r.max(g).max(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d % 6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (
        (h + 360.0) % 360.0,
        if max == 0.0 { 0.0 } else { d / max },
        max,
    )
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> Color {
    let h = (h % 360.0 + 360.0) % 360.0;
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (h / 60.0 % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color::Rgb(
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    )
}

/// Approximation des couleurs ANSI en RGB : le dégradé reste possible sur un thème de base.
fn rgb(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Black => (0, 0, 0),
        Color::Red => (205, 0, 0),
        Color::Green => (0, 205, 0),
        Color::Yellow => (205, 205, 0),
        Color::Blue => (0, 0, 238),
        Color::Magenta => (205, 0, 205),
        Color::Cyan => (0, 205, 205),
        Color::White => (229, 229, 229),
        _ => (128, 128, 128),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_of(c: Color) -> String {
        let (r, g, b) = rgb(c);
        format!("{r:02x}{g:02x}{b:02x}")
    }

    fn empty() -> Themes {
        Themes::new()
    }

    #[test]
    fn les_neuf_themes_de_bashtop_sont_la() {
        for name in [
            "default_black",
            "flat-remix",
            "flat-remix-light",
            "greyscale",
            "gruvbox_dark",
            "monokai",
            "nord",
            "solarized_dark",
            "whiteout",
        ] {
            assert!(NAMES.contains(&name), "{name} manque");
            let t = resolve(name, &empty());
            assert_eq!(t.name, name, "{name} doit garder son nom");
            assert_ne!(t.ink, t.muted, "{name} : texte et texte discret distincts");
            assert_ne!(t.good, t.bad, "{name} : bon et mauvais distincts");
            assert_ne!(t.ink, t.bad, "{name} : texte et alerte distincts");
        }
    }

    #[test]
    fn theme_inconnu_retombe_sur_le_defaut() {
        assert_eq!(resolve("inexistant", &empty()), Theme::default());
        assert_eq!(Theme::default().name, NAMES[0]);
    }

    #[test]
    fn cycle_parcourt_tous_les_themes() {
        let mut name = NAMES[0];
        for _ in 0..NAMES.len() {
            let next = cycle(name);
            assert_ne!(next.name, name, "{name} doit avancer");
            name = next.name;
        }
        assert_eq!(name, NAMES[0], "le cycle revient à son point de départ");
    }

    #[test]
    fn theme_inconnu_cycle_sur_le_deuxieme() {
        assert_eq!(cycle("inexistant").name, NAMES[1]);
    }

    #[test]
    fn chaque_theme_a_son_fond() {
        let fonds: Vec<String> = NAMES
            .iter()
            .map(|n| hex_of(resolve(n, &empty()).bg))
            .collect();
        let mut dups = fonds.clone();
        dups.sort();
        dups.dedup();
        // default_black et greyscale partagent le fond noir de bashtop, flat-remix et monokai le
        // fond du terminal : deux paires de doublons sont normales.
        assert!(
            dups.len() >= NAMES.len() - 2,
            "fonds distincts, vides compris : {fonds:?}"
        );
        // Les deux thèmes clairs doivent rester lisibles : encre foncée sur fond clair.
        for name in ["flat-remix-light", "whiteout"] {
            let t = resolve(name, &empty());
            let (r, g, b) = rgb(t.bg);
            let (ri, gi, bi) = rgb(t.ink);
            let clair = u32::from(r) + u32::from(g) + u32::from(b);
            let fonce = u32::from(ri) + u32::from(gi) + u32::from(bi);
            assert!(
                clair > fonce + 120,
                "{name} : fond {r:02x}{g:02x}{b:02x} encre {ri:02x}{gi:02x}{bi:02x}"
            );
        }
    }

    #[test]
    fn fond_vide_laisse_la_couleur_du_terminal() {
        // `main_bg` vide chez bashtop = transparence.
        assert_eq!(color(""), Color::Reset);
        assert_eq!(color("#"), Color::Reset);
        assert_eq!(
            color("1e1e2e"),
            color("#1E1E2E"),
            "# accepté, majuscules acceptées"
        );
        assert_eq!(
            color("cc"),
            Color::Rgb(204, 204, 204),
            "#cc de bashtop = gris 204"
        );
        assert_eq!(
            color("pas_hex"),
            Color::Reset,
            "valeur de travers, jamais de panique"
        );
    }

    #[test]
    fn theme_de_la_config_par_dessus_les_palettes() {
        let mut custom = empty();
        custom.insert(
            "mon-bleu".into(),
            ThemeSpec {
                ink: Some("ff0000".into()),
                base: "nord".into(),
                ..Default::default()
            },
        );
        let t = resolve("mon-bleu", &custom);
        assert_eq!(
            t.name, "mon-bleu",
            "le nom de la config s'affiche au sélecteur"
        );
        assert_eq!(hex_of(t.ink), "ff0000", "la couleur de la config gagne");
        assert_eq!(
            hex_of(t.bg),
            hex_of(resolve("nord", &empty()).bg),
            "le reste vient du thème de départ"
        );
        // Un nom de base inconnu : la palette par défaut sert de départ.
        custom.insert(
            "brousaille".into(),
            ThemeSpec {
                base: "inexistant".into(),
                bad: Some("00ff00".into()),
                ..Default::default()
            },
        );
        let t = resolve("brousaille", &custom);
        assert_eq!(
            hex_of(t.bg),
            hex_of(Theme::default().bg),
            "base inconnue : palette par défaut"
        );
        assert_eq!(hex_of(t.bad), "00ff00");
    }

    #[test]
    fn theme_de_la_config_sans_base_part_du_defaut() {
        let mut custom = empty();
        custom.insert(
            "stylix".into(),
            ThemeSpec {
                good: Some("b8bb26".into()),
                ..Default::default()
            },
        );
        let t = resolve("stylix", &custom);
        assert_eq!(t.name, "stylix");
        assert_eq!(hex_of(t.ink), hex_of(Theme::default().ink));
        assert_eq!(hex_of(t.good), "b8bb26");
    }

    #[test]
    fn rampe_hsv_aux_bouts_et_en_teinte() {
        for name in NAMES {
            let theme = resolve(name, &empty());
            // Le HSV est testé indépendamment du terminal : `Ramp` suit `COLORTERM`, ici on force
            // le chemin vrai (les modules enfants lisent les champs privés).
            let mut ramp = Ramp::new(&theme);
            ramp.truecolor = true;
            // Bouts du dégradé : les couleurs de statut, à l'arrondi près.
            for (label, got, want) in [
                (name, ramp.color(0.0), theme.good),
                (name, ramp.color(1.0), theme.bad),
            ] {
                let (a, b) = (rgb(got), rgb(want));
                assert!(
                    a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1 && a.2.abs_diff(b.2) <= 1,
                    "{label} : {got:?} attendu {want:?}"
                );
            }
            // Milieu : une couleur dense et saturée, pas le beige que donne l'interpolation RGB.
            // greyscale est volontairement sans teinte : ses dégradés restent gris.
            let (r, g, b) = rgb(ramp.color(0.5));
            let spread = r.max(g).max(b) - r.min(g).min(b);
            if name == "greyscale" {
                assert!(spread < 30, "{name} : dégradé gris : {r},{g},{b}");
            } else {
                assert!(spread > 40, "{name} : milieu désaturé {r},{g},{b}");
            }
            // Le dégradé suit le cercle chromatique : la teinte descend du vert vers le rouge.
            let (h1, _, _) = rgb_to_hsv(theme.good);
            let (h2, _, _) = rgb_to_hsv(theme.bad);
            let (a, b, c) = (
                hue_arc(h1, h2, 0.0),
                hue_arc(h1, h2, 0.5),
                hue_arc(h1, h2, 1.0),
            );
            if name == "greyscale" {
                assert_eq!((a, b, c), (0.0, 0.0, 0.0), "aucune teinte à parcourir");
            } else {
                assert!(a > b && b > c, "{name} : teintes {a} {b} {c}");
            }
        }
    }

    #[test]
    fn rampe_sortie_bornee() {
        let t = Theme::default();
        let mut ramp = Ramp::new(&t);
        ramp.truecolor = true;
        for v in [-2.0, -0.5, 0.0, 0.25, 0.5, 0.75, 1.0, 1.5, 9.0] {
            let c = ramp.color(v);
            let (r, g, b) = rgb(c);
            assert!(matches!(c, Color::Rgb(..)), "{v} : {c:?}");
            assert_ne!((r, g, b), (0, 0, 0), "{v} rend une couleur lisible");
        }
        assert_eq!(ansi_ramp(0.0), Color::Green);
        assert_eq!(ansi_ramp(0.5), Color::Yellow);
        assert_eq!(ansi_ramp(1.0), Color::Red);
        assert_eq!(ansi_ramp(-9.0), Color::Green, "t hors bornes");
        assert_eq!(ansi_ramp(9.0), Color::Red);
    }

    #[test]
    fn hsv_andide_le_rond() {
        // Allers-retours sur les 8 couleurs ANSI et des couleurs de thème.
        for c in [
            Color::Red,
            Color::Green,
            Color::Yellow,
            Color::Blue,
            Color::Magenta,
            Color::Cyan,
            Color::White,
            Color::Black,
            color("a6e3a1"),
            color("7f1d1d"),
            color("03521d"),
        ] {
            let (h, s, v) = rgb_to_hsv(c);
            let back = hsv_to_rgb(h, s, v);
            let (a, b) = (rgb(back), rgb(c));
            assert!(
                a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1 && a.2.abs_diff(b.2) <= 1,
                "{c:?} -> {back:?}"
            );
        }
        // Neutre : pas de teinte définie, valeur conservée.
        let (h, s, v) = rgb_to_hsv(Color::Rgb(255, 255, 255));
        assert_eq!((h, s), (0.0, 0.0));
        assert!((v - 1.0).abs() < 1e-6);
    }
}
