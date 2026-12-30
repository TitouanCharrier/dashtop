# dashtop — architecture

Dashboard TUI (Rust / ratatui) donnant une vue globale de l'état des **services systemd**, des
**containers Docker/Podman** et des **processus Linux** d'un serveur : CPU, RAM, état, uptime,
redémarrages et logs de crash. Look de type btop/bashtop, thèmes chargeables, **lecture seule**.
Les processus sont listés et épinglables, mais leurs logs sont désactivés.

## Principes (non négociables)

1. **Pas de bibliothèque C supplémentaire au runtime.** Le binaire doit tourner sur un Linux inconnu
   après un `scp`. Le code utilise Rust (`zbus`, `bollard`, `sysinfo`, lecture de fichiers) ;
   `libc` ne fournit que la constante `O_NOFOLLOW`. `journalctl` est appelé en subprocess et jamais
   lié.
2. **Une seule structure de données** pour toute l'UI. Les sources la remplissent, l'UI ne connaît
   rien d'autre.
3. **La dégradation est le design central** : l'absence de systemd, de Docker, de privilèges ou de
   cgroup v2 est un état normal, affiché à l'écran, jamais un panic.
4. **Lecture seule.** Aucune écriture vers systemd ou Docker. Si un jour il y a des actions, elles
   sont derrière un flag explicite + confirmation.
5. `ui` ne fait pas d'I/O ; `source` ne connaît pas ratatui.

## Modèle de données

```rust
pub enum Kind { Service, Container, Process }

pub enum Status { Failed, Starting, Running, Exited, Unknown }   // ordre = rang du tri par statut

/// Une ligne du dashboard. Plat, rempli par la source, jamais recomposé par l'UI.
pub struct Entity {
    pub kind: Kind,
    pub name: String,                 // nom affiché : nginx (sans .service) | infra-grafana
    pub unit: String,                 // clé technique : nginx.service | id container (journalctl, cgroup)
    pub status: Status,
    pub cpu_pct: f64,                 // échelle par cœur : 100.0 = un cœur saturé
    pub cpu_usage_usec: u64,          // compteur cumulatif brut, 0 si la source a déjà le %
    pub mem_bytes: u64,
    pub net_bytes: Option<u64>,       // compteurs cumulatifs rx+tx et écriture ; None = la source
    pub write_bytes: Option<u64>,     // n'a pas ce compteur (réseau par service) : rien d'inventé
    pub uptime: Option<Duration>,
    pub restarts: u32,
    pub exit: Option<ExitInfo>,       // code, oom_killed, fin (RFC 3339 brut)
    pub pids: u32,
    pub labels: Vec<String>,          // image, type=service, stack…
    pub source: &'static str,         // "systemd" | "docker" | "podman" | "process"
}

pub enum SourceStatus {
    Ready,
    Degraded(String),   // ex: "cgroup v1 : statistiques non lues"
    Unavailable(String),// ex: "/var/run/docker.sock: permission denied"
}

pub trait Source: Send + Sync {
    fn name(&self) -> &'static str;
    fn status(&self) -> SourceStatus;
    /// Échantillon instantané ; renvoie [] si indisponible.
    /// Pin Box : la méthode doit rester dyn-compatible, le collecteur manipule `Box<dyn Source>`.
    fn sample(&self) -> Sample<'_>;
}
```

## Sources et obtention de chaque information

