//! Rendu pur : `render` ne touche jamais l'I/O, ne connaît que `&App` (Architecture.md).
//!
//! Les couleurs viennent du thème (`theme.rs`), jamais d'une constante locale.

pub mod badge;
pub mod graph;
pub mod theme;

use std::borrow::Cow;
use std::time::Duration;

use ratatui::{
    layout::{Alignment, Constraint, Layout, Position, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span, Text},
    widgets::{Block, BorderType, Borders, Clear, Paragraph, Widget, Wrap},
    Frame,
};

use crate::app::App;
use crate::host::Host;
use crate::source::{Entity, Kind, SourceStatus, Status};
use crate::ui::theme::Theme;

pub fn render(frame: &mut Frame, app: &App) {
    let area = frame.area();
    // Le fond des thèmes clairs (whiteout, flat-remix-light) doit couvrir tout l'écran.
    Block::new()
        .bg(app.theme.bg)
        .render(area, frame.buffer_mut());
    let degrades = degradations(app);
    // Le header tient sur 6 lignes (titre, système, processus, sources + bordures).
    let header = if area.height >= 10 { 6 } else { 4 };
    // La matrice est bornée : la liste des entités garde la place, le texte de la matrice se coupe.
    let matrix = if degrades.is_empty() {
        Constraint::Length(0)
    } else {
        Constraint::Length((1 + degrades.len() as u16 + 2).min(9))
    };
    let [header, matrix, body, footer] = Layout::vertical([
        Constraint::Length(header),
        matrix,
        Constraint::Min(3),
        // Les 10 noms de thème tiennent sur deux lignes : le sélecteur prend la place le temps
        // d'un `t` pressé, la liste des entités se réduit d'autant.
        Constraint::Length(if app.theme_notice { 3 } else { 1 }),
    ])
    .areas(area);

    render_header(frame, header, app);
    if !degrades.is_empty() {
        render_matrix(frame, matrix, &degrades, &app.theme);
    }
    render_body(frame, body, app);
    render_footer(frame, footer, app);
    if app.picker {
        render_picker(frame, area, app);
    }
    if app.help {
        render_help(frame, area, app);
    }
}

/// Cadre arrondi, comme bashtop : le style (titre, bordure) se pose dessus ensuite.
fn panel() -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
}

/// Les 6 lignes du haut : nom de l'hôte, système, processus, état des sources.
fn render_header(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let host = &app.host;
    let name = if host.name.is_empty() {
        "hôte inconnu"
    } else {
        &host.name
    };

    let title = Line::from(vec![
        Span::styled(
            "dashtop",
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("{} cartes", app.rows().len()),
            Style::default().fg(t.ink),
        ),
        Span::raw("  "),
        Span::styled(
            format!("entités {}", app.entities.len()),
            Style::default().fg(t.muted),
        ),
    ]);

    let stats = Line::from(vec![
        Span::styled(
            icon(app.icons, "\u{f0e4}", "load"),
            Style::default().fg(t.muted),
        ),
        Span::styled(
            format!(
                "{:.2} {:.2} {:.2}",
                host.load[0], host.load[1], host.load[2]
            ),
            Style::default().fg(t.ink),
        ),
        Span::raw("  "),
        Span::styled(
            icon(app.icons, "\u{f017}", "up"),
            Style::default().fg(t.muted),
        ),
        Span::styled(
            fmt_uptime_secs(host.uptime_secs),
            Style::default().fg(t.ink),
        ),
        Span::raw("  "),
        Span::styled(
            icon(app.icons, "\u{f2db}", "cpu"),
            Style::default().fg(t.muted),
        ),
        Span::styled(
            format!("{:.1}%", host.cpu_total),
            Style::default().fg(gauge(t, host.cpu_total as f64)),
        ),
        Span::styled(
            format!(" /{} coeurs", host.cores.len()),
            Style::default().fg(t.muted),
        ),
        Span::raw("  "),
        Span::styled(
            icon(app.icons, "\u{f1c0}", "ram"),
            Style::default().fg(t.muted),
        ),
        Span::styled(
            fmt_pair(host.mem),
            Style::default().fg(gauge(t, ratio(host.mem))),
        ),
        Span::raw("  "),
        Span::styled(
            gauge_bar(ratio(host.mem) * 100.0, 10),
            Style::default().fg(gauge(t, ratio(host.mem))),
        ),
    ]);

    // Le processus dashtop : ce que le CPU et la Ram de la ligne du dessus lui coûtent.
    let proc = Line::from(vec![
        Span::styled(
            icon(app.icons, "\u{f0a0}", "proc"),
            Style::default().fg(t.muted),
        ),
        Span::styled(
            format!(
                "dashtop {:.1}% CPU · {} Ram · {} threads",
                host.proc_cpu_pct,
                fmt_bytes(host.proc_mem_bytes),
                host.proc_threads,
            ),
            Style::default().fg(t.ink),
        ),
        Span::raw("  "),
        Span::styled(
            icon(app.icons, "\u{f0ec}", "swap"),
            Style::default().fg(t.muted),
        ),
        Span::styled(fmt_pair(host.swap), Style::default().fg(t.ink)),
        Span::raw("  "),
        Span::styled(
            icon(app.icons, "\u{f0a0}", "disque"),
            Style::default().fg(t.muted),
        ),
        Span::styled(fmt_disk(host), Style::default().fg(t.ink)),
    ]);

    frame.render_widget(
        Paragraph::new(vec![title, stats, proc, sources_line(app, t)])
            .block(panel().title(format!(" {name} "))),
        area,
    );
}

fn sources_line(app: &App, t: &Theme) -> Line<'static> {
    let mut spans = vec![Span::styled("sources ", Style::default().fg(t.muted))];
    for (i, (name, status)) in app.sources.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        let (glyph, color) = match status {
            SourceStatus::Ready => ("✓", t.good),
            SourceStatus::Degraded(_) => ("!", t.warn),
            SourceStatus::Unavailable(_) => ("x", t.bad),
        };
        spans.push(Span::styled(
            format!("{name} {glyph} {}", cap(status.message())),
            Style::default().fg(color),
        ));
    }
    Line::from(spans)
}

/// Les 6 lignes de la matrice de dégradation, dans l'ordre du tableau d'Architecture.md.
/// Une ligne n'est affichée que si la situation existe : la liste reste lisible.
fn degradations(app: &App) -> Vec<(Color, String)> {
    let mut out = Vec::new();
    for (name, status) in &app.sources {
        let name: &'static str = name;
        match status {
            SourceStatus::Ready => {}
            SourceStatus::Degraded(r) => out.push((app.theme.warn, r.clone())),
            SourceStatus::Unavailable(r) if name == "systemd" => out.push((
                app.theme.bad,
                format!("pas de D-Bus/systemd : {r} — la liste des containers suffit"),
            )),
            SourceStatus::Unavailable(r) if name == "process" => out.push((
                app.theme.bad,
                format!("processus /proc illisible : {r}"),
            )),
            SourceStatus::Unavailable(r) if permission(r) => out.push((
                app.theme.bad,
                format!("{name}.sock non lisible : permission denied — groupe {name}"),
            )),
            SourceStatus::Unavailable(r) => {
                out.push((app.theme.bad, format!("{name}.sock absent : {r}")))
            }
        }
    }
    match &app.logs {
        SourceStatus::Unavailable(r) if r.contains("absent") => out.push((
            app.theme.bad,
            "journalctl absent : logs indisponibles sur cet hôte".into(),
        )),
        SourceStatus::Unavailable(r) => out.push((
            app.theme.bad,
            format!("journal système illisible : {r} — panneau de logs vide"),
        )),
        SourceStatus::Degraded(r) => out.push((app.theme.warn, r.clone())),
        SourceStatus::Ready => {}
    }
    out
}

fn render_matrix(frame: &mut Frame, area: Rect, rows: &[(Color, String)], t: &Theme) {
    let lines: Vec<Line> = rows
        .iter()
        .map(|(c, r)| Line::from(Span::styled(r.clone(), Style::default().fg(*c))))
        .collect();
    frame.render_widget(
        Paragraph::new(lines).block(
            panel()
                .title(" dégradation ")
                .title_style(Style::default().fg(t.warn)),
        ),
        area,
    );
}

/// La vue unique : les cartes épinglées. `Entrée` ouvre la carte sélectionnée en grand.
fn render_body(frame: &mut Frame, area: Rect, app: &App) {
    if app.detail {
        render_detail(frame, area, app);
    } else {
        render_home(frame, area, app);
    }
}

