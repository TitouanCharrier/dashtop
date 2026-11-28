//! Rendu pur : `render` ne touche jamais l'I/O, ne connaît que `&App` (Architecture.md).
//!
//! Les couleurs viennent du thème (`theme.rs`), jamais d'une constante locale.

pub mod badge;
pub mod graph;
pub mod theme;

use std::time::Duration;

use ratatui::{
    layout::{Alignment, Constraint, Layout, Position, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span, Text},
    widgets::{
        Bar, BarChart, BarGroup, Block, Borders, Cell, Clear, Paragraph, Row, Table, Widget, Wrap,
    },
    Frame,
};

use crate::app::{App, Tab};
use crate::host::Host;
use crate::source::{Entity, SourceStatus, Status};
use crate::ui::theme::Theme;

const CONSTRAINTS: [Constraint; 6] = [
    Constraint::Min(20),
    Constraint::Length(15),
    Constraint::Length(7),
    Constraint::Length(9),
    Constraint::Length(11),
    Constraint::Length(4),
];

pub fn render(frame: &mut Frame, app: &App) {
    let area = frame.area();
    // Le fond des thèmes clairs (whiteout, flat-remix-light) doit couvrir tout l'écran.
    Block::new()
        .bg(app.theme.bg)
        .render(area, frame.buffer_mut());
    let degrades = degradations(app);
    // Le header tient sur 6 lignes ; un terminal plus bas ne garde que le titre et le CPU/RAM.
    let header = if area.height >= 10 { 6 } else { 4 };
    // Barres par cœur et graphe : que sur un écran qui a la place, la liste prime.
    let roomy = area.width >= 70 && area.height >= 22;
    // La matrice est bornée : la liste des entités garde la place, le texte de la matrice se coupe.
    let matrix = if degrades.is_empty() {
        Constraint::Length(0)
    } else {
        Constraint::Length((1 + degrades.len() as u16 + 2).min(9))
    };
    let [header, matrix, cores, graph, body, footer] = Layout::vertical([
        Constraint::Length(header),
        matrix,
        Constraint::Length(if roomy { 5 } else { 0 }),
        Constraint::Length(if roomy { 4 } else { 0 }),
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
    if roomy {
        render_cores(frame, cores, app);
        render_graph(frame, graph, app);
    }
    render_body(frame, body, app);
    render_footer(frame, footer, app);
    if app.picker {
        render_picker(frame, frame.area(), app);
    }
    if app.help {
        render_help(frame, frame.area(), app);
    }
}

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
            if app.home {
                format!("accueil · {} cartes", app.pinned.len())
            } else {
                app.tab.label().to_string()
            },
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
        Span::raw("  "),
        Span::styled(
            icon(app.icons, "\u{f1c0}", "ram"),
            Style::default().fg(t.muted),
        ),
        Span::styled(
            fmt_pair(host.mem),
            Style::default().fg(gauge(t, ratio(host.mem))),
        ),
    ]);

    let cores = Line::from(vec![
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
        Span::raw("  "),
        Span::styled("cœurs ", Style::default().fg(t.muted)),
        Span::styled(
            fmt_cores(host),
            Style::default().fg(gauge(t, host.cpu_total as f64)),
        ),
    ]);

    frame.render_widget(
        Paragraph::new(vec![title, stats, cores, sources_line(app, t)]).block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" {name} ")),
        ),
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
            Block::default()
                .borders(Borders::ALL)
                .title(" dégradation ")
                .title_style(Style::default().fg(t.warn)),
        ),
        area,
    );
}

fn render_body(frame: &mut Frame, area: Rect, app: &App) {
    // Écran d'accueil : les cartes épinglées. `Entrée` agrandit les logs de la carte sélectionnée.
    if app.home {
        if app.detail {
            let [cards, logs] =
                Layout::vertical([Constraint::Percentage(45), Constraint::Min(4)]).areas(area);
            render_home(frame, cards, app);
            render_logs(frame, logs, app);
        } else {
            render_home(frame, area, app);
        }
        return;
    }
    // Onglet Logs, panneau ouvert : la liste reste visible au-dessus des logs.
    if app.tab == Tab::Logs && app.logs_open.is_some() {
        let [list, logs] =
            Layout::vertical([Constraint::Percentage(30), Constraint::Percentage(70)]).areas(area);
        render_list(frame, list, app);
        render_logs(frame, logs, app);
        return;
    }
    // Onglet Incidents : la liste en haut, les avertissements du journal en bas.
    if app.tab == Tab::Incidents {
        let [list, journal] =
            Layout::vertical([Constraint::Min(3), Constraint::Length(4)]).areas(area);
        render_list(frame, list, app);
        render_journal(frame, journal, app);
        return;
    }
    if app.detail && app.current().is_some() {
        let [list, detail] =
            Layout::vertical([Constraint::Min(3), Constraint::Length(5)]).areas(area);
        render_list(frame, list, app);
        render_detail(frame, detail, app);
    } else {
        render_list(frame, area, app);
    }
}

