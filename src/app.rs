//! État de l'application : dernier snapshot, cartes épinglées, sélection, filtre, tri, thème, historique.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::host::Host;
pub use crate::source::Snapshot;
use crate::source::{sort_entities, Entity, SourceStatus};
use crate::ui::theme::{self, Theme};

pub const SERIES_LEN: usize = 300;
/// Cartes épinglées sur l'écran d'accueil : au-delà, l'écran ne tient plus en 2 colonnes.
pub const PINS_MAX: usize = 8;

/// Plancher d'échelle d'un graphe, celui de btop pour les octets/s : 10 KiB/s, 10 % pour le CPU.
/// Sans plancher, une série proche de zéro s'auto-échelle sur son propre bruit.
fn graph_min_scale(slot: usize) -> f64 {
    if slot == 0 {
        10.0
    } else {
        10.0 * 1024.0
    }
}

/// Échelle d'un graphe, la hystérésis de btop (`graph_max` de `btop_collect.cpp`) : elle monte à 1,3
/// fois la moyenne après 5 points qui la dépasse, redescend à 3 fois la moyenne après 5 points sous un
/// dixième d'elle. Entre deux elle est figée : le graphe défile sans se remettre à l'échelle, et la
/// courbe occupe le panneau au lieu de végéter en bas.
#[derive(Debug, Default, Clone, Copy)]
pub struct GraphScale {
    /// Valeur qui remplit le graphe, 0 = pas encore d'échelle.
    pub max: f64,
    up: u8,
    down: u8,
}

impl GraphScale {
    fn update(&mut self, ring: &VecDeque<[f64; 4]>, slot: usize) {
        let min = graph_min_scale(slot);
        let v = ring.back().copied().unwrap_or([0.0; 4])[slot];
        if v > self.max {
            self.up = self.up.saturating_add(1);
            self.down = self.down.saturating_sub(1);
        } else if self.max > min && v < self.max / 10.0 {
            self.down = self.down.saturating_add(1);
            self.up = self.up.saturating_sub(1);
        }
        if self.up < 5 && self.down < 5 {
            return;
        }
        let n = 5usize.min(ring.len()).max(1);
        let avg = ring.iter().rev().take(n).map(|p| p[slot]).sum::<f64>() / n as f64;
        self.max = (avg * if self.up >= 5 { 1.3 } else { 3.0 }).max(min);
        self.up = 0;
        self.down = 0;
    }
}