/// Taille minimale d'une carte : 40 colonnes (l'art du nom et les compteurs cpu/ram/up), 10 lignes
/// (tête de trois rangées, trois graphes d'une rangée, règle, une ligne de log, les deux bordures).
/// En dessous, `render_card` ne peint que le cadre.
const CARD_MIN_W: u16 = 40;
const CARD_MIN_H: u16 = 10;

/// La page de la grille : les **rangées d'abord** — la hauteur divisée par la taille minimale, bornée
/// au nombre de cartes — puis les colonnes qu'il faut pour loger le reste, bornées à la largeur.
/// Deux cartes se posent donc l'une sur l'autre à toute la largeur, pas côte à côte à la moitié.
fn grid(area: Rect, cards: usize) -> (usize, usize) {
    let rows = (area.height / CARD_MIN_H).max(1).min(cards.max(1) as u16) as usize;
    let cols = (area.width / CARD_MIN_W)
        .max(1)
        .min(cards.div_ceil(rows).max(1) as u16) as usize;
    (cols, rows)
}

/// Les cartes épinglées, en grille et par pages : la page suit la carte sélectionnée, les flèches
/// amènent la suivante. La dernière ligne le dit quand il y a plus d'une page.
fn render_home(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let ranks = app.rows();
    if ranks.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    "aucune carte épinglée",
                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(
                    "/  rechercher puis Entrée : épingle le service, le container ou le processus",
                    Style::default().fg(t.ink),
                )),
                Line::from(Span::styled(
                    "d  vider l'écran · ? aide",
                    Style::default().fg(t.muted),
                )),
            ])
            .block(panel().title(" cartes ")),
            area,
        );
        return;
    }

    let (mut cols, mut rows) = grid(area, ranks.len());
    // Plus d'une page : la ligne qui le dit coûte une rangée de cartes.
    let area = if ranks.len() > cols * rows {
        let shrunk = Rect {
            height: area.height.saturating_sub(1),
            ..area
        };
        (cols, rows) = grid(shrunk, ranks.len());
        shrunk
    } else {
        area
    };
    let per_page = cols * rows;
    let pages = ranks.len().div_ceil(per_page);
    let page = (app.selected / per_page).min(pages - 1);
    let visible = &ranks[page * per_page..(page * per_page + per_page).min(ranks.len())];
    app.card_grid.set((cols, rows));

    let lanes = Layout::vertical(vec![Constraint::Min(CARD_MIN_H); rows]).split(area);
    let columns = Layout::horizontal(vec![Constraint::Min(CARD_MIN_W); cols]).split(area);
    let sel = ranks.get(app.selected).copied();
    // Les cartes se posent en colonne : la carte suivante est en dessous de la précédente, la colonne
    // d'après vient quand les rangées sont pleines.
    for (i, &idx) in visible.iter().enumerate() {
        let (col, lane) = (i / rows, i % rows);
        render_card(
            frame,
            Rect {
                height: lanes[lane].height,
                y: lanes[lane].y,
                ..columns[col]
            },
            app,
            idx,
            sel == Some(idx),
            false,
        );
    }

    if pages > 1 {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!(
                    "page {}/{} · {} cartes sur {} · ↑↓ défile, g et G première et dernière",
                    page + 1,
                    pages,
                    visible.len(),
                    ranks.len()
                ),
                Style::default().fg(t.muted),
            ))),
            Rect {
                // `Rect::bottom()` est exclusif : la ligne réservée sous les cartes.
                y: area.bottom(),
                height: 1,
                ..area
            },
        );
    }
}

/// Les échantillons d'une série de la carte (`cpu`, `net`, `io`), dans l'ordre du temps.
fn points(app: &App, e: &Entity, slot: usize) -> Vec<f64> {
    app.series
        .get(&e.unit)
        .map(|r| r.iter().map(|p| p[slot]).collect())
        .unwrap_or_default()
}

/// Les compteurs de la carte (« cpu 12.5%  ram 35.0Mi  up 2h00 ») : ce qui reste au nom en art.
const STATS_W: usize = 31;

/// Cadre de la carte : bordure et titre à la couleur de l'état (vert en service, jaune en
/// démarrage, rouge arrêté/sorti/échoué). La sélection ne se lit pas à la couleur : la carte
/// sélectionnée prend une bordure DOUBLE pleine, les autres restent arrondies et estompées.
fn card_block(e: &Entity, t: &Theme, selected: bool) -> Block<'static> {
    let state = status_color(t, e.status);
    Block::default()
        .borders(Borders::ALL)
        .border_type(if selected {
            BorderType::Double
        } else {
            BorderType::Rounded
        })
        .title(format!(" {} · {} · {} ", e.name, e.source, status_cell(e)))
        .title_style(Style::default().fg(state).add_modifier(Modifier::BOLD))
        .border_style(Style::default().fg(state).add_modifier(if selected {
            Modifier::BOLD
        } else {
            Modifier::DIM
        }))
}

/// Carte épinglée : compteurs, trois graphes (CPU, réseau, écriture disque), règle, logs.
/// `selected` = bordure double ; `detail` = carte en grand (`Entrée`), graphes et logs prennent
/// toute la hauteur et les logs se parcourent.
fn render_card(frame: &mut Frame, area: Rect, app: &App, idx: usize, selected: bool, detail: bool) {
    let t = &app.theme;
    let Some(e) = app.entities.get(idx) else {
        return;
    };
    let card = card_block(e, t, selected);
    let inner = card.inner(area);
    frame.render_widget(card, area);
    let min_height = if detail { 10 } else { 6 };
    if inner.height < min_height || inner.width < 14 {
        return;
    }
    let [head, graphs, rule, logs] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(if detail { 6 } else { 3 }),
        Constraint::Length(1),
        Constraint::Min(if detail { 3 } else { 1 }),
    ])
    .areas(inner);

    render_card_head(frame, head, app, e);
    render_card_graphs(frame, inset_x(graphs), app, e, if detail { 2 } else { 1 });
    render_rule(frame, rule, t);
    if detail {
        render_logs(frame, inset_x(logs), app);
    } else {
        render_card_logs(frame, logs, app, e);
    }
}

/// Carte sélectionnée en grand : la carte seule sur tout le corps ; sans sélection, l'accueil.
fn render_detail(frame: &mut Frame, area: Rect, app: &App) {
    match app.rows().into_iter().nth(app.selected) {
        Some(idx) => render_card(frame, area, app, idx, true, true),
        None => render_home(frame, area, app),
    }
}

/// Le haut de la carte : la première lettre du nom en demi-blocs, et les compteurs
/// cpu/ram/net/io, pids, restarts.
fn render_card_head(frame: &mut Frame, head: Rect, app: &App, e: &Entity) {
    let t = &app.theme;
    // L'art en demi-blocs ne joue que si la carte est assez large : sinon les compteurs prennent
    // tout. Le nom garde une case de marge à sa gauche, et s'arrête à la dernière signe complète.
    let badge_w = if head.width >= 24 {
        head.width.saturating_sub(STATS_W as u16)
    } else {
        0
    };
    let art = badge::badge(&e.name, badge_w as usize);
    // Les compteurs collent à l'art : la largeur demandée au badge est un plafond de signes, pas la
    // largeur de l'art (une carte de 200 colonnes n'envoie pas « cpu 12,5 % » au bord droit).
    // L'art garde sa case de marge, plus deux cases avant les compteurs.
    let art_w = if badge_w == 0 {
        0
    } else {
        (3 + art
            .iter()
            .map(|l| l.trim_end().chars().count())
            .max()
            .unwrap_or(0) as u16)
            // Jamais au prix des compteurs : il reste toujours `STATS_W` colonnes pour eux.
            .min(badge_w)
    };
    // Le dernier échantillon suffit aux compteurs : ils affichent le débit courant, pas la série.
    let rate = |slot: usize| {
        fmt_bytes(
            app.series
                .get(&e.unit)
                .and_then(|r| r.back())
                .map(|p| p[slot] as u64)
                .unwrap_or(0),
        )
    };
    let [art_area, stats_area] =
        Layout::horizontal([Constraint::Length(art_w), Constraint::Min(1)]).areas(head);
    let art_lines: Vec<Line> = art
        .iter()
        .map(|l| {
            Line::from(Span::styled(
                format!(" {}", l.trim_end()),
                Style::default().fg(art_color(t)),
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(art_lines), art_area);
    let measured = |has: bool, text: String| {
        if has {
            text
        } else {
            "non mesuré".to_string()
        }
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(format!(
                "cpu {:>5.1}%  ram {}  up {}",
                e.cpu_pct,
                fmt_bytes(e.mem_bytes),
                fmt_uptime(e.uptime)
            )),
            Line::from(format!(
                "net {}  pids {}",
                measured(e.net_bytes.is_some(), format!("{}/s", rate(2))),
                e.pids
            )),
            Line::from(format!(
                "io  {}{}",
                measured(e.write_bytes.is_some(), format!("{}/s", rate(3))),
                if e.restarts > 0 {
                    format!("  rst {}", e.restarts)
                } else {
                    String::new()
                }
            )),
        ])
        .style(Style::default().fg(t.ink)),
        stats_area,
    );
}

/// Les graphes de la carte : `rows` rangées de points braille par série (CPU, réseau, écriture).
fn render_card_graphs(frame: &mut Frame, graphs: Rect, app: &App, e: &Entity, rows: usize) {
    let t = &app.theme;
    let width = (graphs.width as usize).saturating_sub(5);
    // Un compteur que la source ne mesure pas (réseau par service, io de Podman) : la rangée garde sa
    // place, grise et sans points. Jamais une carte qui change de hauteur selon l'entité.
    let measured = |slot: usize| match slot {
        2 => e.net_bytes.is_some(),
        3 => e.write_bytes.is_some(),
        _ => true,
    };
    let lines: Vec<Line> = [("cpu", 0), ("net", 2), ("io", 3)]
        .iter()
        .flat_map(|(label, slot)| {
            bar_block(
                label,
                &points(app, e, *slot),
                width,
                rows,
                t,
                measured(*slot),
            )
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), graphs);
}

/// La règle qui sépare les graphes des logs, dans la carte comme dans la carte agrandie.
fn render_rule(frame: &mut Frame, area: Rect, t: &Theme) {
    if area.width == 0 {
        return;
    }
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "─".repeat(area.width as usize),
            Style::default().fg(t.muted),
        ))),
        area,
    );
}