/// Écran d'accueil : les cartes épinglées, deux colonnes, dans l'ordre d'épinglage.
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
                    "/  rechercher puis Entrée : épingle le service ou le container",
                    Style::default().fg(t.ink),
                )),
                Line::from(Span::styled(
                    "h  liste des entités · d  vider l'accueil · ? aide",
                    Style::default().fg(t.muted),
                )),
            ])
            .block(Block::default().borders(Borders::ALL).title(" accueil ")),
            area,
        );
        return;
    }
    let lanes = Layout::vertical(vec![Constraint::Min(10); ranks.len().div_ceil(2)]).split(area);
    for (lane, pair) in ranks.chunks(2).enumerate() {
        let cols = Layout::horizontal(
            pair.iter()
                .map(|_| Constraint::Percentage(50))
                .collect::<Vec<Constraint>>(),
        )
        .split(lanes[lane]);
        for (i, &idx) in pair.iter().enumerate() {
            let selected = ranks.iter().position(|&r| r == idx) == Some(app.selected);
            render_card(frame, cols[i], app, idx, selected);
        }
    }
}

/// Carte épinglée : ascii art + compteurs, trois graphes (CPU, réseau, écriture disque), logs.
fn render_card(frame: &mut Frame, area: Rect, app: &App, idx: usize, selected: bool) {
    let t = &app.theme;
    let Some(e) = app.entities.get(idx) else {
        return;
    };
    let card = Block::default()
        .borders(Borders::ALL)
        .title(format!(" {} ", e.name))
        .title_style(
            Style::default()
                .fg(status_color(t, e.status))
                .add_modifier(Modifier::BOLD),
        )
        .border_style(Style::default().fg(if selected { t.accent } else { t.muted }));
    let inner = card.inner(area);
    frame.render_widget(card, area);
    if inner.height < 4 || inner.width < 14 {
        return;
    }
    let [head, graphs, logs] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Min(1),
    ])
    .areas(inner);

    let (ring, art) = (&app.series.get(&e.name), badge::badge(&e.name, e.kind));
    let points = |slot: usize| -> Vec<f64> {
        ring.map(|r| r.iter().map(|p| p[slot]).collect())
            .unwrap_or_default()
    };
    let rate = |slot: usize| fmt_bytes(points(slot).last().copied().unwrap_or(0.0) as u64);

    // Le badge ne joue que si la carte est assez large : sinon les compteurs prennent tout.
    let badge_w = if inner.width >= 34 { 13 } else { 0 };
    let [art_area, stats_area] =
        Layout::horizontal([Constraint::Length(badge_w), Constraint::Min(1)]).areas(head);
    frame.render_widget(
        Paragraph::new(
            art.iter()
                .map(|l| {
                    Line::from(Span::styled(
                        l.trim_end().to_string(),
                        Style::default().fg(t.accent),
                    ))
                })
                .collect::<Vec<Line>>(),
        ),
        art_area,
    );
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
                "cpu {:>5.1}%  ram {}",
                e.cpu_pct,
                fmt_bytes(e.mem_bytes)
            )),
            Line::from(format!(
                "net {}  pids {}",
                measured(e.net_bytes.is_some(), format!("{}/s", rate(2))),
                e.pids
            )),
            Line::from(format!(
                "io  {}",
                measured(e.write_bytes.is_some(), format!("{}/s", rate(3)))
            )),
        ])
        .style(Style::default().fg(t.ink)),
        stats_area,
    );

    let width = (inner.width as usize).saturating_sub(5);
    frame.render_widget(
        Paragraph::new(vec![
            spark_row("cpu", &points(0), width, t),
            spark_row("net", &points(2), width, t),
            spark_row("io", &points(3), width, t),
        ]),
        graphs,
    );

    // Logs : la carte sélectionnée lit, les autres gardent les dernières lignes déjà lues.
    let unit = e.unit.as_str();
    let cached = app.card_logs.get(unit);
    let shown: Vec<Line> = match cached {
        Some(lines) if !lines.is_empty() => lines
            .iter()
            .rev()
            .take(logs.height as usize)
            .rev()
            .map(|l| {
                Line::from(Span::styled(
                    trim_line(l, logs.width),
                    Style::default().fg(t.ink),
                ))
            })
            .collect(),
        _ if app.logs_open.as_deref() == Some(unit) => vec![Line::from(Span::styled(
            app.log_error
                .clone()
                .unwrap_or_else(|| format!("chargement des logs de {unit} …")),
            Style::default().fg(if app.log_error.is_some() {
                t.bad
            } else {
                t.muted
            }),
        ))],
        _ => vec![Line::from(Span::styled(
            "logs : j/k sur cette carte",
            Style::default().fg(t.muted),
        ))],
    };
    frame.render_widget(Paragraph::new(shown), logs);
}