#[derive(Debug, Clone)]
pub struct App {
    pub entities: Vec<Entity>,
    pub sources: Vec<(&'static str, SourceStatus)>,
    pub host: Host,
    /// État de la sonde journal : lignes 5 et 6 de la matrice de dégradation.
    pub logs: SourceStatus,
    pub theme: Theme,
    pub sort: crate::source::SortKey,
    pub selected: usize,
    pub running: bool,
    /// Filtre saisi par `/`, porté sur le nom (insensible à la casse).
    pub filter: String,
    /// Saisie de filtre en cours : les touches vont dans `filter`, plus dans les cartes.
    pub filtering: bool,
    /// Carte sélectionnée en grand (`Entrée`) : tout le corps, les autres cartes effacées, le header
    /// conserve. Les logs y tiennent la place du bas.
    pub detail: bool,
    /// Aide clavier affichée (`?`).
    pub help: bool,
    /// Unité dont la zone de logs est lue (`journalctl`, une seule à la fois).
    pub logs_open: Option<String>,
    /// Lignes lues : vides pendant le chargement.
    pub log_lines: Vec<String>,
    /// Raison affichée quand la lecture échoue : jamais un panic, jamais une liste vide muette.
    pub log_error: Option<String>,
    /// Première ligne rendue dans la carte agrandie (`j`/`k`, `g`/`G`, `n`/`N`).
    pub log_scroll: usize,
    /// Recherche tapée dans les logs de la carte agrandie (`/`).
    pub log_query: String,
    /// Saisie de la recherche de logs en cours : les touches vont dans `log_query`.
    pub log_search: bool,
    /// Dernières lignes lues par unité, gardées entre deux sélections : les cartes non
    /// sélectionnées affichent ce qu'elles ont déjà eu, jamais du vide muet.
    pub card_logs: HashMap<String, Vec<String>>,
    /// Raison d'une lecture ratée, par carte : la carte l'écrit au lieu d'inviter à l'ouvrir.
    pub card_log_errors: HashMap<String, String>,
    /// Série par entité : [cpu %, octets RAM, réseau octets/s, écriture disque octets/s], anneau
    /// de `SERIES_LEN` points : ce que dessinent le graphe de la sélection et les cartes épinglées.
    pub series: HashMap<String, VecDeque<[f64; 4]>>,
    /// Échelle des graphes par entité, indexée par le créneau de la série (CPU, RAM, réseau,
    /// écriture) : la hystérésis de btop, voir `GraphScale`. Elle ne change pas à chaque tick, le
    /// graphe ne se remet pas à l'échelle en défilant.
    pub graph_scale: HashMap<String, [GraphScale; 4]>,
    /// Compteurs cumulatifs (réseau, écriture) du dernier échantillon : les octets/s en sont la delta.
    pub counters: HashMap<String, (u64, u64)>,
    /// Écart entre deux échantillons : la base de temps des octets/s.
    pub since: Option<std::time::Instant>,
    /// Entités épinglées, dans l'ordre d'épinglage (`/` puis `Entrée`). Seule vue de l'application.
    /// L'ordre est sauvegardé dans `layout.toml` : c'est celui que l'ouverture suivante retrouve.
    pub pinned: Vec<String>,
    /// Un épinglage vient de changer la disposition : le loop l'écrit dans `layout.toml`.
    pub layout_dirty: bool,
    /// Zone de recherche ouverte (`/`).
    pub picker: bool,
    /// Refus d'épinglage affiché à l'écran : « 8 cartes maximum », jamais un épinglage muet.
    pub pin_notice: String,
    /// `t` vient d'être pressé : le sélecteur affiche les thèmes disponibles.
    pub theme_notice: bool,
    /// Glyphes Nerd Font dans l'en-tête (config `icons`), repli ASCII par défaut.
    pub icons: bool,
    /// (cpu % total, octets de RAM utilisés) de l'échantillon courant.
    pub history: VecDeque<(f64, u64)>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self {
            entities: Vec::new(),
            sources: Vec::new(),
            host: Host::default(),
            logs: SourceStatus::Ready,
            theme: Theme::default(),
            sort: crate::source::SortKey::Cpu,
            selected: 0,
            running: true,
            filter: String::new(),
            filtering: false,
            detail: false,
            help: false,
            logs_open: None,
            log_lines: Vec::new(),
            log_error: None,
            log_scroll: 0,
            log_query: String::new(),
            log_search: false,
            card_logs: HashMap::new(),
            card_log_errors: HashMap::new(),
            series: HashMap::new(),
            graph_scale: HashMap::new(),
            counters: HashMap::new(),
            since: None,
            pinned: Vec::new(),
            layout_dirty: false,
            picker: false,
            pin_notice: String::new(),
            theme_notice: false,
            icons: false,
            history: VecDeque::with_capacity(SERIES_LEN),
        }
    }

    /// App de la boucle réelle : thème et tri de la config, sonde journal déjà rendue, cartes
    /// épinglées retrouvées dans `layout.toml` (`l` les y écrit) : `/` ouvre la recherche.
    pub fn start(cfg: &crate::Config, logs: SourceStatus) -> Self {
        Self {
            theme: theme::resolve(&cfg.theme, &cfg.themes),
            sort: cfg.sort,
            icons: cfg.icons,
            logs,
            pinned: crate::layout::load_pins(),
            ..Self::new()
        }
    }

    pub fn apply(&mut self, snap: Snapshot) {
        self.entities = snap.entities;
        self.sources = snap.sources;
        self.host = snap.host;
        // Le tri d'affichage est celui de l'écran (`s`), pas celui du collecteur.
        sort_entities(&mut self.entities, self.sort);
        let totals = self.totals();
        if self.history.len() == SERIES_LEN {
            self.history.pop_front();
        }
        self.history.push_back(totals);
        // Base de temps des octets/s : l'écart entre deux échantillons, borné pour le premier tick.
        let dt = self
            .since
            .map(|t| snap.taken.duration_since(t).as_secs_f64())
            .unwrap_or(0.0)
            .max(0.05);
        self.since = Some(snap.taken);
        self.push_series(dt);
        self.clamp();
        self.sync_logs();
    }