| Donnée | Systemd | Docker / Podman | Processus Linux |
|---|---|---|---|
| Existence, état, uptime, restarts, code de sortie | D-Bus (`zbus`) : `ListUnits` (état, description) puis `GetAll` par unité (`Result`, `ExecMainStatus`, `NRestarts`, `MainPID`, `ActiveEnterTimestamp`, `ControlGroup`) | `bollard` `/containers/json`, `inspect` → `State.Status/ExitCode/OOMKilled/StartedAt/FinishedAt` | `/proc/<pid>/stat` : état, `starttime`, `utime`, `stime` |
| RAM / CPU | **cgroup v2** à `ControlGroup` : `memory.current`, `cpu.stat` (`usage_usec`), `pids.current` ; aucun repli deviné/PID si le chemin est absent | cgroup du PID via `/proc/<pid>/cgroup`, candidats Docker/Podman seulement en repli ; `stats` de l'API | `/proc/<pid>/status` (`VmRSS`) et compteurs CPU de `stat` |
| Logs | `journalctl -u <unit> -n 200 -o json --no-pager` (subprocess, à la demande) | `container_logs` (`tail`, `since`, `timestamps`) | désactivés : aucune lecture, message explicite sur la carte |
| Code de sortie / OOM | `Result` + `ExecMainStatus` + `NRestarts` | `State.ExitCode` / `OOMKilled` | — |
| Événements (crash live) | — | flux `events` de l'API (branché, borné) | — |

- **cgroup v2 = la voie principale** : un walker de fichiers donne RAM/CPU des services et des
  containers. Systemd utilise le chemin `ControlGroup` fourni par D-Bus ; sans lui, aucune
  statistique devinée ou limitée au PID principal n'est inventée. Docker/Podman privilégient le
  cgroup exact du PID via `/proc/<pid>/cgroup` ; les candidats restent un repli si `/proc` est
  indisponible. Détection : existence de `/sys/fs/cgroup/cgroup.controllers`.
- **Deux appels D-Bus par tour, pas plus** : `ListUnits` puis `GetAll` par unité (parallèle, sous
  le timeout). `ObjectManager.GetManagedObjects` est écarté : la politique D-Bus de systemd
  (`org.freedesktop.systemd1.conf`) ne l'ouvre qu'à root, un utilisateur normal reçoit
  `AccessDenied` et n'a aucun service à l'écran.
- **cgroup v1** : la source systemd ne retombe plus sur `/proc/<pid>` ; elle signale
  `Degraded: statistiques non lues` au lieu d'inventer une mesure du seul PID principal.
- % CPU = delta : les compteurs (cgroup `usage_usec`, API Docker) sont **cumulatifs**. Le collecteur
  conserve l'échantillon N-1 par source et calcule `Δusage_usec / Δtemps_wall` rapporté au nombre
  de cœurs **avant** la limite. Un timeout réutilise le dernier échantillon, y compris son dernier
  pourcentage. Jamais dans le code de rendu. Les processus utilisent `utime + stime` de `/proc`, y
  compris lorsque le compteur cumulatif vaut zéro.
- Logs jamais lus par frame : un subprocess unique pour la carte sélectionnée, tué quand la carte
  change (`kill_on_drop`, `JoinHandle::abort` quand la zone se ferme). Les autres cartes épinglées
  sont lues en arrière-plan, 4 tâches à la fois ; une clé reste en vol jusqu'à la réception du
  résultat pour éviter les lectures dupliquées. Le rendu ne fait que lire ce que le pool a déjà
  rapporté. Les processus n'ouvrent aucune lecture de logs.
- Flux `events` Docker : fenêtre finie de 60 s, 20 événements max, filtres `die`/`oom`/`kill`.
  Un container supprimé réapparaît sur sa carte avec son code de sortie.

## Pipeline

```
tokio::main
 ├─ tâche de collecte (tick = interval de la config)
 │    ├─ sleep(interval) OU réveil immédiat sur le canal tick (touche `r`)
 │    ├─ for source in sources: sample()        (timeout 900 ms/source)
 │    ├─ delta par source (échantillon N-1) + tri/limite, puis fusion + tri/limite
 │    ├─ stats hôte (sysinfo) -> Snapshot.host
 │    └─ tx.send(Snapshot)
 └─ boucle ratatui : lit mpsc::Receiver, stocke le dernier Snapshot, rend sur événement
      └─ logs de la carte sélectionnée : une tâche tokio par carte, tuée quand la carte change
```

- La collecte n'est **jamais** dans le thread d'affichage. L'UI ne rend que le dernier snapshot.
- Une source qui dépasse son timeout passe en `Degraded("timeout")` et réutilise son dernier
  échantillon ; le tick continue.