/// Logs de la carte, en petit : la sélection lit, les autres gardent les dernières lignes lues.
fn render_card_logs(frame: &mut Frame, logs: Rect, app: &App, e: &Entity) {
    let t = &app.theme;
    let logs = inset_x(logs);
    if e.kind == Kind::Process {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "logs des processus désactivés",
                Style::default().fg(t.muted),
            ))),
            logs,
        );
        return;
    }
    let unit = e.unit.as_str();
    let shown: Vec<Line> = match app.card_logs.get(unit) {
        Some(lines) if !lines.is_empty() => lines
            .iter()
            .rev()
            .take(logs.height as usize)
            .rev()
            .map(|l| log_line(l, logs.width, Style::default().fg(t.ink)))
            .collect(),
        _ if app.card_log_errors.contains_key(unit) || app.logs_open.as_deref() == Some(unit) => {
            vec![Line::from(Span::styled(
                app.card_log_errors
                    .get(unit)
                    .cloned()
                    .or_else(|| app.log_error.clone())
                    .unwrap_or_else(|| format!("chargement des logs de {} …", e.name)),
                Style::default().fg(t.bad),
            ))]
        }
        _ => vec![Line::from(Span::styled(
            format!("chargement des logs de {} …", e.name),
            Style::default().fg(t.muted),
        ))],
    };
    frame.render_widget(Paragraph::new(shown), logs);
}

/// Marge d'une case de chaque côté : les lignes de log ne touchent pas la bordure de la carte.
fn inset_x(area: Rect) -> Rect {
    Rect {
        x: area.x + 1,
        width: area.width.saturating_sub(2),
        ..area
    }
}

/// Ligne de journal coupée à la largeur du panneau, sans empiéter sur la cellule suivante.
/// La ligne entière ne se copie que quand elle déborde.
fn trim_line(line: &str, width: u16) -> Cow<'_, str> {
    let limit = width as usize;
    // Le compte d'octets est ≥ au compte de caractères : une ligne qui tient en octets tient en
    // caractères, sans scanner. Le scan complet ne reste que pour les lignes réellement longues.
    if line.len() <= limit {
        return Cow::Borrowed(line);
    }
    if line.chars().count() <= limit {
        return Cow::Borrowed(line);
    }
    let mut cut: String = line.chars().take(limit.saturating_sub(1)).collect();
    cut.push('…');
    Cow::Owned(cut)
}

/// Ligne de journal dans le style du thème, coupée à la largeur du panneau.
fn log_line(line: &str, width: u16, style: Style) -> Line<'_> {
    Line::from(Span::styled(trim_line(line, width), style))
}

/// Graphe en aire braille avec son étiquette : `height` rangées de points pour la série.
fn bar_block(
    label: &str,
    points: &[f64],
    width: usize,
    height: usize,
    t: &Theme,
    measured: bool,
) -> Vec<Line<'static>> {
    // Label de la rangée : 5 colonnes, posées une seule fois (le haut de la rangée).
    let label_span = |row: usize| {
        Span::styled(
            if row == 0 {
                format!("{label:5}")
            } else {
                " ".repeat(5)
            },
            Style::default().fg(t.muted),
        )
    };
    if !measured {
        return (0..height.max(1))
            .map(|row| {
                Line::from(vec![
                    label_span(row),
                    Span::styled(
                        if row == 0 { "non mesuré" } else { "" },
                        Style::default().fg(t.muted),
                    ),
                ])
            })
            .collect();
    }
    let rows = graph::bars(points, width, height, t);
    if rows.is_empty() {
        return vec![Line::from(vec![
            label_span(0),
            Span::styled("série en cours …", Style::default().fg(t.muted)),
        ])];
    }
    rows.into_iter()
        .enumerate()
        .map(|(row, (text, colors))| {
            Line::from(
                std::iter::once(label_span(row))
                    // Les cellules sont déjà des `&'static str` (table de btop) : aucun Span ne
                    // reproduce un String par cellule à chaque redraw.
                    .chain(
                        text.into_iter()
                            .zip(colors)
                            .map(|(c, col)| Span::styled(c, Style::default().fg(col))),
                    )
                    .collect::<Vec<Span>>(),
            )
        })
        .collect()
}

/// Zone centrée d'une popup : son rectangle, vidé avant d'y peindre un cadre.
fn popup(frame: &mut Frame, area: Rect, width: u16, height: u16) -> Rect {
    let inner = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    };
    Clear.render(inner, frame.buffer_mut());
    inner
}

/// Zone de recherche-épinglage (`/`) : tous les services, containers et processus de la machine,
/// dans l'ordre gelé à l'ouverture, filtre tapé. `Entrée` épingle la ligne courante (`*` = déjà
/// épinglé), `Échap` ferme.
fn render_picker(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let inner = popup(
        frame,
        area,
        64u16.min(area.width.saturating_sub(2)),
        16u16.min(area.height.saturating_sub(2)),
    );

    let rows = app.picker_rows();
    let visible = (inner.height as usize).saturating_sub(3);
    let start = (app.selected + 1).saturating_sub(visible);
    let mut lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
        .map(|(rank, &i)| {
            let e = &app.entities[i];
            let pinned = app.is_pinned(e);
            Line::from(vec![
                Span::styled(
                    if pinned { "* " } else { "  " },
                    Style::default().fg(t.accent),
                ),
                // Le nom des services perd son extension : la source les distingue, « nginx »
                // (systemd) n'est pas « nginx » (docker).
                Span::styled(
                    format!("{:<26}", format!("{}  {}", e.name, e.source)),
                    Style::default().fg(t.ink),
                ),
                Span::styled(
                    format!("{:<9}", format!("{:?}", e.status)),
                    Style::default().fg(status_color(t, e.status)),
                ),
                Span::styled(
                    format!("{:<10}", format!("ram {}", fmt_bytes(e.mem_bytes))),
                    Style::default().fg(t.ink),
                ),
                Span::styled(
                    format!("{:>5.1}% cpu", e.cpu_pct),
                    Style::default().fg(t.ink),
                ),
            ])
            .style(if rank == app.selected {
                Style::default().bg(t.selected)
            } else {
                Style::default()
            })
        })
        .collect();
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            "aucune entité ne correspond au filtre",
            Style::default().fg(t.muted),
        )));
    }
    lines.push(Line::from(vec![
        Span::styled(
            format!(" filtre {}  ", app.filter),
            Style::default().fg(t.accent),
        ),
        Span::styled(
            format!(
                "Entrée = {} · Échap fermer · ordre figé · {} épinglée{}",
                if app
                    .picker_current()
                    .is_some_and(|e| app.is_pinned(e))
                {
                    "désépingle"
                } else {
                    "épingle"
                },
                app.pinned.len(),
                if app.pinned.len() > 1 { "s" } else { "" }
            ),
            Style::default().fg(t.muted),
        ),
    ]));
    frame.render_widget(
        Paragraph::new(lines).block(
            panel()
                .title(" rechercher et épingler ")
                .title_style(Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
        ),
        inner,
    );
    frame.set_cursor_position(Position::new(inner.x + 8, inner.y));
}
/// Statut, avec l'arrêt connu quand il y en a un : `Exited 137 oom` se lit dans le titre de la carte.
fn status_cell(e: &Entity) -> String {
    match &e.exit {
        None => format!("{:?}", e.status),
        Some(x) => {
            let code = x.code.map_or_else(|| "?".into(), |c| c.to_string());
            let oom = if x.oom_killed { " oom" } else { "" };
            format!("{:?} {code}{oom}", e.status)
        }
    }
}