/// Ligne de journal coupée à la largeur du panneau, sans empiéter sur la cellule suivante.
fn trim_line(line: &str, width: u16) -> String {
    let limit = width as usize;
    if line.chars().count() <= limit {
        return line.to_string();
    }
    let mut cut: String = line.chars().take(limit.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// Ligne de sparkline avec son étiquette : le graphe de la sélection et les cartes partagent ça.
fn spark_row(label: &str, points: &[f64], width: usize, t: &Theme) -> Line<'static> {
    match graph::sparkline(points, width, 1, t).into_iter().next() {
        Some((text, colors)) => Line::from(
            std::iter::once(Span::styled(
                format!("{label:5}"),
                Style::default().fg(t.muted),
            ))
            .chain(
                text.chars()
                    .zip(colors)
                    .map(|(c, col)| Span::styled(c.to_string(), Style::default().fg(col))),
            )
            .collect::<Vec<Span>>(),
        ),
        None => Line::from(vec![
            Span::styled(format!("{label:5}"), Style::default().fg(t.muted)),
            Span::styled("série en cours …", Style::default().fg(t.muted)),
        ]),
    }
}

/// Zone de recherche-épinglage (`/`) : tous les services et containers de la machine, filtre tapé.
/// `Entrée` épingle la ligne courante (`*` = déjà épinglé), `Échap` ferme.
fn render_picker(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let width = 64u16.min(area.width.saturating_sub(2));
    let height = 16u16.min(area.height.saturating_sub(2));
    let inner = Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    };
    Clear.render(inner, frame.buffer_mut());

    let rows = app.picker_rows();
    let visible = (height as usize).saturating_sub(3);
    let start = (app.selected + 1).saturating_sub(visible);
    let mut lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
        .map(|(rank, &i)| {
            let e = &app.entities[i];
            let pinned = app.pinned.contains(&e.name);
            Line::from(vec![
                Span::styled(
                    if pinned { "* " } else { "  " },
                    Style::default().fg(t.accent),
                ),
                Span::styled(format!("{:<26}", e.name), Style::default().fg(t.ink)),
                Span::styled(
                    format!("{:<9}", format!("{:?}", e.status)),
                    Style::default().fg(status_color(t, e.status)),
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
    if !app.pin_notice.is_empty() {
        lines.push(Line::from(Span::styled(
            app.pin_notice.clone(),
            Style::default().fg(t.bad),
        )));
    }
    lines.push(Line::from(vec![
        Span::styled(
            format!(" filtre {}  ", app.filter),
            Style::default().fg(t.accent),
        ),
        Span::styled(
            format!(
                "Entrée = {} · Échap fermer · {}/{} cartes",
                if app
                    .picker_current()
                    .is_some_and(|e| app.pinned.contains(&e.name))
                {
                    "désépingle"
                } else {
                    "épingle"
                },
                app.pinned.len(),
                crate::app::PINS_MAX
            ),
            Style::default().fg(t.muted),
        ),
    ]));
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .title(" épingler sur l'accueil ")
                .title_style(Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
        ),
        inner,
    );
    frame.set_cursor_position(Position::new(inner.x + 8, inner.y));
}

fn render_list(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let selected = app.selected;
    let rows: Vec<Row> = app
        .rows()
        .into_iter()
        .enumerate()
        .filter_map(|(i, e)| app.entities.get(e).map(|e| (i, e)))
        .map(|(i, e)| {
            let cells = vec![
                Cell::from(e.name.clone()),
                Cell::from(status_cell(e)),
                Cell::from(format!("{:>5.1}%", e.cpu_pct)),
                Cell::from(fmt_bytes(e.mem_bytes)),
                Cell::from(fmt_uptime(e.uptime)),
                Cell::from(format!("{:>3}", e.restarts)),
            ];
            let style = if i == selected {
                Style::default().bg(t.selected).fg(t.ink)
            } else {
                Style::default().fg(status_color(t, e.status))
            };
            Row::new(cells).style(style)
        })
        .collect();

    let header = Row::new(
        ["nom", "statut", "cpu", "ram", "uptime", "rst"]
            .iter()
            .map(|label| {
                if *label == app.sort.label() {
                    format!("{label}*")
                } else {
                    (*label).to_string()
                }
            })
            .collect::<Vec<String>>(),
    )
    .style(Style::default().fg(t.muted));

    let table = Table::new(rows, CONSTRAINTS).header(header).block(
        Block::default()
            .borders(Borders::ALL)
            .title(app.tab.label()),
    );

    frame.render_widget(table, area);
}

/// Détail de la sélection : `Entrée`. Les logs du panneau arrive à l'étape 6.
fn render_detail(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let Some(e) = app.current() else {
        return;
    };
    let exit = match &e.exit {
        None => "aucun arrêt connu".into(),
        Some(x) => {
            let code = x.code.map(|c| c.to_string()).unwrap_or("?".into());
            let oom = if x.oom_killed { " · OOM" } else { "" };
            format!("code {code}{oom} {}", x.finished.as_deref().unwrap_or(""))
        }
    };
    let lines = vec![
        Line::from(vec![
            Span::styled("unité ", Style::default().fg(t.muted)),
            Span::styled(e.unit.clone(), Style::default().fg(t.ink)),
            Span::raw("  "),
            Span::styled("source ", Style::default().fg(t.muted)),
            Span::styled(e.source.to_string(), Style::default().fg(t.ink)),
            Span::raw("  "),
            Span::styled("pids ", Style::default().fg(t.muted)),
            Span::styled(e.pids.to_string(), Style::default().fg(t.ink)),
        ]),
        Line::from(vec![
            Span::styled("labels ", Style::default().fg(t.muted)),
            Span::styled(
                if e.labels.is_empty() {
                    "-".into()
                } else {
                    e.labels.join(" · ")
                },
                Style::default().fg(t.ink),
            ),
        ]),
        Line::from(vec![
            Span::styled("dernier arrêt ", Style::default().fg(t.muted)),
            Span::styled(exit, Style::default().fg(t.bad)),
        ]),
    ];
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" {} ", e.name)),
        ),
        area,
    );
}