    /// Anneau CPU/RAM/réseau/écriture par entité, ce que dessinent le graphe et les cartes.
    /// Les octets/s viennent des compteurs cumulatifs de la source, sur l'écart entre deux
    /// échantillons ; une source sans compteur donne 0, jamais une valeur inventée.
    /// `shortcut: seules les entités collectées (borne `limit`) ont une série ; 40 entités =
    /// ~400 ko. À borner par nom si le `limit` devient inutilement grand`.
    fn push_series(&mut self, dt: f64) {
        for e in &self.entities {
            let prev = self.counters.get(&e.name).copied();
            let net = e.net_bytes.unwrap_or(0);
            let write = e.write_bytes.unwrap_or(0);
            let (net_rate, write_rate) = match prev {
                Some((p_net, p_write)) => (
                    net.saturating_sub(p_net) as f64 / dt,
                    write.saturating_sub(p_write) as f64 / dt,
                ),
                // Premier échantillon de l'entité : le taux n'existe pas encore.
                None => (0.0, 0.0),
            };
            self.counters.insert(e.name.clone(), (net, write));
            let ring = self.series.entry(e.name.clone()).or_default();
            if ring.len() == SERIES_LEN {
                ring.pop_front();
            }
            ring.push_back([e.cpu_pct, e.mem_bytes as f64, net_rate, write_rate]);
            let scales = self.graph_scale.entry(e.name.clone()).or_default();
            for slot in [0, 2, 3] {
                scales[slot].update(ring, slot);
            }
        }
        // Les entités supprimées ne laissent pas traîner 300 points.
        if self.series.len() > self.entities.len() + 128 {
            let live: HashSet<&str> = self.entities.iter().map(|e| e.name.as_str()).collect();
            self.series.retain(|name, _| live.contains(name.as_str()));
            self.counters.retain(|name, _| live.contains(name.as_str()));
            self.graph_scale
                .retain(|name, _| live.contains(name.as_str()));
        }
    }

    /// Échelle du graphe d'une série, 0 = pas encore d'échelle : le graphe prend alors le pic de la
    /// série, le temps que l'hystérésis s'installe (5 ticks).
    pub fn graph_scale(&self, name: &str, slot: usize) -> f64 {
        self.graph_scale
            .get(name)
            .map(|s| s[slot].max)
            .unwrap_or(0.0)
    }

    /// Cartes affichées : les entités épinglées, dans l'ordre d'épinglage. Une entité épinglée qui
    /// a disparu de la collecte disparaît de l'écran, son épinglage revient si elle revient.
    pub fn rows(&self) -> Vec<usize> {
        self.pinned
            .iter()
            .filter_map(|name| self.entities.iter().position(|e| &e.name == name))
            .collect()
    }