/// Logs de la carte agrandie : fenêtre défilée par `j`/`k` et `g`/`G`, recherche surlignée (`/`,
/// `n`/`N`). Jamais muet : « chargement … » ou la raison de l'échec.
fn render_logs(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    if app.current().is_some_and(|e| e.kind == Kind::Process) {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "logs des processus désactivés",
                Style::default().fg(t.muted),
            ))),
            area,
        );
        return;
    }
    let unit = app.logs_open.as_deref().unwrap_or("");
    let name = app
        .entities
        .iter()
        .find(|e| e.unit == unit)
        .map(|e| e.name.as_str())
        .unwrap_or(unit);
    let needle: Vec<char> = app.log_query.to_lowercase().chars().collect();
    let hit = |l: &str| !needle.is_empty() && crate::app::name_contains(l, &needle);
    let total = app.log_lines.len();
    let height = area.height.saturating_sub(2) as usize;
    let cells: Vec<(Cow<'_, str>, Style)> = match &app.log_error {
        Some(reason) => vec![(Cow::Borrowed(reason), Style::default().fg(t.bad))],
        None if app.log_lines.is_empty() => vec![(
            Cow::Owned(format!("chargement des logs de {name} …")),
            Style::default().fg(t.muted),
        )],
        None => app
            .log_lines
            .iter()
            .skip(app.log_scroll)
            .take(height)
            .map(|l| {
                (
                    Cow::Borrowed(l.as_str()),
                    Style::default()
                        .fg(if hit(l) { t.warn } else { t.ink })
                        .add_modifier(if hit(l) {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                )
            })
            .collect(),
    };
    let title = match (app.log_query.is_empty(), total) {
        (true, 0) => format!(" logs {name} "),
        (true, _) => format!(" logs {name} · ligne {}/{} ", app.log_scroll + 1, total),
        (false, _) => {
            // Le compte des lignes portant la recherche ne se fait que quand elle est tapée.
            let hits = app.log_lines.iter().filter(|l| hit(l)).count();
            format!(
                " logs {name} · {} pour « {} » ",
                if hits == 0 {
                    "aucune ligne".to_string()
                } else {
                    hits.to_string()
                },
                app.log_query.to_lowercase()
            )
        }
    };
    let block = panel().title(title);
    let inner = inset_x(block.inner(area));
    let shown: Vec<Line> = cells
        .iter()
        .map(|(line, style)| log_line(line, inner.width, *style))
        .collect();
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(shown), inner);
}

const KEYS: [&str; 12] = [
    "q quitter",
    "j k ↑↓ : carte en dessous · h l ←→ : colonne",
    "g/G première/dernière carte · au-delà de la page, ↑↓ défile",
    "Entrée carte en grand · Échap la referme",
    "/ rechercher + épingler (Entrée), ordre figé à l'ouverture",
    "d désépingle tout",
    "carte en grand : j/k ligne, g/G haut/bas",
    "carte en grand : / chercher, n/N suit",
    "s tri (ordre du prochain /)",
    "t thème",
    "r rafraîchir",
    "? aide",
];

fn render_help(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let mut lines = vec![Line::from(Span::styled(
        "dashtop — dashboard lecture seule",
        Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
    ))];
    lines.extend(KEYS.map(|k| Line::from(Span::styled(k, Style::default().fg(t.ink)))));
    lines.push(Line::from(Span::styled(
        format!("? aide · thème : {}", app.theme.name),
        Style::default().fg(t.muted),
    )));

    let width = 40u16.min(area.width.saturating_sub(2));
    let height = (lines.len() as u16 + 2).min(area.height.saturating_sub(2));
    let inner = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    };
    Clear.render(inner, frame.buffer_mut());
    frame.render_widget(
        Paragraph::new(lines).alignment(Alignment::Center).block(
            Block::default()
                .borders(Borders::ALL)
                .style(Style::default().bg(t.bg)),
        ),
        inner,
    );
    // Le curseur n'a rien à faire sur une aide.
    frame.set_cursor_position(Position::new(inner.x, inner.y));
}

fn render_footer(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    // Une seule ligne : les touches de la vue, le reste est dans l'aide (`?`).
    let mut lines = vec![if app.detail {
        "Entrée fermer · j/k ligne · g/G haut/bas · / chercher · n/N suit · h/l carte".to_string()
    } else {
        "q quitter · ↑↓ carte · ←→ colonne · Entrée carte · s tri · t thème · ? aide".to_string()
    }];
    // Sélecteur de thème en direct : le nom courant et les autres, tant que `t` est pressé.
    if app.theme_notice {
        let others = theme::NAMES
            .iter()
            .filter(|n| **n != app.theme.name)
            .copied()
            .collect::<Vec<&str>>()
            .join(" · ");
        lines = vec![format!("thème {}  →  suivant", app.theme.name), others];
    }
    if app.filtering || !app.filter.is_empty() {
        lines = vec![format!("/ {}  Entrée épingle · Échap efface", app.filter)];
    }
    if app.log_search {
        lines = vec![format!(
            "/ {}  Entrée cherche · Échap annule",
            app.log_query
        )];
    }
    frame.render_widget(
        Paragraph::new(Text::from(
            lines
                .iter()
                .map(|l| Line::from(l.as_str()))
                .collect::<Vec<Line>>(),
        ))
        .wrap(Wrap { trim: true })
        .style(Style::default().fg(t.muted)),
        area,
    );
}

/// Étiquette de l'en-tête : glyphe Nerd Font si `icons = true`, mot ASCII sinon.
/// `shortcut: codepoints FontAwesome de Nerd Font, non vérifiés sur tous les terminaux ;
/// l'ASCII reste le rendu par défaut et le seul garanti`.
fn icon(icons: bool, nerd: &str, ascii: &str) -> String {
    if icons {
        format!("{nerd} ")
    } else {
        format!("{ascii} ")
    }
}

fn status_color(t: &Theme, status: Status) -> Color {
    match status {
        Status::Running => t.good,
        Status::Starting => t.warn,
        Status::Exited => t.bad,
        Status::Failed => t.bad,
        Status::Unknown => t.ink,
    }
}

/// L'art du nom : un gris neutre, indépendant du statut (lui reste au cadre, au titre et à la
/// colonne d'état). Un quart du chemin de la moyenne du fond vers le blanc : légèrement plus
/// clair que le fond, jamais plus sombre.
fn art_color(t: &Theme) -> Color {
    match t.bg {
        Color::Rgb(r, g, b) => {
            let gray = ((r as u32 + g as u32 + b as u32) / 3 * 3 + 255) / 4;
            Color::Rgb(gray as u8, gray as u8, gray as u8)
        }
        // Fond du terminal (`Reset`), invisible d'ici : repli sur le gris secondaire du thème.
        _ => t.muted,
    }
}

fn ratio(part: crate::host::Mem) -> f64 {
    if part.total == 0 {
        0.0
    } else {
        part.used as f64 / part.total as f64 * 100.0
    }
}

fn gauge(t: &Theme, pct: f64) -> Color {
    if pct < 60.0 {
        t.good
    } else if pct < 85.0 {
        t.warn
    } else {
        t.bad
    }
}

fn permission(msg: &str) -> bool {
    let m = msg.to_lowercase();
    m.contains("permission") || m.contains("denied") || m.contains("accès")
}

fn fmt_pair(part: crate::host::Mem) -> String {
    format!("{}/{}", fmt_bytes(part.used), fmt_bytes(part.total))
}

/// Jauge Ram du header : `width` caractères, pleine à droite.
fn gauge_bar(pct: f64, width: usize) -> String {
    const CHARS: [char; 8] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];
    let filled = (pct / 100.0 * width as f64).clamp(0.0, width as f64);
    let whole = filled as usize;
    let mut s = "█".repeat(whole);
    if filled - whole as f64 > 0.0 {
        s.push(CHARS[((filled - whole as f64) * 8.0) as usize % 8]);
    }
    s.push_str(&" ".repeat(width - s.chars().count()));
    s
}