- Historique des séries (sparklines) : anneau de 300 points **par entité dans `App`**
  (`App.series`), pas dans la source. Les entités qui disparaissent sont purgées.
- Bornes de rendu : tri + `limit` avant de dessiner (un serveur à 300 containers ne dessine pas
  300 graphes). Le delta est calculé avant la troncature **par source**, puis la liste est bornée
  avant la fusion et de nouveau après. À 0 % CPU le tri se départage par nom ; la limite globale
  peut encore exclure une carte épinglée du rendu.

## UI

```
┌ header : hôte, load, CPU total et nombre de cœurs, RAM + jauge, uptime, [systemd ✓ docker ✓]
│          swap, disque, CPU et RAM du processus dashtop
├ cartes : les entités épinglées en grille dynamique (rangées = hauteur/10 d'abord, bornées au nombre
│          de cartes, puis colonnes = largeur/40), posées en colonne, dans l'ordre d'épinglage
│          (nom | statut | CPU | RAM | uptime | restarts, trois graphes braille, règle, zone de logs)
│          (↑↓ carte, ←→ colonne, Entrée en grand)
└ carte en grand : la sélection seule, header conservé, logs défilés (j/k, g/G, /, n/N)
```

- **Les seuls graphes de l'écran sont dans les cartes** : aire braille U+2800 **remplie du bas jusqu'au
  niveau** (le modèle de btop, ni blocs ni ligne de points), un échantillon par demi-colonne. La couleur
  vient de la **hauteur de la cellule**, bornée par la valeur de la colonne : un caractère braille porte
  une seule couleur, donc la teinte change d'une rangée à l'autre — vert en bas, orange au milieu, rouge
  en haut, et une colonne basse reste verte du bas en haut. Le panneau « cœurs » (barres par cœur) et le
  panneau « graphe » de la sélection sont retirés : le header donne le CPU total et le nombre de cœurs.
  Une rangée dont la source ne mesure pas le compteur (`net_bytes`/`write_bytes) = `None`) garde sa
  place, **grise** (`t.muted`), marquée `non mesuré` : pas de points à 0, pas de hauteur variable.
- **Règle** : une ligne de traits sépare les graphes des logs, dans la carte et dans la carte agrandie.

- Clés : `q` quitter, `↑↓` (`j/k`) rangée de cartes, `←→` (`h/l`) colonne, `g/G` première/dernière,
  `/` recherche-épinglage, `d` désépingle tout, `Entrée` épingle dans la recherche / ouvre la carte en
  grand, `s` tri (ordre de la recherche), `t` thème (le pied affiche le thème courant et les autres tant
  que `t` est pressé), `r` rafraîchir, `?` aide. Échap ferme la recherche et la carte en grand. Souris en v2.
- **Carte en grand** (`Entrée`) : la sélection occupe tout le corps, les autres cartes sont effacées, le
  header reste (les stats de l'hôte et le changement de carte). Logs : fenêtre défilée par `j`/`k`,
  `g`/`G` en haut/bas du flux, recherche `/` surlignée (`warn` + gras), `n`/`N` suivent les
  correspondances. Le nombre de lignes lues reste borné (`logs::MAX_LINES`) : c'est une fenêtre, pas un pager.
- **Vue unique** : les entités épinglées en cartes, en grille dynamique (taille minimale 40×10,
  rangées d'abord : la carte suivante se pose en dessous, à toute la largeur ; les colonnes viennent
  après, sans borne sur le nombre de cartes : ce qui ne tient pas est sur la page suivante, la page
  suit la carte sélectionnée, `g`/`G` première et dernière), dans l'ordre d'épinglage. `/` ouvre la zone
  de recherche :
  tous les services, containers et processus de la machine, dans l'ordre du tri **gelé à l'ouverture** (les
  échantillons suivants ne déplacent pas les lignes sous le curseur), filtre tapé, flèches, `Entrée`
  épingle ou désépingle, `Échap` ferme. `d` vide l'écran. Les épinglages utilisent la clé stable
  `source:unité` et sont persistés dans `layout.toml` ; les anciennes entrées par nom/unité sont
  migrées à la première collecte, sans choisir arbitrairement parmi des correspondances ambiguës.
- **Carte** : cadre arrondi (`BorderType::Rounded`), **bordure et titre à la couleur de l'état**
  (`status_color`) ; carte sélectionnée = `BorderType::Double` en `Modifier::BOLD`, autres cartes en
  `Modifier::DIM` (la sélection se lit au trait, pas à la couleur). Titre `nom · source · état`.
  Le nom s'affiche sans l'extension de l'unité (`nginx`), la clé des séries et des logs
  est `unit` (unique : un service et un container peuvent porter le même nom). ASCII art = **le nom entier** en demi-blocs (`▀ ▄ █`), 5 colonnes sur 3 rangées par signe
  (5 points de large sur 6 de haut), une case de marge à sa gauche, coupé à la dernière signe complète
  de la largeur — tracés à la main d'après `smbraille.tlf` (TOIlet, Sam Hocevar, WTFPL ; case 16 de
  `TODO.md`), 36 glyphes + `.` `-` `_`. **Sa couleur est celle de l'état** (`status_color`) : `good` en
  service, `warn` en démarrage, `bad` arrêté/sorti/`failed` ; le titre porte la même. CPU % + RAM + pids, trois
  graphes braille (CPU, réseau, écriture disque) et zone de logs, chacun encadré d'une case de marge de chaque côté.
  La carte sélectionnée est celle que la boucle lit en priorité ; les autres cartes épinglées sont
  lues une fois en arrière-plan (4 à la fois) et gardent leurs lignes. Les cartes de processus
  affichent CPU/RAM et l'état, mais leurs logs sont désactivés.
- **Série par entité** : `[cpu %, RAM, réseau B/s, écriture B/s]`, anneau de 300 points ; les
  octets/s sont la delta des compteurs cumulatifs sur l'écart entre deux échantillons, 0 tant que la
  source n'a pas de compteur.
- ratatui 0.29 couvre tout sans dépendance exotique. Le dégradé « btop » = interpolation linéaire
  entre deux couleurs selon la valeur (~15 lignes, pas un crate).
- Icônes Nerd Font **optionnelles** avec repli ASCII : le rendu ne doit pas casser sur un terminal
  dépouillé.
- Intégrité du terminal : en TUI, le hook de panic journalise puis fait
  `disable_raw_mode` + restauration ; en `--json`, aucune restauration terminal n'est écrite sur
  stdout. Gestion `Resize` ; SIGINT/SIGTERM propres. Le journal est dans un chemin d'état absolu
  (`$XDG_STATE_HOME/dashtop/dashtop.log`, sinon `$HOME/.local/state/dashtop/dashtop.log`), avec
  rotation au-delà de 8 MiB.

## Configuration

`$XDG_CONFIG_HOME/dashtop/config.toml`, tout optionnel, valeurs par défaut saines.

```toml
interval = 1.0
theme = "catppuccin-mocha"
sort = "cpu"
limit = 200
icons = false                 # glyphes Nerd Font dans l'en-tête ; repli ASCII par défaut

[sources]
systemd = true
docker = true
podman = true
process = true
[sources.docker_config]
socket = "/run/docker.sock"   # podman : idem, API compatible
podman_socket = "/run/podman/podman.sock"

[themes.stylix]               # palette Stylix écrite par le module NixOS ; base = palette de départ
base = "nord"
bg = "1e1e2e"                 # base00, chaîne vide = couleur du terminal

# `[[filter]]` est hors v0 : `deny_unknown_fields` fait retomber le fichier entier sur les
# défauts (avec un `tracing::warn`), une clé de travers ne démarre pas un dashboard cassé.
```

Thèmes : les 9 palettes de bashtop + catppuccin-mocha, struct `Theme` de `Style` ratatui
(`bg`/`ink`/`muted`/`accent`/`selected`/`good`/`warn`/`bad`). `[themes.<nom>]` dans la config en
ajoute d'autres, par-dessus une `base` ; le module NixOS y écrit la palette Stylix. `--theme` en CLI
passe devant la config. Dégradé : teinte interpolée sur le chemin court du cercle chromatique
(`ramp`), 3 paliers ANSI sans truecolor.

CLI : `--config`, `--theme`, `--interval`, `--source systemd|docker|podman`, `--json`.
Les sélecteurs `systemd`, `docker` et `podman` désactivent aussi `process` ; `process = false`
dans `[sources]` retire la source `/proc`.
`--json` = un échantillon du collecteur sur stdout, une ligne, puis sortie (pas de terminal) :
`published` (époque Unix), `host`, `entities`, `sources`. `Snapshot.taken` est une
horloge monotone, il ne sort pas du JSON.

## Matrice de dégradation

| Situation | Comportement affiché |
|---|---|
| Pas de D-Bus / pas de systemd | source `systemd` en `Unavailable`, seules les cartes des containers |
| `GetAll` refusé sur les unités | services affichés sans uptime ni code de sortie, `Degraded: propriétés unités : …` |
| `docker.sock` absent | `Unavailable: socket introuvable` |
| `docker.sock` non lisible | `Unavailable: permission denied — groupe docker` |
| `/proc` absent ou illisible | source `process` en `Unavailable` ou `Degraded`, raison affichée |
| cgroup v1 | `Degraded: statistiques non lues` ; pas de repli systemd deviné/PID |
| Journal système illisible | zone de logs vide + `journalctl : accès refusé` |
| `journalctl` absent (non-systemd) | `Logs indisponibles sur cet hôte` |

Règle : **la raison est lisible à l'écran**, pas enfouie dans un fichier de log.

## Modules

```
src/main.rs        args (clap), hook de panic, init/restauration terminal, run loop
src/app.rs         App : Vec<Entity>, cartes épinglées, sélection, filtre, anneaux de séries, thème
src/collector.rs   tick, fan-out, timeout, deltas, tri/limite -> Snapshot (premier échantillon immédiat)
src/cgroup.rs      walker cgroup v2 ; ControlGroup systemd, cgroup PID exact, repli Docker/Podman
src/host.rs        sysinfo : load, CPU par cœur, RAM, swap, disque, uptime + CPU/RAM de dashtop (/proc/self)
src/layout.rs      épinglages `source:unité` et ordre, dans un chemin d'état absolu (écritures nofollow)
src/logs.rs        journalctl en chemins absolus, sortie bornée / bollard logs borné
src/source/mod.rs  trait Source, SourceStatus, fusion
src/source/systemd.rs   zbus : `ListUnits` + `Properties.GetAll`
src/source/docker.rs    bollard : list, inspect, stats, logs, events
src/source/process.rs   lecture bornée de /proc/<pid> (stat, status, cmdline)
src/ui/mod.rs      render(frame, &App) : header (système + processus dashtop), cartes, logs, recherche
src/ui/graph.rs    aires braille + dégradé par rangée (couleur par cellule)
src/ui/theme.rs    palettes de bashtop + `[themes]` -> Style (`ramp` = dégradé par la teinte)
src/config.rs      serde, XDG, fusion CLI > config > défauts
tests/             fixtures cgroup + JSON Docker, snapshots insta
```

Sens des dépendances autorisé : `main → app/ui/collector`, `collector → source/cgroup/logs`,
`ui → app/config` . Jamais l'inverse, jamais `ui → source`.

## Dépendances

`ratatui`, `crossterm`, `futures-util`, `tokio`, `zbus`, `bollard`, `sysinfo`, `serde`,
`serde_json`, `toml`, `clap`, `libc`, `tracing`, `tracing-subscriber`.
Dev/test : `insta`. Les outils `cargo-nextest`, `cargo-watch`, `clippy`, `rustfmt` et
`rust-analyzer` sont des outils externes, pas des dépendances Rust du crate.
Pas de plugin system, pas de DB, pas de telemetry.

## Tests

- Parsers sur fixtures : arbre cgroup simulé, JSON `containers/json` et `inspect` figés dans
  `tests/fixtures/`, fixtures `/proc` pour les processus.
- `insta` pour le rendu (un snapshot par état : vide / plein / dégradé, cartes puis logs agrandis).
- Calcul du % CPU : test de delta avec deux échantillons Known → valeur attendue.
- Tests d'intégration Docker derrière `#[ignore]` (nécessitent un daemon réel).
- Critère d'entrée de v0 : l'app démarre et rend sur une machine **sans** Docker **et sans** systemd.

## Packaging

- Dev : `flake.nix` (`nix develop`) avec `cargo-nextest`, `cargo-watch`, `just`, `cargo-machete`.
- Paquet : `packages.<system>.dashtop` et `.#dashtop` via **crane** (`github:ipetkov/crane`,
  `crane.mkLib`). Source = `lib.cleanSource` : les fixtures de `tests/` sont lues par
  `include_str!`, la phase de check les exécute.
- Binaire **musl statique** : `packages.<system>.dashtop-musl` — cross-compilation nixpkgs
  (`crossSystem = <cpu>-unknown-linux-musl`) + `-C target-feature=+crt-static`. Pas de
  `cargo-zigbuild` ni `cross` à installer. `cargo install --path .` reste possible.
- CI : `.github/workflows/ci.yml` = `nix develop -c just check` (fmt + clippy `-D warnings` +
  nextest, snapshots `insta` compris), puis build des deux binaires musl et contrôle
  `file … | grep "statically linked"`, artifacts publiés.
- NixOS : `nixosModules.default` (`nixos-module.nix`) = option `programs.dashtop` (`enable`,
  `package`, `stylix`) : `enable` met le binaire dans le PATH, `stylix` écrit la palette Stylix dans
  `/etc/dashtop/config.toml`. Namespace `programs.*` et non `services.*` : **le module ne déclare
  aucun service systemd, aucun utilisateur dédié** — le TUI est une appli lancée à la main, l'export
  se demande à la main (`dashtop --json`).
- README : install, groupes requis (`docker`, `wheel`/`systemd-journal`), export `--json`,
  limites connues.

## Jalons

| | Contenu | Critère d'acceptation |
|---|---|---|
| **v0** | header hôte + liste triable/filtrable services & containers avec CPU/RAM/uptime, nav clavier, thèmes en config, matrice de dégradation | démarre sans paniquer sans Docker et sans systemd |
| **v1** | code de sortie, OOM et redémarrages portés sur la carte, logs à la demande (journalctl / `container_logs`) | ouvrir un log ne dégrade pas le framerate |
| **v1.5** | graphes braille avec historique, dégradés, barres par cœur, sélecteur de thème en direct | rendu stable en 80×24 et en 200×50 |
| **v2** | packaging crane + musl en CI, module NixOS, export `--json`, souris, GPU (`nvml-wrapper`, exige `libnvidia-ml` sur l'hôte) | binaire musl exécutable sur une Debian/Alpine vierge |

## Hors scope (volontairement)

K8s/k3s, mode distant (SSH/agent), plugins, actions d'écriture sur les services, hot-reload de la
config, support complet cgroup v1, base de stockage historique.

## Risques connus

- **Privilèges** : journaux système et `docker.sock` exigent des groupes spécifiques. Sans eux
  l'app tourne mais ampute — c'est la source n°1 de « bug » rapporté, donc affiché à l'écran.
- **Compteurs cumulatifs** : un CPU % calculé dans l'UI est faux. Test de delta obligatoire.
- **Volume** : 300 containers → trier/limiter avant rendu, pas de `Chart` par entité.
- **cgroup v1** : les statistiques systemd ne sont pas devinées ; le statut est dégradé. Les
  candidats Docker/Podman restent des heuristiques non validées sur parc réel, seulement si
  `/proc/<pid>/cgroup` est indisponible.
- **Processus** : `USER_HZ = 100` est une hypothèse codée en dur pour les ticks de `/proc`.
  Le coût de la collecte `/proc` n'a pas été mesuré sur un parc réel ; un PID illisible ou sans
  `VmRSS` est omis et la source est marquée `Degraded` plutôt que d'inventer une valeur.
- **GPU** : hors périmètre « pur Rust », dépend de la config de l'hôte.