    /// Lignes de la zone de recherche : tous les services et containers actifs, filtre compris.
    pub fn picker_rows(&self) -> Vec<usize> {
        let needle = self.filter.to_lowercase();
        self.entities
            .iter()
            .enumerate()
            .filter(|(_, e)| needle.is_empty() || e.name.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn picker_current(&self) -> Option<&Entity> {
        self.picker_rows()
            .into_iter()
            .nth(self.selected)
            .map(|i| &self.entities[i])
    }

    /// `Entrée` dans la zone de recherche : épingle ou désépingle la ligne courante.
    pub fn toggle_pin(&mut self) {
        let Some(name) = self.picker_current().map(|e| e.name.clone()) else {
            return;
        };
        match self.pinned.iter().position(|p| *p == name) {
            Some(i) => {
                self.pinned.remove(i);
            }
            None if self.pinned.len() < PINS_MAX => {
                self.pinned.push(name);
            }
            // Au-delà de la borne, un épinglage de plus ne fait pas déborder l'écran : il est refusé.
            None => self.pin_notice = format!("{name} : {PINS_MAX} cartes maximum"),
        }
        self.layout_dirty = true;
        self.sync_logs();
    }
    /// `d` : accueil vide. La disposition vide est écrite à son tour : l'ouverture suivante repart vide.
    pub fn clear_pins(&mut self) {
        self.pinned.clear();
        self.selected = 0;
        self.pin_notice.clear();
        self.layout_dirty = true;
        self.sync_logs();
    }

    /// Déplacement dans la zone de recherche (la sélection est partagée avec les cartes).
    pub fn move_picker(&mut self, delta: isize) {
        let len = self.picker_rows().len() as isize;
        if len == 0 {
            self.selected = 0;
            return;
        }
        self.selected = (self.selected as isize + delta).clamp(0, len - 1) as usize;
    }

    pub fn jump_picker(&mut self, top: bool) {
        self.selected = if top {
            0
        } else {
            self.picker_rows().len().saturating_sub(1)
        };
    }

    pub fn current(&self) -> Option<&Entity> {
        self.rows()
            .into_iter()
            .nth(self.selected)
            .map(|i| &self.entities[i])
    }

    /// Changement de carte : `delta` cartes dans l'ordre d'épinglage. La grille a deux colonnes,
    /// `j`/`k` donnent donc un pas de 2 (rangée), `h`/`l` un pas de 1 (colonne).
    pub fn move_selection(&mut self, delta: isize) {
        let len = self.rows().len() as isize;
        if len == 0 {
            self.selected = 0;
            return;
        }
        let next = (self.selected as isize + delta).clamp(0, len - 1);
        self.selected = next as usize;
        self.sync_logs();
    }

    pub fn jump(&mut self, top: bool) {
        self.selected = if top {
            0
        } else {
            self.rows().len().saturating_sub(1)
        };
        self.sync_logs();
    }

    /// Résultat de la lecture : la carte le garde, qu'elle soit ouverte ou non — c'est ce qui
    /// peuple toute la grille à l'ouverture. Seule la carte ouverte a ses lignes vivantes.
    pub fn set_logs(&mut self, unit: &str, out: Result<Vec<String>, String>) {
        let open = self.logs_open.as_deref() == Some(unit);
        match out {
            Ok(lines) => {
                self.card_logs.insert(unit.to_string(), lines.clone());
                self.card_log_errors.remove(unit);
                if !open {
                    return;
                }
                self.log_lines = lines;
                self.log_error = None;
                // Un flux plus court que la position courante ne laisse pas une fenêtre vide.
                self.log_scroll = self.log_scroll.min(self.log_lines.len().saturating_sub(1));
            }
            Err(reason) if open => self.log_error = Some(reason),
            Err(reason) => {
                self.card_log_errors.insert(unit.to_string(), reason);
            }
        }
    }

    /// La zone de logs lit la carte sélectionnée, sans touche de plus. La lecture est lancée par
    /// la boucle sur `logs_open`, jamais ici.
    fn sync_logs(&mut self) {
        let unit = self.current().map(|e| e.unit.clone());
        if self.logs_open != unit {
            self.logs_open = unit.clone();
            // Ce que la carte a déjà lu sert en attendant la lecture fraîche.
            let cached = unit
                .as_deref()
                .and_then(|u| self.card_logs.get(u))
                .cloned()
                .unwrap_or_default();
            self.log_lines = cached;
            self.log_error = None;
            self.log_scroll = 0;
        }
    }

    /// Indices des lignes lues qui portent la recherche (insensible à la casse).
    pub fn log_matches(&self) -> Vec<usize> {
        let needle = self.log_query.to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        self.log_lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }

    /// `Entrée` : la carte sélectionnée en grand, les autres effacées, le header conservé.
    /// L'ouverture se place en bas du flux, là où le journal s'écrit.
    pub fn toggle_detail(&mut self) {
        self.detail = !self.detail;
        if self.detail {
            self.log_scroll = self.log_lines.len().saturating_sub(1);
        }
    }

    /// `j`/`k` dans la carte agrandie : une ligne de plus, une ligne de moins.
    pub fn scroll_logs(&mut self, delta: isize) {
        let max = self.log_lines.len().saturating_sub(1) as isize;
        self.log_scroll = (self.log_scroll as isize + delta).clamp(0, max) as usize;
    }

    /// `g`/`G` dans la carte agrandie : haut / bas du flux lu.
    pub fn jump_logs(&mut self, bottom: bool) {
        self.log_scroll = if bottom {
            self.log_lines.len().saturating_sub(1)
        } else {
            0
        };
    }

    /// `n`/`N` : ligne suivante / précédente qui porte la recherche. Sans correspondance, le
    /// défilement ne bouge pas : c'est le panneau qui le dit.
    pub fn jump_log_match(&mut self, forward: bool) {
        let hits = self.log_matches();
        let next = if forward {
            hits.iter().find(|&&i| i > self.log_scroll)
        } else {
            hits.iter().rev().find(|&&i| i < self.log_scroll)
        };
        if let Some(&i) = next {
            self.log_scroll = i;
        }
    }

    /// `s` : trie suivant, appliqué immédiatement à la liste affichée.
    pub fn cycle_sort(&mut self) {
        use crate::source::SortKey::*;
        self.sort = match self.sort {
            Cpu => Mem,
            Mem => Name,
            Name => Uptime,
            Uptime => Status,
            Status => Restarts,
            Restarts => Cpu,
        };
        sort_entities(&mut self.entities, self.sort);
        self.clamp();
    }

    /// `t` : thème suivant, sélecteur affiché tant que `t` est pressé.
    pub fn cycle_theme(&mut self) {
        self.theme = theme::cycle(self.theme.name);
        self.theme_notice = true;
    }

    pub fn push_filter(&mut self, c: char) {
        self.filter.push(c);
        self.selected = 0;
        self.clamp();
    }

    pub fn pop_filter(&mut self) {
        self.filter.pop();
        self.selected = 0;
        self.clamp();
    }

    pub fn clear_filter(&mut self) {
        self.filter.clear();
        self.selected = 0;
    }

    pub fn totals(&self) -> (f64, u64) {
        self.entities.iter().fold((0.0, 0u64), |(cpu, mem), e| {
            (cpu + e.cpu_pct, mem + e.mem_bytes)
        })
    }

    fn clamp(&mut self) {
        let len = if self.picker {
            self.picker_rows().len()
        } else {
            self.rows().len()
        };
        if self.selected >= len {
            self.selected = len.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{Entity, Kind, SourceStatus, Status};
    use std::time::Instant;

    fn entity(kind: Kind, name: &str, status: Status) -> Entity {
        Entity {
            kind,
            unit: name.into(),
            name: name.into(),
            status,
            cpu_pct: 1.0,
            cpu_usage_usec: 0,
            mem_bytes: 1024,
            net_bytes: None,
            write_bytes: None,
            uptime: None,
            restarts: 0,
            exit: None,
            pids: 1,
            labels: vec![],
            source: "test",
        }
    }

    fn snap(entities: Vec<Entity>) -> Snapshot {
        Snapshot {
            taken: Instant::now(),
            entities,
            sources: vec![("systemd", SourceStatus::Ready)],
            ..Default::default()
        }
    }

    /// Épinglage direct, ce que `toggle_pin` et `clear_pins` font : la zone de logs suit.
    fn pin(app: &mut App, names: &[&str]) {
        app.pinned = names.iter().map(|n| (*n).to_string()).collect();
        app.selected = 0;
        app.sync_logs();
    }

    #[test]
    fn une_lecture_hors_selection_peuple_sa_carte() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "a", Status::Running),
            entity(Kind::Container, "b", Status::Running),
        ]));
        pin(&mut app, &["a", "b"]);
        assert_eq!(app.logs_open.as_deref(), Some("a"));
        // Le pool d'arrière-plan lit « b » pendant que la grille est sur « a ».
        app.set_logs("b", Ok(vec!["ligne b".into()]));
        app.set_logs("b", Err("sources listées dans la config : aucune".into()));
        assert_eq!(app.card_logs.get("b").unwrap(), &["ligne b"]);
        assert_eq!(
            app.card_log_errors.get("b").unwrap(),
            "sources listées dans la config : aucune"
        );
        assert!(app.log_lines.is_empty(), "le panneau ouvert ne change pas");
        // Passer sur « b » affiche ce qui est déjà lu, sans attendre la lecture fraîche.
        app.move_selection(1);
        assert_eq!(app.log_lines, ["ligne b"]);
        assert!(app.log_error.is_none());
    }

    #[test]
    fn selection_reste_sur_la_carte_quand_une_carte_part() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "a", Status::Running),
            entity(Kind::Service, "b", Status::Running),
            entity(Kind::Service, "c", Status::Running),
        ]));
        app.pinned = vec!["a".into(), "b".into(), "c".into()];
        app.move_selection(2);
        assert_eq!(app.selected, 2);
        app.apply(snap(vec![entity(Kind::Service, "a", Status::Running)]));
        assert_eq!(app.selected, 0);
        assert!(app.current().is_some());
    }

    #[test]
    fn selection_sur_liste_vide_ne_panique_pas() {
        let mut app = App::new();
        app.apply(snap(vec![]));
        app.move_selection(1);
        app.move_selection(-3);
        assert_eq!(app.selected, 0);
        assert!(app.current().is_none());
    }

    #[test]
    fn historique_plafonne_a_la_taille_de_lanneau() {
        let mut app = App::new();
        for _ in 0..(SERIES_LEN + 20) {
            app.apply(snap(vec![entity(Kind::Service, "a", Status::Running)]));
        }
        assert_eq!(app.history.len(), SERIES_LEN);
        assert_eq!(app.totals(), (1.0, 1024));
    }

    fn net(bytes: u64) -> Entity {
        let mut e = entity(Kind::Service, "a", Status::Running);
        e.net_bytes = Some(bytes);
        e
    }

    /// L'échelle d'un graphe octets/s suit l'hystérésis de btop : installée, elle est figée à
    /// taux constant, et un pic ne la remonte qu'après 5 dépassements — le graphe défile sans
    /// se remettre à l'échelle.
    #[test]
    fn lechelle_dun_graphe_ne_bouge_pas_a_chaque_tick() {
        let mut app = App::new();
        let mut bytes = 0u64;
        for _ in 0..10 {
            bytes += 1 << 15;
            app.apply(snap(vec![net(bytes)]));
        }
        let scale = app.graph_scale("a", 2);
        assert!(scale >= graph_min_scale(2), "échelle installée : {scale}");
        for _ in 0..10 {
            bytes += 1 << 15;
            app.apply(snap(vec![net(bytes)]));
            assert_eq!(
                app.graph_scale("a", 2),
                scale,
                "échelle figée à taux constant"
            );
        }

        bytes += 1 << 20;
        app.apply(snap(vec![net(bytes)]));
        assert_eq!(
            app.graph_scale("a", 2),
            scale,
            "un dépassement isolé ne remet rien à l'échelle"
        );
        for _ in 0..4 {
            bytes += 1 << 20;
            app.apply(snap(vec![net(bytes)]));
        }
        assert!(
            app.graph_scale("a", 2) > scale,
            "5 dépassements : l'échelle suit le pic"
        );
        // CPU à 1 % constant : l'échelle s'installe au plancher de 10 %, la courbe reste visible.
        assert_eq!(app.graph_scale("a", 0), 10.0, "le cpu s'auto-échelle");
    }

    /// Le graphe dessine la série de l'entité : anneau borné, et purge des entités parties.
    #[test]
    fn la_serie_par_entite_est_bornee_et_purgee() {
        let mut app = App::new();
        for _ in 0..(SERIES_LEN + 20) {
            app.apply(snap(vec![entity(Kind::Service, "a", Status::Running)]));
        }
        let ring = app.series.get("a").expect("série de a");
        assert_eq!(ring.len(), SERIES_LEN);
        assert_eq!(ring.back(), Some(&[1.0, 1024.0, 0.0, 0.0]));

        // 130 entités successives : le seuil de purge déclenche, `a` n'est plus collectée.
        for i in 0..130 {
            app.apply(snap(vec![entity(
                Kind::Service,
                &format!("e{i}"),
                Status::Running,
            )]));
        }
        assert!(
            !app.series.contains_key("a"),
            "l'entité supprimée perd sa série"
        );
        assert!(app.series.contains_key("e129"));
    }

    #[test]
    fn t_allume_le_selecteur_de_theme() {
        let mut app = App::new();
        app.cycle_theme();
        assert!(app.theme_notice, "le sélecteur s'affiche avec t");
        assert_eq!(app.theme.name, theme::NAMES[1]);
    }

    #[test]
    fn g_et_g_vont_en_haut_et_en_bas() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "a", Status::Running),
            entity(Kind::Service, "b", Status::Running),
            entity(Kind::Service, "c", Status::Running),
        ]));
        app.pinned = vec!["a".into(), "b".into(), "c".into()];
        app.jump(false);
        assert_eq!(app.selected, 2);
        assert_eq!(app.current().unwrap().name, "c");
        app.jump(true);
        assert_eq!(app.selected, 0);
        app.jump(false);
        app.apply(snap(vec![]));
        app.jump(false);
        assert_eq!(app.selected, 0);
    }

    #[test]
    fn le_tri_s_applique_a_lordre_de_la_recherche() {
        let mut app = App::new();
        app.apply(snap(vec![entity(Kind::Service, "aaa", Status::Running), {
            let mut e = entity(Kind::Service, "zzz", Status::Running);
            e.cpu_pct = 9.0;
            e
        }]));
        assert_eq!(
            app.picker_current().unwrap().name,
            "zzz",
            "tri par CPU par défaut"
        );
        app.cycle_sort();
        assert_eq!(app.sort, crate::source::SortKey::Mem);
        app.cycle_sort();
        assert_eq!(app.sort, crate::source::SortKey::Name);
        assert_eq!(app.picker_current().unwrap().name, "aaa");
        // Le cycle complet revient à son point de départ.
        for _ in 0..4 {
            app.cycle_sort();
        }
        assert_eq!(app.sort, crate::source::SortKey::Cpu);
    }

    #[test]
    fn le_filtre_ne_garde_que_les_noms_qui_correspondent() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "nginx.service", Status::Running),
            entity(Kind::Service, "docker.sock", Status::Running),
        ]));
        app.filtering = true;
        for c in "NGIN".chars() {
            app.push_filter(c);
        }
        assert_eq!(app.picker_rows().len(), 1, "filtre insensible à la casse");
        assert_eq!(app.picker_current().unwrap().name, "nginx.service");
        for _ in 0..4 {
            app.pop_filter();
        }
        assert_eq!(
            app.picker_rows().len(),
            2,
            "filtre vide = toutes les entités"
        );
        app.push_filter('x');
        app.clear_filter();
        assert!(app.filter.is_empty());
    }

    #[test]
    fn le_filtre_ne_laisse_rien_sur_la_recherche() {
        let mut app = App::new();
        app.apply(snap(vec![entity(Kind::Service, "nginx", Status::Running)]));
        app.push_filter('z');
        assert!(app.picker_rows().is_empty());
        assert_eq!(app.selected, 0);
        assert!(app.picker_current().is_none());
    }

    /// La zone de logs suit la carte sélectionnée ; une carte qui part la referme (`logs_open` à
    /// `None`), et la boucle tue le subprocess de lecture à ce moment-là.
    #[test]
    fn les_logs_suivent_la_carte_selectionnee() {
        let mut app = App::new();
        app.apply(snap(vec![entity(
            Kind::Service,
            "nginx.service",
            Status::Running,
        )]));
        pin(&mut app, &["nginx.service"]);
        assert_eq!(app.logs_open.as_deref(), Some("nginx.service"));
        assert!(app.log_lines.is_empty(), "zone ouverte = chargement");

        app.set_logs(
            "nginx.service",
            Ok(vec!["10:00 boot".into(), "10:01 ok".into()]),
        );
        assert_eq!(app.log_lines.len(), 2);

        // La carte est désépinglée : un résultat qui arrive après est jeté.
        app.clear_pins();
        assert_eq!(app.logs_open, None);
        app.set_logs("nginx.service", Ok(vec!["oublié".into()]));
        assert!(app.log_lines.is_empty());

        // L'échec s'affiche : la zone n'est jamais une surface muette.
        pin(&mut app, &["nginx.service"]);
        app.set_logs(
            "nginx.service",
            Err("journalctl : absent sur cet hôte".into()),
        );
        assert_eq!(
            app.log_error.as_deref(),
            Some("journalctl : absent sur cet hôte")
        );
    }

    #[test]
    fn le_theme_tourne_par_t() {
        let mut app = App::new();
        let start = app.theme.name;
        app.cycle_theme();
        assert_ne!(app.theme.name, start);
        for _ in 0..theme::NAMES.len() - 1 {
            app.cycle_theme();
        }
        assert_eq!(app.theme.name, start);
    }

    #[test]
    fn app_start_repren_les_reglages_de_la_config() {
        let cfg = crate::Config {
            theme: "nord".into(),
            sort: crate::source::SortKey::Mem,
            ..Default::default()
        };
        let app = App::start(&cfg, SourceStatus::Unavailable("absent".into()));
        assert_eq!(app.theme.name, "nord");
        assert_eq!(app.sort, crate::source::SortKey::Mem);
        assert_eq!(app.logs.message(), "absent");
    }

    #[test]
    fn lepingle_marque_la_disposition_a_ecrire() {
        // Le fichier ne s'écrit que dans le loop, sur ce drapeau : les tests ne touchent pas l'état réel.
        let mut app = App::new();
        app.apply(snap(vec![entity(Kind::Service, "nginx", Status::Running)]));
        assert!(!app.layout_dirty);
        app.toggle_pin();
        assert!(app.layout_dirty);
        app.clear_pins();
        assert!(app.layout_dirty);
    }

    #[test]
    fn lepingle_ajoute_retire_et_refuse_au_dela_de_la_borne() {
        let mut app = App::new();
        app.apply(snap(
            (0..12)
                .map(|i| entity(Kind::Service, &format!("s{i}"), Status::Running))
                .collect(),
        ));
        for _ in 0..12 {
            app.toggle_pin();
            app.move_picker(1);
        }
        assert_eq!(app.pinned.len(), PINS_MAX);
        assert!(
            app.pin_notice.contains("cartes maximum"),
            "{}",
            app.pin_notice
        );
        // Le 9e épinglage refusé, le 1er désépinglé libère une place.
        app.toggle_pin();
        app.pinned.remove(0);
        app.selected = 11;
        app.toggle_pin();
        assert_eq!(app.pinned.len(), PINS_MAX);
    }

    #[test]
    fn les_cartes_sont_affichees_dans_lordre_d_epinglage() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "a", Status::Running),
            entity(Kind::Service, "b", Status::Running),
            entity(Kind::Service, "c", Status::Running),
        ]));
        app.pinned = vec!["c".into(), "a".into()];
        assert_eq!(
            app.rows()
                .iter()
                .map(|&i| app.entities[i].name.clone())
                .collect::<Vec<String>>(),
            ["c", "a"]
        );
        // Une entité épinglée qui disparaît de la collecte laisse sa carte partir, sans panic.
        app.apply(snap(vec![entity(Kind::Service, "a", Status::Running)]));
        assert_eq!(app.pinned, ["c", "a"]);
        assert_eq!(app.rows().len(), 1);
    }

    #[test]
    fn la_recherche_liste_toutes_les_entites_actives() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "nginx.service", Status::Running),
            entity(Kind::Container, "grafana", Status::Running),
            entity(Kind::Container, "mort", Status::Exited),
        ]));
        // La recherche liste services et containers, tous les statuts.
        assert_eq!(app.picker_rows().len(), 3);
        app.filter = "graf".into();
        assert_eq!(app.picker_current().unwrap().name, "grafana");
    }

    #[test]
    fn la_carte_selectionnee_est_lue() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "a", Status::Running),
            entity(Kind::Container, "b", Status::Running),
        ]));
        pin(&mut app, &["b", "a"]);
        assert_eq!(app.logs_open.as_deref(), Some("b"));
        app.move_selection(1);
        assert_eq!(app.logs_open.as_deref(), Some("a"));
        // Les lignes lues restent disponibles pour la carte qui n'est plus sélectionnée.
        app.set_logs("a", Ok(vec!["ligne a".into()]));
        app.move_selection(0);
        assert_eq!(app.card_logs.get("a").unwrap(), &["ligne a"]);
    }

    #[test]
    fn d_vide_l_ecran_et_referme_la_zone_de_logs() {
        let mut app = App::new();
        app.apply(snap(vec![entity(Kind::Service, "a", Status::Running)]));
        pin(&mut app, &["a"]);
        assert_eq!(app.logs_open.as_deref(), Some("a"));
        app.clear_pins();
        assert!(app.pinned.is_empty() && app.rows().is_empty());
        assert_eq!(app.logs_open, None);
    }

    /// Carte agrandie : le défilement reste dans le flux, la recherche se suit ligne à ligne.
    #[test]
    fn les_logs_se_parcourent_et_se_cherchent() {
        let mut app = App::new();
        app.logs_open = Some("a".into());
        app.set_logs(
            "a",
            Ok(vec![
                "démarrage".into(),
                "ERR une".into(),
                "point".into(),
                "err deux".into(),
            ]),
        );
        app.jump_logs(true);
        assert_eq!(app.log_scroll, 3, "G en bas du flux");
        app.jump_logs(false);
        assert_eq!(app.log_scroll, 0, "g en haut du flux");
        app.scroll_logs(-1);
        assert_eq!(app.log_scroll, 0, "jamais avant la première ligne");
        app.log_query = "err".into();
        assert_eq!(app.log_matches(), vec![1, 3], "insensible à la casse");
        app.jump_log_match(true);
        assert_eq!(app.log_scroll, 1);
        app.jump_log_match(true);
        assert_eq!(app.log_scroll, 3, "n : correspondance suivante");
        app.jump_log_match(false);
        assert_eq!(app.log_scroll, 1, "N : correspondance précédente");
        app.log_query = "absent".into();
        app.jump_log_match(true);
        assert_eq!(app.log_scroll, 1, "aucune correspondance : rien ne bouge");
    }

    /// `Entrée` ouvre la carte en grand posée en bas du flux, et la referme sans rien effacer.
    #[test]
    fn entree_ouvre_la_carte_en_grand_en_bas_du_flux() {
        let mut app = App::new();
        app.logs_open = Some("a".into());
        app.set_logs("a", Ok(vec!["une".into(), "deux".into()]));
        app.toggle_detail();
        assert!(app.detail);
        assert_eq!(
            app.log_scroll, 1,
            "l ouverture se place là où le journal s écrit"
        );
        app.toggle_detail();
        assert!(!app.detail);
        assert_eq!(app.log_lines.len(), 2, "les lignes restent lues");
    }

    /// Un flux plus court que la position courante ne laisse pas la fenêtre de logs vide.
    #[test]
    fn le_defilement_suivant_la_longueur_du_flux_lu() {
        let mut app = App::new();
        app.logs_open = Some("a".into());
        app.set_logs("a", Ok((0..100).map(|i| format!("ligne {i}")).collect()));
        app.jump_logs(true);
        assert_eq!(app.log_scroll, 99);
        app.set_logs("a", Ok(vec!["une".into()]));
        assert_eq!(app.log_scroll, 0);
    }
}