fn fmt_disk(host: &Host) -> String {
    if host.disk.total == 0 {
        return "-".into();
    }
    format!(
        "{}/{}",
        fmt_bytes(host.disk.used),
        fmt_bytes(host.disk.total)
    )
}

/// Raison d'état coupée pour tenir sur la ligne d'état.
/// `shortcut: coupé à 20 caractères, le journal garde le texte complet ; à remonter si l'état
/// des sources passe sur deux lignes`.
fn cap(msg: String) -> String {
    if msg.chars().count() <= 20 {
        msg
    } else {
        format!("{}…", msg.chars().take(20).collect::<String>())
    }
}

/// 1023 -> "1023B", 36700160 -> "35.0Mi", 3 GiB -> "3.0Gi".
fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [u64; 5] = [1, 1024, 1 << 20, 1 << 30, 1 << 40];
    const NAMES: [&str; 5] = ["B", "Ki", "Mi", "Gi", "Ti"];
    let mut idx = 0;
    while idx + 1 < UNITS.len() && bytes >= UNITS[idx + 1] {
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes}B")
    } else {
        format!("{:.1}{}", bytes as f64 / UNITS[idx] as f64, NAMES[idx])
    }
}

fn fmt_uptime(uptime: Option<Duration>) -> String {
    match uptime {
        None => "-".into(),
        Some(d) => fmt_uptime_secs(d.as_secs()),
    }
}

