//! État de l'application : dernier snapshot, sélection, onglet, filtre, tri, thème, historique.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::host::Host;
pub use crate::source::Snapshot;
use crate::source::{sort_entities, Entity, Kind, SourceStatus, Status};
use crate::ui::theme::{self, Theme};

pub const SERIES_LEN: usize = 300;
/// Cartes épinglées sur l'écran d'accueil : au-delà, l'écran ne tient plus en 2 colonnes.
pub const PINS_MAX: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Services,
    Containers,
    Incidents,
    Logs,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Services => "Services",
            Self::Containers => "Containers",
            Self::Incidents => "Incidents",
            Self::Logs => "Logs",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Services => Self::Containers,
            Self::Containers => Self::Incidents,
            Self::Incidents => Self::Logs,
            Self::Logs => Self::Services,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::Services => Self::Logs,
            Self::Containers => Self::Services,
            Self::Incidents => Self::Containers,
            Self::Logs => Self::Incidents,
        }
    }
}

#[derive(Debug, Clone)]
pub struct App {
    pub tab: Tab,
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
    /// Saisie de filtre en cours : les touches vont dans `filter`, plus dans la liste.
    pub filtering: bool,
    /// Panneau de détail de la sélection (`Entrée`).
    pub detail: bool,
    /// Aide clavier affichée (`?`).
    pub help: bool,
    /// Avertissements du journal sur les unités suivies (onglet Incidents).
    pub warnings: Vec<(String, String)>,
    /// Unité dont le panneau de logs est ouvert (`Entrée` dans l'onglet Logs).
    pub logs_open: Option<String>,
    /// Lignes lues : vides pendant le chargement.
    pub log_lines: Vec<String>,
    /// Raison affichée quand la lecture échoue : jamais un panic, jamais une liste vide muette.
    pub log_error: Option<String>,
    /// Dernières lignes lues par unité, gardées entre deux sélections : les cartes non
    /// sélectionnées affichent ce qu'elles ont déjà eu, jamais du vide muet.
    pub card_logs: HashMap<String, Vec<String>>,
    /// Série par entité : [cpu %, octets RAM, réseau octets/s, écriture disque octets/s], anneau
    /// de `SERIES_LEN` points : ce que dessinent le graphe de la sélection et les cartes épinglées.
    pub series: HashMap<String, VecDeque<[f64; 4]>>,
    /// Compteurs cumulatifs (réseau, écriture) du dernier échantillon : les octets/s en sont la delta.
    pub counters: HashMap<String, (u64, u64)>,
    /// Écart entre deux échantillons : la base de temps des octets/s.
    pub since: Option<std::time::Instant>,
    /// Écran d'accueil : les cartes épinglées, `h`. La liste est l'autre vue.
    pub home: bool,
    /// Entités épinglées, dans l'ordre d'épinglage (`f` puis `Entrée`).
    pub pinned: Vec<String>,
    /// Zone de recherche ouverte (`f`).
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
            tab: Tab::Services,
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
            warnings: Vec::new(),
            logs_open: None,
            log_lines: Vec::new(),
            log_error: None,
            card_logs: HashMap::new(),
            series: HashMap::new(),
            counters: HashMap::new(),
            since: None,
            home: false,
            pinned: Vec::new(),
            picker: false,
            pin_notice: String::new(),
            theme_notice: false,
            icons: false,
            history: VecDeque::with_capacity(SERIES_LEN),
        }
    }

    /// App de la boucle réelle : thème et tri de la config, sonde journal déjà rendue.
    /// Démarre sur l'écran d'accueil : les cartes épinglées (`/` ouvre la recherche).
    pub fn start(cfg: &crate::Config, logs: SourceStatus) -> Self {
        Self {
            theme: theme::resolve(&cfg.theme, &cfg.themes),
            sort: cfg.sort,
            icons: cfg.icons,
            logs,
            home: true,
            ..Self::new()
        }
    }

    pub fn apply(&mut self, snap: Snapshot) {
        self.entities = snap.entities;
        self.sources = snap.sources;
        self.host = snap.host;
        self.warnings = snap.warnings;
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
        self.sync_home_logs();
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
        }
        // Les entités supprimées ne laissent pas traîner 300 points.
        if self.series.len() > self.entities.len() + 128 {
            let live: HashSet<&str> = self.entities.iter().map(|e| e.name.as_str()).collect();
            self.series.retain(|name, _| live.contains(name.as_str()));
            self.counters.retain(|name, _| live.contains(name.as_str()));
        }
    }

    /// Lignes affichées pour l'écran courant, dans l'ordre du tri en cours.
    /// Accueil (`h`) : les cartes épinglées, dans l'ordre d'épinglage. Une entité épinglée qui a
    /// disparu de la collecte disparaît de l'accueil, son épinglage revient si elle revient.
    pub fn rows(&self) -> Vec<usize> {
        if self.home {
            return self
                .pinned
                .iter()
                .filter_map(|name| self.entities.iter().position(|e| &e.name == name))
                .collect();
        }
        let needle = self.filter.to_lowercase();
        self.entities
            .iter()
            .enumerate()
            .filter(|(_, e)| match self.tab {
                Tab::Services => e.kind == Kind::Service,
                Tab::Containers => e.kind == Kind::Container,
                // Incidents : ce qui est cassé, ce qui redémarre, ce qui est mort avec un code.
                Tab::Incidents => e.status == Status::Failed || e.restarts > 0 || e.exit.is_some(),
                Tab::Logs => true,
            })
            .filter(|(_, e)| needle.is_empty() || e.name.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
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
        self.sync_home_logs();
    }
    /// `d` : accueil vide (les épinglages sont dans la mémoire du processus, pas dans la config).
    pub fn clear_pins(&mut self) {
        self.pinned.clear();
        self.selected = 0;
        self.pin_notice.clear();
        self.sync_home_logs();
    }

    /// `h` : bascule accueil / liste. La zone de recherche se ferme avec l'écran.
    pub fn toggle_home(&mut self) {
        self.picker = false;
        self.home = !self.home;
        self.close_logs();
        self.selected = 0;
        self.pin_notice.clear();
        self.clamp();
        self.sync_home_logs();
    }

    /// Déplacement dans la zone de recherche (la sélection est partagée avec la liste).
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

    pub fn move_selection(&mut self, delta: isize) {
        let len = self.rows().len() as isize;
        if len == 0 {
            self.selected = 0;
            return;
        }
        let next = (self.selected as isize + delta).clamp(0, len - 1);
        self.selected = next as usize;
        self.sync_home_logs();
    }

    pub fn jump(&mut self, top: bool) {
        self.selected = if top {
            0
        } else {
            self.rows().len().saturating_sub(1)
        };
        self.sync_home_logs();
    }

    /// Tab : l'onglet prime sur l'accueil, la liste reprend l'écran.
    pub fn next_tab(&mut self) {
        self.close_logs();
        self.home = false;
        self.tab = self.tab.next();
        self.selected = 0;
    }

    pub fn prev_tab(&mut self) {
        self.close_logs();
        self.home = false;
        self.tab = self.tab.prev();
        self.selected = 0;
    }

    /// `Entrée` dans l'onglet Logs : ouvre ou ferme le panneau de la sélection.
    /// La lecture elle-même est lancée par la boucle (`logs_open` passé à `Some`), jamais ici.
    pub fn toggle_logs(&mut self) {
        if self.logs_open.is_some() {
            return self.close_logs();
        }
        let unit = self.current().map(|e| e.unit.clone());
        self.logs_open = unit;
        self.log_lines.clear();
        self.log_error = None;
    }

    /// Fermeture du panneau : la boucle tue le subprocess à la lecture (Architecture.md).
    pub fn close_logs(&mut self) {
        self.logs_open = None;
        self.log_lines.clear();
        self.log_error = None;
    }

    /// Résultat de la lecture, ignoré si le panneau a été fermé entre-temps.
    pub fn set_logs(&mut self, unit: &str, out: Result<Vec<String>, String>) {
        if self.logs_open.as_deref() != Some(unit) {
            return;
        }
        match out {
            Ok(lines) => {
                self.card_logs.insert(unit.to_string(), lines.clone());
                self.log_lines = lines;
                self.log_error = None;
            }
            Err(reason) => self.log_error = Some(reason),
        }
    }

    /// Accueil : la zone de logs lit la carte sélectionnée, sans touche de plus. La lecture est
    /// lancée par la boucle sur `logs_open`, jamais ici.
    fn sync_home_logs(&mut self) {
        if !self.home {
            return;
        }
        let unit = self.current().map(|e| e.unit.clone());
        if self.logs_open != unit {
            self.logs_open = unit;
            self.log_lines.clear();
            self.log_error = None;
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

    #[test]
    fn onglet_services_ne_garde_que_les_services() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "nginx", Status::Running),
            entity(Kind::Container, "grafana", Status::Running),
        ]));
        assert_eq!(app.rows().len(), 1);
        assert_eq!(app.current().unwrap().name, "nginx");
    }

    #[test]
    fn onglet_incidents_ne_garde_que_les_echecs() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "ok", Status::Running),
            entity(Kind::Service, "casse", Status::Failed),
        ]));
        app.next_tab();
        app.next_tab();
        assert_eq!(app.tab, Tab::Incidents);
        assert_eq!(app.rows().len(), 1);
        assert_eq!(app.current().unwrap().name, "casse");
    }

    #[test]
    fn selection_reste_dans_la_liste_quand_la_liste_retrcit() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "a", Status::Running),
            entity(Kind::Service, "b", Status::Running),
            entity(Kind::Service, "c", Status::Running),
        ]));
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
    fn cycles_onglets() {
        let mut app = App::new();
        for _ in 0..4 {
            app.next_tab();
        }
        assert_eq!(app.tab, Tab::Services);
        for _ in 0..4 {
            app.prev_tab();
        }
        assert_eq!(app.tab, Tab::Services);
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
    fn le_tri_s_applique_a_la_liste_affichee() {
        let mut app = App::new();
        app.apply(snap(vec![entity(Kind::Service, "aaa", Status::Running), {
            let mut e = entity(Kind::Service, "zzz", Status::Running);
            e.cpu_pct = 9.0;
            e
        }]));
        assert_eq!(app.current().unwrap().name, "zzz", "tri par CPU par défaut");
        app.cycle_sort();
        assert_eq!(app.sort, crate::source::SortKey::Mem);
        app.cycle_sort();
        assert_eq!(app.sort, crate::source::SortKey::Name);
        assert_eq!(app.current().unwrap().name, "aaa");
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
        assert_eq!(app.rows().len(), 1, "filtre insensible à la casse");
        assert_eq!(app.current().unwrap().name, "nginx.service");
        app.pop_filter();
        app.pop_filter();
        app.pop_filter();
        app.pop_filter();
        assert_eq!(app.rows().len(), 2, "filtre vide = liste entière");
        app.push_filter('x');
        app.clear_filter();
        assert!(app.filter.is_empty());
    }

    #[test]
    fn le_filtre_ne_laisse_rien_sur_la_liste_vide() {
        let mut app = App::new();
        app.apply(snap(vec![entity(Kind::Service, "nginx", Status::Running)]));
        app.push_filter('z');
        assert!(app.rows().is_empty());
        assert_eq!(app.selected, 0);
        assert!(app.current().is_none());
    }

    /// Le panneau de logs suit la sélection, et se ferme : la boucle tue le subprocess à la
    /// fermeture (`logs_open` passé à `None`).
    #[test]
    fn le_panneau_de_logs_suivrent_la_selection_et_se_ferme() {
        let mut app = App::new();
        app.apply(snap(vec![entity(
            Kind::Service,
            "nginx.service",
            Status::Running,
        )]));
        app.tab = Tab::Logs;

        app.toggle_logs();
        assert_eq!(app.logs_open.as_deref(), Some("nginx.service"));
        assert!(app.log_lines.is_empty(), "panneau ouvert = chargement");

        app.set_logs(
            "nginx.service",
            Ok(vec!["10:00 boot".into(), "10:01 ok".into()]),
        );
        assert_eq!(app.log_lines.len(), 2);

        // Un résultat qui arrive après la fermeture du panneau est jeté.
        app.toggle_logs();
        assert_eq!(app.logs_open, None);
        app.set_logs("nginx.service", Ok(vec!["oublié".into()]));
        assert!(app.log_lines.is_empty());

        // L'échec s'affiche : le panneau n'est jamais une surface muette.
        app.toggle_logs();
        app.set_logs(
            "nginx.service",
            Err("journalctl : absent sur cet hôte".into()),
        );
        assert_eq!(
            app.log_error.as_deref(),
            Some("journalctl : absent sur cet hôte")
        );

        // Changer d'onglet ferme le panneau.
        app.next_tab();
        assert_eq!(app.logs_open, None);
        assert!(app.log_error.is_none());
    }

    #[test]
    fn incidents_gardent_les_echecs_les_redemarrages_et_les_codes_de_sortie() {
        let mut app = App::new();
        let mut mort = entity(Kind::Container, "api-legacy", Status::Exited);
        mort.exit = Some(crate::source::ExitInfo {
            code: Some(137),
            oom_killed: true,
            finished: None,
        });
        let mut redemarre = entity(Kind::Service, "worker.service", Status::Running);
        redemarre.restarts = 3;
        app.apply(snap(vec![
            entity(Kind::Service, "nginx.service", Status::Running),
            mort,
            redemarre,
        ]));
        app.tab = Tab::Incidents;
        assert_eq!(app.rows().len(), 2, "{:?}", app.rows());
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
        assert!(app.home, "l'écran d'accueil est l'écran de départ");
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
    fn laccueil_affiche_les_cartes_dans_lordre_d_epinglage() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "a", Status::Running),
            entity(Kind::Service, "b", Status::Running),
            entity(Kind::Service, "c", Status::Running),
        ]));
        app.pinned = vec!["c".into(), "a".into()];
        app.toggle_home();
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
        // La recherche n'obéit pas à l'onglet : services et containers, tous les statuts.
        app.tab = Tab::Services;
        assert_eq!(app.picker_rows().len(), 3);
        app.filter = "graf".into();
        assert_eq!(app.picker_current().unwrap().name, "grafana");
    }

    #[test]
    fn laccueil_fait_lire_la_carte_selectionnee() {
        let mut app = App::new();
        app.apply(snap(vec![
            entity(Kind::Service, "a", Status::Running),
            entity(Kind::Container, "b", Status::Running),
        ]));
        app.pinned = vec!["b".into(), "a".into()];
        app.toggle_home();
        assert_eq!(app.logs_open.as_deref(), Some("b"));
        app.move_selection(1);
        assert_eq!(app.logs_open.as_deref(), Some("a"));
        // Les lignes lues restent disponibles pour la carte qui n'est plus sélectionnée.
        app.set_logs("a", Ok(vec!["ligne a".into()]));
        app.move_selection(0);
        assert_eq!(app.card_logs.get("a").unwrap(), &["ligne a"]);
        app.toggle_home();
        assert_eq!(app.logs_open, None, "la liste n'ouvre pas de logs");
    }

    #[test]
    fn d_vide_laccueil_et_tab_rend_la_liste() {
        let mut app = App::new();
        app.apply(snap(vec![entity(Kind::Service, "a", Status::Running)]));
        app.pinned = vec!["a".into()];
        app.toggle_home();
        app.clear_pins();
        assert!(app.pinned.is_empty() && app.rows().is_empty());
        assert_eq!(app.logs_open, None);
        app.pinned = vec!["a".into()];
        app.toggle_home();
        app.next_tab();
        assert!(!app.home);
        assert_eq!(app.logs_open, None);
    }
}
