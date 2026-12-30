//! État de l'application : dernier snapshot, cartes épinglées, sélection, filtre, tri, thème, historique.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::host::Host;
pub use crate::source::Snapshot;
use crate::source::{sort_entities, Entity, Kind, SourceStatus};
use crate::ui::theme::{self, Theme};

pub const SERIES_LEN: usize = 300;

#[derive(Debug)]
pub struct App {
    pub entities: Vec<Entity>,
    pub sources: Vec<(&'static str, SourceStatus)>,
    pub host: Host,
    /// État de la sonde journal : lignes 5 et 6 de la matrice de dégradation.
    pub logs: SourceStatus,
    pub theme: Theme,
    pub sort: crate::source::SortKey,
    pub selected: usize,
    /// Colonnes et rangées de la grille, tels que le rendu les a posés : les cartes se posent en
    /// colonne, donc `h`/`l` sautent `card_grid.1` cartes. Le rendu seul connaît la zone des cartes,
    /// les touches viennent après.
    pub card_grid: std::cell::Cell<(usize, usize)>,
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
    /// Compteurs cumulatifs (réseau, écriture) du dernier échantillon : les octets/s en sont la delta.
    pub counters: HashMap<String, (u64, u64)>,
    /// Écart entre deux échantillons : la base de temps des octets/s.
    pub since: Option<std::time::Instant>,
    /// Entités épinglées, dans l'ordre d'épinglage (`/` puis `Entrée`). Les nouvelles entrées
    /// sont des clés stables `source:unité`; les layouts anciens sont migrés à la collecte.
    /// L'ordre est sauvegardé dans `layout.toml` : c'est celui que l'ouverture suivante retrouve.
    pub pinned: Vec<String>,
    /// Un épinglage vient de changer la disposition : le loop l'écrit dans `layout.toml`.
    pub layout_dirty: bool,
    /// Zone de recherche ouverte (`/`).
    pub picker: bool,
    /// Ordre gelé des lignes de la zone de recherche, pris des entités à l'ouverture (`/`) : les
    /// unités, dans l'ordre du tri de ce moment-là. La collecte suivante change les valeurs, pas les
    /// lignes sous le curseur.
    pub picker_units: Vec<String>,
    /// `t` vient d'être pressé : le sélecteur affiche les thèmes disponibles.
    pub theme_notice: bool,
    /// Glyphes Nerd Font dans l'en-tête (config `icons`), repli ASCII par défaut.
    pub icons: bool,
}

/// `App::new` pose `running = true` : le `Default` dérivé ne le donnerait pas.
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
            card_grid: std::cell::Cell::new((1, 1)),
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
            counters: HashMap::new(),
            since: None,
            pinned: Vec::new(),
            layout_dirty: false,
            picker: false,
            picker_units: Vec::new(),
            theme_notice: false,
            icons: false,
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
        self.migrate_pins();
        // Base de temps des octets/s : l'écart entre deux échantillons, borné pour le premier tick.
        let dt = self
            .since
            .map(|t| snap.taken.duration_since(t).as_secs_f64())
            .unwrap_or(0.05);
        self.since = Some(snap.taken);
        self.push_series(dt);
        self.clamp();
        self.sync_logs();
    }

    /// Anneau CPU/RAM/réseau/écriture par entité, indexé sur `unit` (unique : un service et un
    /// container peuvent porter le même nom affiché).
    /// Les octets/s viennent des compteurs cumulatifs de la source, sur l'écart entre deux
    /// échantillons ; une source sans compteur donne 0, jamais une valeur inventée.
    /// `shortcut: seules les entités collectées (borne `limit`) ont une série ; 40 entités =
    /// ~400 ko. À borner par nom si le `limit` devient inutilement grand`.
    fn push_series(&mut self, dt: f64) {
        for e in &self.entities {
            let prev = self.counters.get(&e.unit).copied();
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
            self.counters.insert(e.unit.clone(), (net, write));
            let ring = self.series.entry(e.unit.clone()).or_default();
            if ring.len() == SERIES_LEN {
                ring.pop_front();
            }
            ring.push_back([e.cpu_pct, e.mem_bytes as f64, net_rate, write_rate]);
        }
        // Les entités supprimées ne laissent pas traîner 300 points.
        if self.series.len() > self.entities.len() + 128 {
            let live: HashSet<&str> = self.entities.iter().map(|e| e.unit.as_str()).collect();
            self.series.retain(|unit, _| live.contains(unit.as_str()));
            self.counters.retain(|unit, _| live.contains(unit.as_str()));
            self.card_logs
                .retain(|unit, _| live.contains(unit.as_str()));
            self.card_log_errors
                .retain(|unit, _| live.contains(unit.as_str()));
        }
    }

    /// Positions des entités par clé, une seule fois par appel : `rows` et `picker_rows` tournent
    /// plusieurs fois par rendu, sur des milliers d'entités et de cartes épinglées.
    fn positions(&self, key: impl Fn(&Entity) -> &str) -> HashMap<&str, usize> {
        self.entities.iter().enumerate().fold(
            HashMap::with_capacity(self.entities.len()),
            |mut map, (i, e)| {
                map.entry(key(e)).or_insert(i);
                map
            },
        )
    }

    /// Cartes affichées : les entités épinglées, dans l'ordre d'épinglage. Une entité épinglée qui
    /// a disparu de la collecte disparaît de l'écran, son épinglage revient si elle revient.
    pub fn rows(&self) -> Vec<usize> {
        // Indexer les alias et les clés stables évite un produit cartésien pins × entités.
        let mut direct: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut stable = HashMap::with_capacity(self.entities.len());
        for (i, e) in self.entities.iter().enumerate() {
            direct.entry(e.name.as_str()).or_default().push(i);
            if e.name.as_str() != e.unit.as_str() {
                direct.entry(e.unit.as_str()).or_default().push(i);
            }
            stable
                .entry((e.source, e.unit.as_str()))
                .or_insert(i);
        }
        let mut rows = Vec::new();
        for pin in &self.pinned {
            if let Some((source, unit)) = pin.split_once(':') {
                if let Some(i) = stable.get(&(source, unit)) {
                    rows.push(*i);
                    continue;
                }
            }
            if let Some(indices) = direct.get(pin.as_str()) {
                rows.extend(indices.iter().copied());
            }
        }
        rows
    }

    /// Les layouts anciens ne portent pas la source. Les alias sont convertis dès que les
    /// entités sont connues ; un nom ambigu épingle toutes ses correspondances, jamais la première
    /// arbitrairement. Les clés stables déjà présentes sont conservées.
    fn migrate_pins(&mut self) {
        let mut direct: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut stable = HashMap::with_capacity(self.entities.len());
        for (i, e) in self.entities.iter().enumerate() {
            direct.entry(e.name.as_str()).or_default().push(i);
            if e.name.as_str() != e.unit.as_str() {
                direct.entry(e.unit.as_str()).or_default().push(i);
            }
            stable
                .entry((e.source, e.unit.as_str()))
                .or_insert(i);
        }

        let pins = std::mem::take(&mut self.pinned);
        let mut migrated = Vec::with_capacity(pins.len());
        let mut changed = false;
        for pin in pins {
            if let Some((source, unit)) = pin.split_once(':') {
                if stable.contains_key(&(source, unit)) {
                    migrated.push(pin);
                    continue;
                }
            }
            if let Some(indices) = direct.get(pin.as_str()) {
                changed = true;
                for &i in indices {
                    migrated.push(pin_key(&self.entities[i]));
                }
            } else {
                migrated.push(pin);
            }
        }
        self.pinned = migrated;
        if changed {
            self.layout_dirty = true;
        }
    }

    pub fn picker_current(&self) -> Option<&Entity> {
        self.picker_rows()
            .into_iter()
            .nth(self.selected)
            .map(|i| &self.entities[i])
    }

    /// `Entrée` dans la zone de recherche : épingle ou désépingle la ligne courante. Aucune borne :
    /// la grille défile par pages, c'est elle qui absorbe le nombre.
    pub fn toggle_pin(&mut self) {
        let Some(entity) = self.picker_current().cloned() else {
            return;
        };
        match self.pinned.iter().position(|p| pin_matches(p, &entity)) {
            Some(i) => {
                self.pinned.remove(i);
            }
            None => self.pinned.push(pin_key(&entity)),
        }
        self.layout_dirty = true;
        self.sync_logs();
    }

    /// Marqueur du picker : une clé stable ne marque que son entité, pas toutes les entités de
    /// même nom affiché. Les anciennes entrées par nom restent acceptées.
    pub fn is_pinned(&self, entity: &Entity) -> bool {
        self.pinned.iter().any(|p| pin_matches(p, entity))
    }
    /// `d` : accueil vide. La disposition vide est écrite à son tour : l'ouverture suivante repart vide.
    pub fn clear_pins(&mut self) {
        self.pinned.clear();
        self.selected = 0;
        self.layout_dirty = true;
        self.sync_logs();
    }

    /// `/` : la zone s'ouvre sur l'ordre du tri **de ce moment-là**, gelé jusqu'à `Échap`. Les
    /// échantillons suivants changent les valeurs à l'écran, pas les lignes sous le curseur.
    pub fn open_picker(&mut self) {
        self.picker_units = self.entities.iter().map(|e| e.unit.clone()).collect();
        self.picker = true;
        self.filtering = true;
        self.selected = 0;
    }

    /// `Échap` : la zone se ferme, l'ordre gelé se jette avec elle.
    pub fn close_picker(&mut self) {
        self.picker = false;
        self.filtering = false;
        self.picker_units.clear();
        self.clear_filter();
        self.selected = 0;
    }

    /// Lignes de la zone de recherche : l'ordre gelé à l'ouverture, filtre compris. Une entité de la
    /// liste gelée qui a disparu de la collecte laisse sa ligne partir.
    pub fn picker_rows(&self) -> Vec<usize> {
        let pos = self.positions(|e| e.unit.as_str());
        let needle: Vec<char> = self.filter.to_lowercase().chars().collect();
        self.picker_units
            .iter()
            .filter_map(|unit| pos.get(unit.as_str()).copied())
            .filter(|&i| name_contains(&self.entities[i].name, &needle))
            .collect()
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

    pub fn current(&self) -> Option<&Entity> {
        self.rows()
            .into_iter()
            .nth(self.selected)
            .map(|i| &self.entities[i])
    }

    /// Changement de carte : `delta` cartes dans l'ordre d'épinglage. La grille est posée au rendu
    /// et les cartes se posent en colonne : `j`/`k` donnent un pas de 1, `h`/`l` un pas de
    /// `card_grid.1` (une colonne).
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
    /// la boucle sur `logs_open`, jamais ici. Les processus n'ouvrent pas de lecture de logs.
    fn sync_logs(&mut self) {
        let unit = self
            .current()
            .and_then(|e| (e.kind != Kind::Process).then(|| e.unit.clone()));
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
        let needle: Vec<char> = self.log_query.to_lowercase().chars().collect();
        if needle.is_empty() {
            return Vec::new();
        }
        self.log_lines
            .iter()
            .enumerate()
            .filter(|(_, l)| crate::app::name_contains(l, &needle))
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

/// Clé persistée pour un épinglage : la source distingue deux entités de même nom affiché.
pub fn pin_key(entity: &Entity) -> String {
    format!("{}:{}", entity.source, entity.unit)
}

/// Une entrée ancienne (`nom` ou `unité`) reste lisible ; une entrée nouvelle doit correspondre
/// exactement à la source et à l'unité.
fn pin_matches(pin: &str, entity: &Entity) -> bool {
    if pin
        .split_once(':')
        .is_some_and(|(source, unit)| source == entity.source && unit == entity.unit)
    {
        return true;
    }
    pin == entity.name || pin == entity.unit
}

/// `needle` (déjà minuscule, en chars) apparaît dans `name`, insensible à la casse, sans allouer
/// par entité. Les mappings Unicode de plusieurs caractères sont parcourus comme un flux.
pub(crate) fn name_contains(name: &str, needle: &[char]) -> bool {
    if needle.is_empty() {
        return true;
    }
    let mut chars = name.chars().flat_map(|c| c.to_lowercase());
    'start: while let Some(c) = chars.next() {
        if c != needle[0] {
            continue;
        }
        let mut rest = chars.clone();
        for &n in &needle[1..] {
            match rest.next() {
                Some(hc) if hc == n => {}
                _ => continue 'start,
            }
        }
        return true;
    }
    false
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

    /// La zone de recherche gèle son ordre à l'ouverture : les échantillons suivants changent les
    /// valeurs à l'écran, pas les lignes sous le curseur. `s` change le tri, la zone rouverte l'utilise.
    #[test]
    fn la_recherche_gele_son_ordre_a_l_ouverture() {
        let mut app = App::new();
        app.apply(snap(vec![entity(Kind::Service, "aaa", Status::Running), {
            let mut e = entity(Kind::Service, "zzz", Status::Running);
            e.cpu_pct = 9.0;
            e
        }]));
        app.open_picker();
        assert_eq!(
            app.picker_current().unwrap().name,
            "zzz",
            "ordre du tri à l'ouverture"
        );
        // Le CPU de « zzz » retombe et l'ordre de la collecte s'inverse : la liste ne bouge pas.
        app.apply(snap(vec![entity(Kind::Service, "aaa", Status::Running), {
            let mut e = entity(Kind::Service, "zzz", Status::Running);
            e.cpu_pct = 0.1;
            e
        }]));
        assert_eq!(
            app.picker_rows()
                .iter()
                .map(|&i| app.entities[i].name.clone())
                .collect::<Vec<String>>(),
            ["zzz", "aaa"],
            "la liste gelée ne suit pas l'échantillon suivant"
        );
        app.close_picker();
        assert!(app.picker_units.is_empty(), "Échap jette la liste gelée");
        // Tri par nom : la zone rouverte l'utilise.
        app.cycle_sort();
        app.cycle_sort();
        assert_eq!(app.sort, crate::source::SortKey::Name);
        app.open_picker();
        assert_eq!(app.picker_current().unwrap().name, "aaa");
    }

    #[test]
    fn le_filtre_ne_garde_que_les_noms_qui_correspondent() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "nginx.service", Status::Running),
            entity(Kind::Service, "docker.sock", Status::Running),
        ]));
        app.open_picker();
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
        app.open_picker();
        app.push_filter('z');
        assert!(app.picker_rows().is_empty());
        assert_eq!(app.selected, 0);
        assert!(app.picker_current().is_none());
    }

    #[test]
    fn le_filtre_compare_sans_allouer_et_sans_casse() {
        let n = |s: &str| -> Vec<char> { s.chars().collect() };
        assert!(name_contains("nginx.service", &n("")));
        assert!(name_contains(
            "nginx.service",
            &n("NGIN".to_lowercase().as_str())
        ));
        assert!(name_contains("nginx.service", &n("ginx.s")));
        assert!(name_contains("Écho", &n("écho")));
        assert!(!name_contains("nginx", &n("ginx2")));
        assert!(!name_contains("ab", &n("abc")));
        assert!(name_contains("aa", &n("a")));
        assert!(name_contains("İstand", &n("i̇stand")));
        assert!(name_contains("İstand", &n("i")));
    }

    #[test]
    fn epinglage_stable_distingue_les_memes_noms() {
        let mut app = App::new();
        let mut service = entity(Kind::Service, "same", Status::Running);
        service.source = "systemd";
        service.unit = "same.service".into();
        let mut container = entity(Kind::Container, "same", Status::Running);
        container.source = "docker";
        container.unit = "abc123".into();
        app.apply(snap(vec![service, container]));
        app.pinned = vec![pin_key(&app.entities[1])];
        assert_eq!(app.rows(), [1]);
        assert!(app.is_pinned(&app.entities[1]));
        assert!(!app.is_pinned(&app.entities[0]));
    }

    #[test]
    fn layout_ancien_est_migre_sans_choisir_une_entite() {
        let mut app = App::new();
        let mut service = entity(Kind::Service, "same", Status::Running);
        service.source = "systemd";
        service.unit = "same.service".into();
        let mut container = entity(Kind::Container, "same", Status::Running);
        container.source = "docker";
        container.unit = "abc123".into();
        app.pinned = vec!["same".into()];
        app.apply(snap(vec![service, container]));
        assert!(app.layout_dirty);
        assert_eq!(app.pinned.len(), 2);
        assert_eq!(app.rows().len(), 2);
        for e in &app.entities {
            assert!(app.pinned.contains(&pin_key(e)));
            assert!(app.is_pinned(e));
        }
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
        app.open_picker();
        app.toggle_pin();
        assert!(app.layout_dirty);
        assert_eq!(app.pinned, ["test:nginx"]);
        app.clear_pins();
        assert!(app.layout_dirty);
    }

    /// Aucune borne sur les épinglages : la grille défile par pages, c'est elle qui absorbe le nombre.
    #[test]
    fn lepingle_ajoute_et_retire_sans_borne() {
        let mut app = App::new();
        app.apply(snap(
            (0..12)
                .map(|i| entity(Kind::Service, &format!("s{i}"), Status::Running))
                .collect(),
        ));
        app.open_picker();
        for _ in 0..12 {
            app.toggle_pin();
            app.move_picker(1);
        }
        assert_eq!(app.pinned.len(), 12, "12 épinglages, aucun refus");
        // Entrée sur une ligne épinglée la désépingle.
        app.selected = 0;
        app.toggle_pin();
        assert_eq!(app.pinned.len(), 11);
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
        assert_eq!(app.pinned, ["c", "test:a"]);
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
        app.open_picker();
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