fn fmt_uptime_secs(secs: u64) -> String {
    match secs {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h{:02}", s / 3600, (s % 3600) / 60),
        s => format!("{}d{}", s / 86_400, (s % 86_400) / 3600),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::host::{Disk, Mem};
    use crate::source::Entity;
    use crate::source::Kind;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn screen(app: &App, w: u16, h: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    /// Lignes de l'écran, pour ce qui se voit ligne par ligne (la règle graphes/logs).
    fn rows(app: &App, w: u16, h: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let content = terminal.backend().buffer().content();
        let (w, h) = (w as usize, h as usize);
        (0..h)
            .map(|y| {
                (0..w)
                    .map(|x| content[y * w + x].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    fn host() -> Host {
        Host {
            name: "serveur".into(),
            uptime_secs: 90_000,
            load: [0.12, 0.2, 0.31],
            cores: vec![10.0, 20.0, 5.0, 1.0],
            cpu_total: 9.0,
            mem: Mem {
                used: 3 * 1024u64.pow(3),
                total: 16 * 1024u64.pow(3),
            },
            swap: Mem {
                used: 512,
                total: 2 * 1024u64.pow(3),
            },
            disk: Disk {
                used: 40 * 1024u64.pow(3),
                total: 100 * 1024u64.pow(3),
            },
            proc_cpu_pct: 2.1,
            proc_mem_bytes: 320 * 1024u64.pow(2),
            proc_threads: 3,
            proc_pid: 4242,
            proc_cmd: "dashtop".into(),
        }
    }

    fn app_with_host() -> App {
        let mut app = App::new();
        app.host = host();
        app
    }

    fn service(name: &str, cpu: f64, mem: u64, status: Status) -> Entity {
        Entity {
            kind: Kind::Service,
            name: name.into(),
            unit: name.into(),
            status,
            cpu_pct: cpu,
            cpu_usage_usec: 0,
            mem_bytes: mem,
            net_bytes: None,
            write_bytes: None,
            uptime: Some(Duration::from_secs(7_200)),
            restarts: 2,
            exit: None,
            pids: 3,
            labels: vec![],
            source: "systemd",
        }
    }

    /// Panneau de logs (carte sélectionnée, `Entrée`) : lignes lues, « chargement », raison de l'échec.
    #[test]
    fn les_logs_de_la_carte_affichent_lignes_chargement_et_raison() {
        let mut app = app_with_host();
        app.entities = vec![service("nginx.service", 1.0, 1024, Status::Running)];
        app.pinned = vec!["nginx.service".into()];
        app.detail = true;
        app.logs_open = Some("nginx.service".into());
        app.log_lines = vec!["10:00 worker started".into()];

        let s = screen(&app, 110, 30);
        assert!(s.contains("logs nginx.service"), "{s}");
        assert!(s.contains("10:00 worker started"), "{s}");

        app.log_lines.clear();
        let s = screen(&app, 110, 30);
        assert!(s.contains("chargement"), "{s}");

        app.log_error = Some("journalctl : absent sur cet hôte".into());
        let s = screen(&app, 110, 30);
        assert!(s.contains("journalctl : absent sur cet hôte"), "{s}");
    }

    /// Sur une carte large, les compteurs suivent l'art : la largeur demandée au badge est un
    /// plafond de signes, pas la place qu'occupent les signes.
    #[test]
    fn les_compteurs_suivent_l_art_sur_carte_large() {
        let mut app = app_with_host();
        app.entities = vec![service("nginx", 1.0, 1024, Status::Running)];
        app.pinned = vec!["nginx".into()];
        app.detail = true;

        let rows = rows(&app, 200, 50);
        let line = rows
            .iter()
            .find(|r| r.contains("ram 1.0Ki"))
            .expect("les compteurs cpu/ram/up");
        let head = &line[..line.find("cpu").unwrap()];
        let art_w = head.trim_end().chars().count();
        assert!(art_w > 10, "l'art du nom occupe sa place : {line}");
        let gap = head.chars().count() - art_w;
        assert!(gap <= 3, "écart entre l'art et les compteurs : {gap}");
    }

    /// La grille se règle sur la taille minimale de la carte (40 colonnes, 10 lignes), en priorité en
    /// rangées : deux cartes prennent toute la largeur, l'une sur l'autre. Une fenêtre plus petite que
    /// la carte donne une colonne d'une rangée.
    #[test]
    fn la_grille_se_regle_sur_la_taille_minimale() {
        assert_eq!(grid(Rect::new(0, 0, 120, 30), 8), (3, 3));
        assert_eq!(grid(Rect::new(0, 0, 120, 30), 2), (1, 2));
        assert_eq!(grid(Rect::new(0, 0, 30, 6), 4), (1, 1));
    }

    /// Une règle de traits sépare les graphes des logs, dans la carte comme en carte agrandie.
    #[test]
    fn une_regle_separe_les_graphes_des_logs() {
        let mut app = app_with_host();
        app.entities = vec![service("nginx.service", 1.0, 1024, Status::Running)];
        app.pinned = vec!["nginx.service".into()];
        for detail in [false, true] {
            app.detail = detail;
            let rules = rows(&app, 110, 30)
                .into_iter()
                .filter(|r| {
                    let line = r.trim_end();
                    line.chars().all(|c| matches!(c, '─' | '│' | '║'))
                        && line.matches('─').count() >= 8
                })
                .count();
            assert!(rules >= 1, "détail {detail} : {:?}", rows(&app, 110, 30));
        }
    }

    /// Carte agrandie (`Entrée`) : la carte sélectionnée occupe tout le corps, les autres
    /// disparaissent, le header reste pour changer de carte.
    #[test]
    fn la_carte_agrandie_masque_les_autres_et_garde_le_header() {
        let mut app = app_with_host();
        app.entities = vec![
            service("nginx.service", 1.0, 1024, Status::Running),
            service("ssh.service", 2.0, 2048, Status::Running),
        ];
        app.pinned = vec!["nginx.service".into(), "ssh.service".into()];
        let grid = screen(&app, 110, 30);
        assert!(grid.contains("ssh.service"), "{grid}");

        app.detail = true;
        app.logs_open = Some("nginx.service".into());
        app.set_logs("nginx.service", Ok(vec!["worker started".into()]));
        let s = screen(&app, 110, 30);
        assert!(s.contains("nginx.service"), "{s}");
        assert!(s.contains("worker started"), "{s}");
        assert!(
            !s.contains("ssh.service"),
            "les autres cartes sont effacées : {s}"
        );
        assert!(s.contains("dashtop 2.1% CPU"), "le header reste : {s}");
    }

    /// Recherche dans les logs (`/`, `n`/`N`) : la ligne porteuse est surlignée, le titre compte,
    /// `j`/`k` décalent la fenêtre.
    #[test]
    fn la_recherche_surle_les_logs_et_le_titre_compte() {
        let mut app = app_with_host();
        app.entities = vec![service("nginx.service", 1.0, 1024, Status::Running)];
        app.pinned = vec!["nginx.service".into()];
        app.detail = true;
        app.logs_open = Some("nginx.service".into());
        app.set_logs(
            "nginx.service",
            Ok(vec![
                "démarrage".into(),
                "ERR écoute".into(),
                "point".into(),
            ]),
        );
        app.log_query = "err".into();
        let s = screen(&app, 110, 30);
        assert!(s.contains("logs nginx.service"), "{s}");
        assert!(s.contains("ERR écoute"), "{s}");
        assert!(
            cells(&app, 110, 30)
                .into_iter()
                .any(|(_, c)| c == app.theme.warn),
            "la ligne porteuse est surlignée"
        );

        app.log_scroll = 2;
        let s = screen(&app, 110, 30);
        assert!(!s.contains("ERR écoute"), "la fenêtre est décalée : {s}");
        assert!(s.contains("point"), "{s}");
    }

    /// Ce que l'onglet Incidents affichait, porté sur la carte : état, code de sortie, OOM.
    #[test]
    fn la_carte_porte_letat_le_code_de_sortie_et_oom() {
        let mut app = app_with_host();
        let mut mort = service("api-legacy", 0.0, 0, Status::Exited);
        mort.exit = Some(crate::source::ExitInfo {
            code: Some(137),
            oom_killed: true,
            finished: None,
        });
        app.entities = vec![mort];
        app.pinned = vec!["api-legacy".into()];

        let s = screen(&app, 110, 30);
        assert!(s.contains("Exited 137 oom"), "{s}");
        assert!(s.contains("api-legacy"), "{s}");
    }

    /// Graphe de la carte : points braille U+2800, étiquettes cpu/net/io. Le header n'a plus de graphe.
    #[test]
    fn le_graphe_dessine_la_serie_de_la_carte() {
        let mut app = app_with_host();
        app.entities = vec![service("nginx.service", 42.0, 1024, Status::Running)];
        app.pinned = vec!["nginx.service".into()];
        app.series.insert(
            "nginx.service".into(),
            (0..80)
                .map(|i| [i as f64, i as f64 * 1024.0, 0.0, 0.0])
                .collect(),
        );

        let s = screen(&app, 100, 24);
        assert!(s.contains("nginx.service"), "{s}");
        assert!(s.contains("cpu"), "{s}");
        assert!(!s.contains("graphe"), "le graphe vit dans la carte : {s}");
        let points: Vec<char> = s
            .chars()
            .filter(|c| (0x2800..=0x28ff).contains(&(*c as u32)))
            .collect();
        assert!(points.len() >= 3, "une ligne braille par série : {s}");
    }

    /// Carte sans série (premier tick) : la ligne reste, elle annonce la série en cours.
    #[test]
    fn le_graphe_dune_carte_sans_serie_restera_affiche() {
        let mut app = app_with_host();
        app.entities = vec![service("nginx.service", 1.0, 1024, Status::Running)];
        app.pinned = vec!["nginx.service".into()];
        let s = screen(&app, 100, 24);
        assert!(s.contains("nginx.service"), "{s}");
        assert!(s.contains("série en cours"), "{s}");
    }

    /// Le header donne le nombre de cœurs et le CPU total : plus de barres par cœur.
    #[test]
    fn le_header_donne_le_nombre_de_coeurs() {
        let mut app = app_with_host();
        app.host.cores = vec![40.0, 100.0];
        let s = screen(&app, 100, 24);
        assert!(s.contains("2 coeurs"), "{s}");
        assert!(s.contains("cpu 9.0%"), "{s}");
        assert!(!s.contains("cœurs"), "la section cœurs est partie : {s}");
    }

    #[test]
    fn le_selecteur_de_theme_liste_les_themes() {
        for (w, h) in [(100, 24), (80, 24)] {
            let mut app = App::new();
            app.theme_notice = true;
            let s = screen(&app, w, h);
            assert!(s.contains("thème catppuccin-mocha"), "{w}×{h} : {s}");
            for name in theme::NAMES.iter().skip(1) {
                assert!(s.contains(name), "{name} à {w}×{h} : {s}");
            }
        }
    }

    /// Icônes : le glyphe Nerd Font sur demande, le mot ASCII par défaut (terminal dépouillé).
    #[test]
    fn les_icones_sont_optionnelles_et_le_repli_ascii() {
        let app = app_with_host();
        let ascii = screen(&app, 100, 24);
        assert!(ascii.contains("cpu 9.0%"), "{ascii}");

        let mut nerd = app_with_host();
        nerd.icons = true;
        let s = screen(&nerd, 100, 24);
        assert!(!s.contains("cpu 9.0%"), "le glyphe remplace le mot : {s}");
        assert!(s.contains('\u{f2db}'), "glyphe Nerd Font : {s}");
    }

    /// Le header : le système, puis le processus dashtop. Pas de barres par cœur, pas de graphe.
    #[test]
    fn header_affiche_toutes_les_stats_hote() {
        let screen = screen(&app_with_host(), 100, 24);
        for expected in [
            "serveur",
            "load 0.12 0.20 0.31",
            "up 1d1",
            "cpu 9.0%",
            "ram 3.0Gi/16.0Gi",
            "swap 512B/2.0Gi",
            "disque 40.0Gi/100.0Gi",
            "dashtop 2.1% CPU",
            "threads",
        ] {
            assert!(screen.contains(expected), "{expected} : {screen}");
        }
        assert!(
            screen.contains(['█', '▉', '▊', '▋', '▌', '▍', '▎', '▏']),
            "la jauge Ram est dans le header : {screen}"
        );
        assert!(
            !screen.contains("cœurs"),
            "la section cœurs est partie : {screen}"
        );
        assert!(
            !screen.contains("graphe"),
            "le graphe est dans les cartes : {screen}"
        );
    }

    #[test]
    fn header_sans_hote_ne_panique_pas() {
        let app = App::new();
        let screen = screen(&app, 60, 12);
        assert!(screen.contains("hôte inconnu"), "{screen}");
        assert!(screen.contains("cpu 0.0%"), "{screen}");
    }

    /// La zone de recherche porte l'ordre du tri (`s`) sur toutes les entités, pas seulement les cartes.
    #[test]
    fn la_recherche_liste_dans_lordre_du_tri() {
        let mut app = App::new();
        app.entities = vec![
            service("b.service", 1.0, 1024, Status::Running),
            service("a.service", 9.0, 4096, Status::Failed),
        ];
        app.sort = crate::source::SortKey::Mem;
        // Ce que font `apply` et `cycle_sort` : les entités sont triées avant d'être rendues.
        crate::source::sort_entities(&mut app.entities, app.sort);
        app.open_picker();
        let screen = screen(&app, 90, 20);
        for expected in ["a.service", "b.service", "Failed", "9.0% cpu", "épingler"] {
            assert!(screen.contains(expected), "{expected} : {screen}");
        }
        // Tri par RAM : la ligne la plus grosse est en tête.
        let a = screen.find("a.service").unwrap();
        let b = screen.find("b.service").unwrap();
        assert!(a < b, "tri par RAM : {screen}");
    }

    /// Les 6 lignes du tableau d'Architecture.md : une situation à la fois, rendered on screen.
    #[test]
    fn les_six_lignes_de_la_matrice() {
        let unavail = |r: &str| SourceStatus::Unavailable(r.into());
        let cases: [(&str, SourceStatus, &str); 6] = [
            (
                "systemd",
                unavail("D-Bus système : introuvable"),
                "pas de D-Bus/systemd",
            ),
            ("docker", unavail("No such file"), "docker.sock absent"),
            (
                "docker",
                unavail("Permission denied"),
                "docker.sock non lisible",
            ),
            (
                "cgroup",
                SourceStatus::Degraded("cgroup v1 : stats du PID principal seulement".into()),
                "cgroup v1 : stats du PID principal seulement",
            ),
            (
                "logs",
                unavail("journalctl : accès refusé"),
                "journal système illisible",
            ),
            (
                "logs",
                unavail("journalctl : absent sur cet hôte"),
                "logs indisponibles sur cet hôte",
            ),
        ];
        for (i, (name, status, expected)) in cases.iter().enumerate() {
            let mut app = App::new();
            if *name == "logs" {
                app.logs = status.clone();
            } else {
                app.sources = vec![(*name, status.clone())];
            }
            let screen = screen(&app, 120, 30);
            assert!(screen.contains(expected), "ligne {} : {screen}", i + 1);
        }
    }

    #[test]
    fn sources_pretes_na_affiche_aucune_degradation() {
        let mut app = App::new();
        app.sources = vec![("systemd", SourceStatus::Ready)];
        assert!(degradations(&app).is_empty());
        assert!(!screen(&app, 80, 24).contains("dégradation"));
    }

    #[test]
    fn aide_affiche_les_touches() {
        let mut app = App::new();
        app.help = true;
        let screen = screen(&app, 80, 24);
        for key in [
            "q quitter",
            "g/G",
            "Entrée carte",
            "s tri",
            "t thème",
            "r rafraîchir",
            "/ rechercher",
            "d désépingle",
        ] {
            assert!(screen.contains(key), "{key} : {screen}");
        }
    }

    #[test]
    fn entree_agrandit_les_logs_de_la_carte() {
        let mut app = App::new();
        app.detail = true;
        let mut e = service("nginx.service", 0.0, 0, Status::Failed);
        e.exit = Some(crate::source::ExitInfo {
            code: Some(1),
            oom_killed: true,
            finished: Some("2026-11-28T09:41:02Z".into()),
        });
        app.entities = vec![e];
        app.pinned = vec!["nginx.service".into()];
        app.logs_open = Some("nginx.service".into());
        app.set_logs(
            "nginx.service",
            Ok(vec!["worker exited with code 1".into()]),
        );
        let screen = screen(&app, 100, 24);
        for expected in [
            "nginx.service",
            "systemd",
            "Failed 1 oom",
            "logs nginx.service",
            "worker exited with code 1",
        ] {
            assert!(screen.contains(expected), "{expected} : {screen}");
        }
    }

    /// La carte porte son nom en demi-blocs, et sa couleur est celle de son état.
    #[test]
    fn la_carte_porte_son_nom_en_ascii_art() {
        let app = app_epingle(&["nginx.service", "grafana"]);
        let screen = screen(&app, 120, 40);
        // « ng » de nginx.service, puis « gr » de grafana : le nom entier, signe par signe.
        assert!(screen.contains("█▄  █ ▄▀▀▀▀"), "{screen}");
        assert!(screen.contains("▄▀▀▀▀ █▀▀▀▄"), "{screen}");
    }

    /// Rouge arrêté et sorti, vert en service, jaune en démarrage : la couleur du cadre, du titre
    /// et de la colonne d'état. L'art du nom, lui, est un gris stable (test suivant).
    #[test]
    fn le_cadre_et_le_titre_prennent_la_couleur_de_letat() {
        let t = theme::resolve("nord", &theme::Themes::new());
        assert_eq!(status_color(&t, Status::Running), t.good, "running : vert");
        assert_eq!(
            status_color(&t, Status::Starting),
            t.warn,
            "starting : jaune"
        );
        assert_eq!(status_color(&t, Status::Exited), t.bad, "exited : rouge");
        assert_eq!(status_color(&t, Status::Failed), t.bad, "failed : rouge");
    }

    /// L'art du nom ne suit plus l'état : un gris neutre légèrement plus clair que le fond, ou le
    /// gris secondaire du thème quand le fond est celui du terminal.
    #[test]
    fn lart_est_un_gris_stable_plus_clair_que_le_fond() {
        let t = theme::resolve("nord", &theme::Themes::new());
        // nord : fond 2e3440 (moyenne 54) → gris 686868 (104), au-dessus du fond.
        match art_color(&t) {
            Color::Rgb(r, g, b) => {
                assert_eq!(r, g, "gris neutre");
                assert_eq!(g, b, "gris neutre");
                assert!(r > 54, "plus clair que la moyenne du fond : {r}");
            }
            other => panic!("fond RGB : gris attendu, reçu {other:?}"),
        }
        let flat = theme::resolve("flat-remix", &theme::Themes::new());
        assert_eq!(
            art_color(&flat),
            flat.muted,
            "fond du terminal : gris secondaire du thème"
        );
    }

    /// Styles posés sur les glyphes de cadre : ce que le terminal recevra.
    fn border_styles(app: &App, w: u16, h: u16) -> Vec<Style> {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .filter(|c| {
                matches!(
                    c.symbol(),
                    "╭" | "╮"
                        | "╰"
                        | "╯"
                        | "─"
                        | "│"
                        | "╔"
                        | "╗"
                        | "╚"
                        | "╝"
                        | "═"
                        | "║"
                )
            })
            .map(|c| c.style())
            .collect()
    }

    /// Couleurs posées sur la ligne qui porte `needle` : bordures et cases vides comptées.
    fn row_colors(app: &App, needle: &str) -> Vec<Color> {
        let (w, h) = (120usize, 40usize);
        let mut terminal = Terminal::new(TestBackend::new(w as u16, h as u16)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let content = terminal.backend().buffer().content();
        (0..h)
            .find(|&y| {
                (0..w)
                    .map(|x| content[y * w + x].symbol())
                    .collect::<String>()
                    .contains(needle)
            })
            .map(|y| {
                (0..w)
                    .filter_map(|x| {
                        let cell = &content[y * w + x];
                        (!matches!(cell.symbol(), " " | "│" | "║")).then(|| cell.style().fg)
                    })
                    .flatten()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Compteur que la source ne mesure pas : la rangée de graphe garde sa place, grise et sans points.
    #[test]
    fn un_compteur_non_mesure_grise_sa_rangee_de_graphe() {
        let app = app_epingle(&["nginx.service"]);
        let s = screen(&app, 120, 40);
        for row in ["cpu ", "net  non mesuré", "io "] {
            assert!(s.contains(row), "{row} : {s}");
        }
        let net = s.lines().find(|l| l.contains("net  non mesuré")).unwrap();
        assert!(
            !net.chars()
                .any(|c| c as u32 >= 0x2800 && c as u32 <= 0x28ff),
            "pas de points braille sur la rangée grise : {net}"
        );
        let t = &app.theme;
        let net = row_colors(&app, "net  non mesuré");
        assert!(
            !net.is_empty() && net.iter().all(|c| *c == t.muted),
            "rangée entièrement grise : {net:?}"
        );
        let cpu = row_colors(&app, "cpu ");
        assert!(
            cpu.iter().any(|c| *c != t.muted),
            "la rangée mesurée garde ses points colorés : {cpu:?}"
        );
    }

    /// Bordure à la couleur de l'état : verte en service, rouge pour la carte sortie.
    #[test]
    fn la_bordure_porte_la_couleur_de_letat() {
        let mut app = app_epingle(&["nginx.service", "grafana"]);
        app.entities.get_mut(1).unwrap().status = Status::Exited;
        let t = &app.theme;
        let styles = border_styles(&app, 120, 40);
        assert!(
            styles.iter().any(|s| s.fg == Some(t.good)),
            "carte en service : verte : {styles:?}"
        );
        app.entities.get_mut(0).unwrap().status = Status::Failed;
        let styles = border_styles(&app, 120, 40);
        assert!(
            styles.iter().any(|s| s.fg == Some(t.bad)),
            "carte échouée : rouge : {styles:?}"
        );
        assert!(
            styles
                .iter()
                .any(|s| s.add_modifier.contains(Modifier::DIM)),
            "les cartes non sélectionnées sont estompées : {styles:?}"
        );
        assert!(
            styles
                .iter()
                .any(|s| s.add_modifier.contains(Modifier::BOLD) && s.fg == Some(t.bad)),
            "la carte sélectionnée est pleine et grasse : {styles:?}"
        );
    }

    /// La sélection se lit à la bordure double, pas à la couleur.
    #[test]
    fn la_carte_selectionnee_est_en_bordure_double() {
        let app = app_epingle(&["nginx.service", "grafana"]);
        let s = screen(&app, 120, 40);
        assert!(s.contains("╔") && s.contains("║"), "sélection double : {s}");
        assert!(s.contains("╭"), "carte non sélectionnée arrondie : {s}");
    }

    /// Cadres arrondis comme bashtop, dans la carte comme dans les panneaux.
    #[test]
    fn les_cadres_sont_arrondis() {
        let app = app_epingle(&["nginx.service", "grafana"]);
        let s = screen(&app, 120, 40);
        for coin in ["╭", "╮", "╰", "╯"] {
            assert!(s.contains(coin), "{coin} : {s}");
        }
    }

    /// Une case libre entre la bordure et les logs : les lignes ne collent pas au cadre.
    #[test]
    fn les_logs_ont_une_case_de_marge() {
        let mut app = app_epingle(&["nginx.service"]);
        app.set_logs(
            "nginx.service",
            Ok(vec![
                "Jul 06 19:54:48 hote systemd[1]: Started nginx service".into(),
            ]),
        );
        let rows = rows(&app, 120, 40);
        let line = rows.iter().find(|r| r.contains("Started nginx")).unwrap();
        let chars: Vec<char> = line.chars().collect();
        let border = chars.iter().position(|&c| matches!(c, '│' | '║')).unwrap();
        assert_eq!(chars[border + 1], ' ', "marge gauche : {line}");
        let shown: String = chars[border + 2..].iter().collect();
        assert!(
            shown.starts_with("Jul 06"),
            "les logs commencent après la marge : {line}"
        );
        let right = chars.iter().rposition(|&c| matches!(c, '│' | '║')).unwrap();
        assert_eq!(chars[right - 1], ' ', "marge droite : {line}");
    }

    /// Une case de marge de chaque côté des graphes : les labels ne collent pas au cadre.
    #[test]
    fn les_graphes_ont_une_case_de_marge() {
        let app = app_epingle(&["nginx.service"]);
        let rows = rows(&app, 120, 40);
        let line = rows
            .iter()
            .find(|r| r.contains("cpu") && r.contains("série"))
            .unwrap();
        let chars: Vec<char> = line.chars().collect();
        let border = chars.iter().position(|&c| matches!(c, '│' | '║')).unwrap();
        assert_eq!(chars[border + 1], ' ', "marge gauche : {line}");
        assert!(
            chars[border + 2..].starts_with(&['c', 'p', 'u'][..]),
            "le label commence après la marge : {line}"
        );
        let right = chars.iter().rposition(|&c| matches!(c, '│' | '║')).unwrap();
        assert_eq!(chars[right - 1], ' ', "marge droite : {line}");
    }

    #[test]
    fn le_filtre_saisi_apparait_dans_le_pied() {
        let mut app = App::new();
        app.filtering = true;
        app.push_filter('n');
        app.push_filter('g');
        let screen = screen(&app, 80, 24);
        assert!(screen.contains("/ ng"), "{screen}");
    }

    /// Le thème change les couleurs, pas la structure.
    #[test]
    fn le_theme_change_les_couleurs_pas_le_contenu() {
        let mut nord = App {
            theme: theme::resolve("nord", &theme::Themes::new()),
            ..App::new()
        };
        nord.entities = vec![service("nginx.service", 1.0, 1024, Status::Running)];
        let mut mocha = App {
            theme: theme::resolve("catppuccin-mocha", &theme::Themes::new()),
            ..App::new()
        };
        mocha.entities = nord.entities.clone();

        let a = cells(&nord, 80, 24);
        let b = cells(&mocha, 80, 24);
        let text = |c: &[(String, Color)]| c.iter().map(|(s, _)| s.as_str()).collect::<String>();
        let colors = |c: &[(String, Color)]| {
            c.iter()
                .map(|(_, col)| *col)
                .collect::<std::collections::HashSet<_>>()
        };
        assert_eq!(text(&a), text(&b), "même contenu sous deux thèmes");
        assert_ne!(colors(&a), colors(&b), "deux thèmes, deux palettes");
    }

    /// Écrans étrots : rien ne déborde, rien ne panique.
    #[test]
    fn rendu_sur_des_ecrans_etroits() {
        let mut app = app_with_host();
        app.entities = vec![service("nginx.service", 1.0, 1024, Status::Running)];
        for (w, h) in [(40, 12), (30, 10), (24, 9), (20, 8)] {
            let s = screen(&app, w, h);
            assert!(s.contains("dashtop"), "{w}x{h} : {s}");
        }
    }

    fn cells(app: &App, w: u16, h: u16) -> Vec<(String, Color)> {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .filter(|c| !c.symbol().trim().is_empty())
            .map(|c| (c.symbol().to_string(), c.fg))
            .collect()
    }

    #[test]
    fn raison_detat_coupee() {
        assert_eq!(cap("socket absent".into()), "socket absent");
        let long = cap("/var/run/docker.sock: permission denied".into());
        assert_eq!(long.chars().count(), 21);
        assert!(long.ends_with('…'), "{long}");
    }

    #[test]
    fn octets() {
        assert_eq!(fmt_bytes(0), "0B");
        assert_eq!(fmt_bytes(1023), "1023B");
        assert_eq!(fmt_bytes(1024), "1.0Ki");
        assert_eq!(fmt_bytes(36_700_160), "35.0Mi");
        assert_eq!(fmt_bytes(3 * 1024u64.pow(3)), "3.0Gi");
        assert_eq!(fmt_bytes(5 * 1024u64.pow(4)), "5.0Ti");
    }

    #[test]
    fn uptime() {
        assert_eq!(fmt_uptime(None), "-");
        assert_eq!(fmt_uptime(Some(Duration::new(45, 0))), "45s");
        assert_eq!(fmt_uptime(Some(Duration::new(300, 0))), "5m");
        assert_eq!(fmt_uptime(Some(Duration::new(7_500, 0))), "2h05");
        assert_eq!(fmt_uptime(Some(Duration::new(90_000, 0))), "1d1");
    }

    #[test]
    fn ratio_et_jauge() {
        let t = Theme::default();
        assert_eq!(
            ratio(Mem {
                used: 50,
                total: 100
            }),
            50.0
        );
        assert_eq!(ratio(Mem { used: 1, total: 0 }), 0.0);
        assert_eq!(gauge(&t, 10.0), t.good);
        assert_eq!(gauge(&t, 95.0), t.bad);
    }

    fn container(name: &str) -> Entity {
        Entity {
            net_bytes: Some(9_000),
            write_bytes: Some(4_000),
            source: "docker",
            ..service(name, 7.5, 20_000_000, Status::Running)
        }
    }

    /// Écran avec deux cartes épinglées : un service (sans compteur réseau) et un container.
    fn app_epingle(names: &[&str]) -> App {
        let mut app = App::new();
        app.entities = vec![service("nginx.service", 12.5, 36_700_160, Status::Running)];
        app.entities.push(container("grafana"));
        app.pinned = names.iter().map(|n| (*n).to_string()).collect();
        app.series.insert(
            "grafana".to_string(),
            (0..60)
                .map(|i| {
                    [
                        i as f64 % 30.0,
                        20_000_000.0,
                        i as f64 * 100.0,
                        i as f64 * 50.0,
                    ]
                })
                .collect(),
        );
        app.logs_open = Some("grafana".into());
        app.set_logs("grafana", Ok(vec!["grafana: serving http".into()]));
        app
    }

    #[test]
    fn la_carte_epinglee_affiche_art_graphes_compteurs_et_logs() {
        let app = app_epingle(&["nginx.service", "grafana"]);
        let screen = screen(&app, 120, 40);
        for expected in [
            "nginx.service",
            "grafana",
            "█▄  █ ▄▀▀▀▀", // blocs : le nom du service, signe par signe
            "▄▀▀▀▀ █▀▀▀▄", // blocs : le nom du container
            "cpu   7.5%",
            "net 5.8Ki/s",
            "io  2.9Ki/s",
            "pids 3",
            "grafana: serving http",
            // La boucle lit toutes les cartes épinglées : celle qui n'a pas encore lu le dit.
            "chargement des logs de nginx.service",
        ] {
            assert!(screen.contains(expected), "{expected} : {screen}");
        }
    }

    #[test]
    fn la_carte_d_un_service_sans_compteur_le_dit() {
        let app = app_epingle(&["nginx.service"]);
        let screen = screen(&app, 120, 40);
        // Le service n'a ni compteur réseau ni compteur disque : la carte l'écrit, le graphe reste là.
        assert!(screen.contains("net non mesuré"), "{screen}");
        assert!(screen.contains("io  non mesuré"), "{screen}");
        assert!(screen.contains("cpu  12.5%"), "{screen}");
    }

    #[test]
    fn lecran_vide_indique_la_recherche() {
        let app = app_epingle(&[]);
        let screen = screen(&app, 100, 30);
        assert!(screen.contains("aucune carte épinglée"), "{screen}");
        assert!(screen.contains("rechercher"), "{screen}");
    }

    #[test]
    fn la_zone_de_recherche_liste_filtre_et_marque_les_epingles() {
        let mut app = app_epingle(&["grafana"]);
        app.open_picker();
        let zone = screen(&app, 100, 30);
        assert!(zone.contains("rechercher et épingler"), "{zone}");
        assert!(zone.contains("* grafana"), "{zone}");
        assert!(zone.contains("nginx.service"), "{zone}");
        assert!(zone.contains("grafana  docker"), "{zone}");
        assert!(zone.contains("épingle"), "{zone}");
        app.filter = "nginx".into();
        assert_eq!(app.picker_rows().len(), 1, "le filtre porte sur la zone");
        let filtered = screen(&app, 100, 30);
        assert!(filtered.contains("filtre nginx"), "{filtered}");
    }

    #[test]
    fn les_cartes_rendent_sur_un_ecran_etroit() {
        let app = app_epingle(&["nginx.service", "grafana", "un.autre.service"]);
        for (w, h) in [(60, 18), (80, 24), (200, 60)] {
            let s = screen(&app, w, h);
            assert!(s.contains("dashtop") || s.contains("hôte"), "{w}x{h}");
        }
    }
}