/// Statut, avec l'arrêt connu quand il y en a un : `Exited 137 oom` se lit dans la liste.
fn status_cell(e: &Entity) -> String {
    match &e.exit {
        None => format!("{:?}", e.status),
        Some(x) => {
            let code = x.code.map(|c| c.to_string()).unwrap_or_else(|| "?".into());
            let oom = if x.oom_killed { " oom" } else { "" };
            format!("{:?} {code}{oom}", e.status)
        }
    }
}

/// Panneau de logs : lignes lues, chargement, ou raison de l'échec. Jamais vide et muet.
fn render_logs(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let unit = app.logs_open.clone().unwrap_or_default();
    let lines = match &app.log_error {
        Some(reason) => vec![Line::from(Span::styled(
            reason.clone(),
            Style::default().fg(t.bad),
        ))],
        None if app.log_lines.is_empty() => vec![Line::from(Span::styled(
            format!("chargement des logs de {unit} …"),
            Style::default().fg(t.muted),
        ))],
        None => app
            .log_lines
            .iter()
            .map(|l| Line::from(Span::styled(l.clone(), Style::default().fg(t.ink))))
            .collect(),
    };
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" logs {unit} ")),
        ),
        area,
    );
}

/// Barres CPU par cœur, couleur du dégradé. 8 cœurs : le total reste la ligne du header.
fn render_cores(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let bars: Vec<Bar> = app
        .host
        .cores
        .iter()
        .take(8)
        .enumerate()
        .map(|(i, c)| {
            Bar::default()
                .value((*c as f64).round() as u64)
                .label(Line::from(format!("{i}")))
                .text_value(format!("{:.0}", *c))
                .style(Style::default().fg(theme::ramp(t, *c as f64 / 100.0)))
        })
        .collect();
    frame.render_widget(
        BarChart::default()
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(format!(" cœurs {} ", fmt_cores(&app.host))),
            )
            .data(BarGroup::default().bars(&bars))
            .bar_width(3)
            .bar_gap(1)
            .max(100)
            .label_style(Style::default().fg(t.muted))
            .value_style(Style::default().fg(t.ink)),
        area,
    );
}

/// Graphe de la sélection : une ligne braille pour CPU, une pour RAM, dégradé par colonne.
fn render_graph(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let name = match app.current() {
        Some(e) => e.name.clone(),
        None => "aucune sélection".into(),
    };
    let ring = app.series.get(&name);
    let width = area.width.saturating_sub(2).saturating_sub(5) as usize;
    let points = |slot: usize| -> Vec<f64> {
        ring.map(|r| r.iter().map(|p| p[slot]).collect())
            .unwrap_or_default()
    };
    frame.render_widget(
        Paragraph::new(vec![
            spark_row("cpu", &points(0), width, t),
            spark_row("ram", &points(1), width, t),
        ])
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" graphe {name} ")),
        ),
        area,
    );
}

/// Avertissements du journal sur les unités suivies, fenêtre de 5 min (poll du collecteur).
fn render_journal(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    let lines = if app.warnings.is_empty() {
        vec![Line::from(Span::styled(
            "aucun avertissement du journal sur les unités suivies",
            Style::default().fg(t.muted),
        ))]
    } else {
        app.warnings
            .iter()
            .take(area.height.saturating_sub(2) as usize)
            .map(|(unit, msg)| {
                Line::from(vec![
                    Span::styled(format!("{unit} "), Style::default().fg(t.warn)),
                    Span::styled(msg.clone(), Style::default().fg(t.ink)),
                ])
            })
            .collect()
    };
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .title(" journal (5 min) ")
                .title_style(Style::default().fg(t.warn)),
        ),
        area,
    );
}

pub const KEYS: [&str; 13] = [
    "q quitter",
    "j/k déplacer",
    "g/G premier/dernier",
    "/ rechercher + épingler (Entrée)",
    "h accueil / liste",
    "d désépingle tout",
    "Échap fermer la recherche",
    "Entrée détail, logs de la carte (accueil)",
    "Tab onglet",
    "s tri",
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

    let width = 34u16.min(area.width.saturating_sub(2));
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
                .style(Style::default().bg(Color::Black)),
        ),
        inner,
    );
    // Le curseur n'a rien à faire sur une aide.
    frame.set_cursor_position(Position::new(inner.x, inner.y));
}

fn render_footer(frame: &mut Frame, area: Rect, app: &App) {
    let t = &app.theme;
    // Une seule ligne : les touches de la vue, le reste est dans l'aide (`?`).
    let mut lines = vec![
        "q quitter · Tab onglet · s tri · t thème · h accueil · / épingler · ? aide".to_string(),
    ];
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
    if !app.pin_notice.is_empty() && !app.filtering {
        lines = vec![app.pin_notice.clone()];
    }
    if app.filtering || !app.filter.is_empty() {
        lines = vec![format!("/ {}  Entrée épingle · Échap efface", app.filter)];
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
        Status::Exited => t.muted,
        Status::Failed => t.bad,
        Status::Unknown => t.ink,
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

/// `cpu 12.5%` est la ligne du dessus ; ici la répartition, coupée à 8 cœurs.
/// `shortcut: 8 cœurs affichés, le total est dans la ligne précédente ; barres par cœur en v1.5`.
fn fmt_cores(host: &Host) -> String {
    let shown: Vec<String> = host
        .cores
        .iter()
        .take(8)
        .map(|c| format!("{c:.0}"))
        .collect();
    let extra = host.cores.len().saturating_sub(8);
    if extra > 0 {
        format!("{} +{extra}", shown.join(" "))
    } else {
        shown.join(" ")
    }
}

fn fmt_pair(part: crate::host::Mem) -> String {
    format!("{}/{}", fmt_bytes(part.used), fmt_bytes(part.total))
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

    /// Panneau de logs ouvert : lignes lues, puis « chargement », puis la raison de l'échec.
    #[test]
    fn le_panneau_de_logs_affiche_lignes_chargement_et_raison() {
        let mut app = app_with_host();
        app.entities = vec![service("nginx.service", 1.0, 1024, Status::Running)];
        app.tab = Tab::Logs;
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

    /// Onglet Incidents : code de sortie et OOM dans la liste, avertissements du journal en bas.
    #[test]
    fn longlet_incidents_affiche_exit_oom_et_le_journal() {
        let mut app = app_with_host();
        let mut mort = service("api-legacy", 0.0, 0, Status::Exited);
        mort.exit = Some(crate::source::ExitInfo {
            code: Some(137),
            oom_killed: true,
            finished: None,
        });
        let mut ok = service("nginx.service", 1.0, 1024, Status::Running);
        ok.restarts = 0;
        ok.exit = None;
        app.entities = vec![mort.clone(), ok];
        app.tab = Tab::Incidents;
        app.warnings = vec![(
            "nginx.service".into(),
            "worker process exited with code 1".into(),
        )];

        let s = screen(&app, 110, 30);
        assert_eq!(app.rows().len(), 1, "{s}");
        assert!(s.contains("Exited 137 oom"), "{s}");
        assert!(s.contains("worker process exited with code 1"), "{s}");
        assert!(s.contains("journal (5 min)"), "{s}");
        assert!(!s.contains("api-legacy.service"), "{s}");
    }

    /// Graphe de la sélection : points braille U+2800, étiquettes cpu/ram.
    #[test]
    fn le_graphe_dessine_la_serie_de_la_selection() {
        let mut app = app_with_host();
        app.entities = vec![service("nginx.service", 42.0, 1024, Status::Running)];
        app.series.insert(
            "nginx.service".into(),
            (0..80)
                .map(|i| [i as f64, i as f64 * 1024.0, 0.0, 0.0])
                .collect(),
        );

        let s = screen(&app, 100, 24);
        assert!(s.contains("graphe nginx.service"), "{s}");
        assert!(s.contains("cpu"), "{s}");
        assert!(
            s.chars().any(|c| (0x2800..=0x28ff).contains(&(c as u32))),
            "au moins un point braille : {s}"
        );
    }

    /// Sélection sans série (premier tick) : le panneau reste, il ne panique pas.
    #[test]
    fn le_graphe_dune_selection_sans_serie_restera_affiche() {
        let mut app = app_with_host();
        app.entities = vec![service("nginx.service", 1.0, 1024, Status::Running)];
        let s = screen(&app, 100, 24);
        assert!(s.contains("graphe nginx.service"), "{s}");
        assert!(s.contains("série en cours"), "{s}");
    }

    /// Barres par cœur, couleur du dégradé : deux charges, deux couleurs.
    #[test]
    fn les_barres_par_coeur_utilisent_le_degrade() {
        let mut app = app_with_host();
        app.host.cores = vec![40.0, 100.0];
        let s = screen(&app, 100, 24);
        assert!(s.contains("cœurs"), "{s}");
        // Barres = glyphes de blocs U+2581..U+2588 (pleins et partiels).
        let bars: Vec<Color> = cells(&app, 100, 24)
            .into_iter()
            .filter(|(symbol, _)| {
                symbol
                    .chars()
                    .all(|c| (0x2581..=0x2588).contains(&(c as u32)))
            })
            .map(|(_, c)| c)
            .filter(|c| *c != Color::Reset)
            .collect();
        assert!(!bars.is_empty(), "aucune barre dessinée : {s}");
        let colors: std::collections::HashSet<Color> = bars.into_iter().collect();
        assert!(
            colors.len() >= 2,
            "dégradé, pas une couleur fixe : {colors:?} : {s}"
        );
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
            "cœurs 10 20 5 1",
        ] {
            assert!(screen.contains(expected), "{expected} : {screen}");
        }
    }

    #[test]
    fn header_sans_hote_ne_panique_pas() {
        let app = App::new();
        let screen = screen(&app, 60, 12);
        assert!(screen.contains("hôte inconnu"), "{screen}");
        assert!(screen.contains("cpu 0.0%"), "{screen}");
    }

    #[test]
    fn cœurs_coupes_a_huit() {
        let mut host = host();
        host.cores = (0..12).map(|i| i as f32).collect();
        let s = fmt_cores(&host);
        assert_eq!(s, "0 1 2 3 4 5 6 7 +4", "{s}");
    }

    #[test]
    fn listecolonnes_et_tri_affiche() {
        let mut app = App::new();
        app.entities = vec![
            service("b.service", 1.0, 1024, Status::Running),
            service("a.service", 9.0, 4096, Status::Failed),
        ];
        app.sort = crate::source::SortKey::Mem;
        // Ce que font `apply` et `cycle_sort` : la liste est triée avant d'être rendue.
        crate::source::sort_entities(&mut app.entities, app.sort);
        let screen = screen(&app, 90, 20);
        for expected in [
            "nom",
            "statut",
            "cpu",
            "ram",
            "uptime",
            "rst",
            "ram*",
            "a.service",
        ] {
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
            "Entrée détail",
            "s tri",
            "t thème",
            "r rafraîchir",
            "/ rechercher",
            "h accueil",
            "d désépingle",
        ] {
            assert!(screen.contains(key), "{key} : {screen}");
        }
    }

    #[test]
    fn entree_affiche_le_détail_de_la_selection() {
        let mut app = App::new();
        app.detail = true;
        let mut e = service("nginx.service", 0.0, 0, Status::Failed);
        e.labels = vec!["web".into()];
        e.exit = Some(crate::source::ExitInfo {
            code: Some(1),
            oom_killed: true,
            finished: Some("2026-11-28T09:41:02Z".into()),
        });
        app.entities = vec![e];
        let screen = screen(&app, 100, 24);
        for expected in [
            "nginx.service",
            "source systemd",
            "pids 3",
            "labels web",
            "code 1 · OOM",
            "2026-11-28T09:41:02Z",
        ] {
            assert!(screen.contains(expected), "{expected} : {screen}");
        }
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
            ..service(name, 7.5, 20_000_000, Status::Running)
        }
    }

    /// Accueil avec deux cartes épinglées : un service (sans compteur réseau) et un container.
    fn app_epingle(names: &[&str]) -> App {
        let mut app = App::new();
        app.home = true;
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
            "|_  _|",  // ascii art nginx
            "/  \\__", // ascii art grafana
            "cpu   7.5%",
            "net 5.8Ki/s",
            "io  2.9Ki/s",
            "pids 3",
            "grafana: serving http",
            "logs : j/k sur cette carte",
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
    fn laccueil_vide_indique_la_recherche() {
        let app = app_epingle(&[]);
        let screen = screen(&app, 100, 30);
        assert!(screen.contains("aucune carte épinglée"), "{screen}");
        assert!(screen.contains("rechercher"), "{screen}");
    }

    #[test]
    fn la_zone_de_recherche_liste_filtre_et_marque_les_epingles() {
        let mut app = app_epingle(&["grafana"]);
        app.picker = true;
        app.filtering = true;
        let zone = screen(&app, 100, 30);
        assert!(zone.contains("épingler sur l'accueil"), "{zone}");
        assert!(zone.contains("* grafana"), "{zone}");
        assert!(zone.contains("nginx.service"), "{zone}");
        assert!(zone.contains("épingle"), "{zone}");
        app.filter = "nginx".into();
        assert_eq!(app.picker_rows().len(), 1, "le filtre porte sur la zone");
        let filtered = screen(&app, 100, 30);
        assert!(filtered.contains("filtre nginx"), "{filtered}");
    }

    #[test]
    fn laccueil_rend_sur_un_ecran_etroit() {
        let app = app_epingle(&["nginx.service", "grafana", "un.autre.service"]);
        for (w, h) in [(60, 18), (80, 24), (200, 60)] {
            let s = screen(&app, w, h);
            assert!(s.contains("dashtop") || s.contains("hôte"), "{w}x{h}");
        }
    }
}
