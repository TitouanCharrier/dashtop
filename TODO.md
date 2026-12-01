# Todolist — dashtop

Spec : [`Architecture.md`](./Architecture.md). Cases à cocher : les faire dans l'ordre.

## 0. Poser les bases
- [x] `Cargo.toml` (edition 2021, deps de la section « Dépendances ») + `src/main.rs` qui rend un frame vide
- [x] Boucle ratatui + `tokio::main` + channel `mpsc` snapshot → UI
- [x] Hook de panic : journal fichier + `disable_raw_mode` + restauration du terminal
- [x] `SIGINT`/`SIGTERM` propres, gestion `Resize`
- [x] Ajuster `flake.nix` : `+cargo-nextest +cargo-watch +just +cargo-machete`, `-alsa-lib -libnl -virglrenderer`
- [x] `justfile` : `check` = fmt + clippy `-D warnings` + nextest

> Écart assumé : le code vit dans `src/lib.rs` (pub) + `src/main.rs` (binaire mince), pour que
> `tests/render.rs` teste le vrai rendu. `futures` est ajouté aux deps (exigé par
> `crossterm::event::EventStream`, qui implémente `futures::Stream`).
>

## 1. Modèle & config
- [x] `Entity`, `Kind`, `Status`, `ExitInfo`, `SourceStatus`, `trait Source` (`src/source/mod.rs`)
- [x] `Snapshot` + anneau de séries dans `App`
- [x] `config.rs` : `config.toml` XDG, fusion CLI > config > défauts
- [x] Tests : config par défaut quand le fichier est absent / cassé

## 2. cgroup v2 (RAM + CPU)
- [x] `cgroup.rs` : détection v2 (`cgroup.controllers`), walker, `memory.current` / `cpu.stat` / `pids.current`
- [x] Mapping unité systemd ↔ chemin cgroup, et container ↔ chemin cgroup
- [x] Calcul du delta CPU depuis l'échantillon N-1 (dans `collector.rs`)
- [x] Repli cgroup v1 : VmRSS + `/proc/<pid>/stat`, source en `Degraded`
- [x] Tests fixtures : arbre cgroup simulé, test de delta (2 échantillons → valeur attendue)

## 3. Source systemd
- [x] Connexion D-Bus via `zbus` (lazy, avec timeout, indisponible = `Unavailable`)
- [x] Properties : `ActiveState`, `SubState`, `Result`, `ExecMainStatus`, `NRestarts`, `MainPID`, `ActiveEnterTimestamp`
- [x] Filtrage : unités service pertinentes (masque les `*.timer`/`*.mount` non demandés)
- [x] Test : parsing properties → `Entity` (fixture)

## 4. Source Docker / Podman
- [x] `bollard` sur socket UDS configurable, `containers/json` + `inspect`
- [x] CPU/RAM via `stats` (`stream=false`) si cgroup indisponible, avec delta
- [x] `State.ExitCode` / `OOMKilled` / `StartedAt` / `FinishedAt` → `ExitInfo`
- [x] Socket Podman dans la config + un test de connexion sur les deux
- [x] Test : JSON `containers/json` et `inspect` figés → `Entity`

## 5. v0 — liste lisible
- [x] Header hôte : load, CPU total + par cœur, RAM, swap, disque, uptime, état des sources
- [x] Liste : nom | statut | CPU% | RAM | uptime | redémarrages, tri `s`, limite `limit`
- [x] Clés : `q j k g G / Enter Tab s r t ?` — `Tab` et `h` retirés au bloc 10
- [x] Thème via `palette` + `theme.rs`, `--theme` > config
- [x] Matrice de dégradation affichée à l'écran (les 6 lignes du tableau)
- [x] Critère : démarre et rend sur une machine **sans** Docker **et sans** systemd

## 6. v1 — incidents & logs
- [x] `logs.rs` : `journalctl -u X -n 200 -o json` subprocess borné + timeout, tué à la sortie du panneau
- [x] Logs container : `container_logs` avec `tail`/`since`/`timestamps`
- [x] Onglet Incidents : exit code, OOM, restarts, flux `events` Docker (borné) — vue retirée au bloc 10
- [x] Poll `journalctl --since "5 min ago" -p warning` pour les unités suivies — retiré au bloc 10
- [x] Critère : ouverture d'un log ne dégrade pas le framerate
- [x] Tests `insta` : un snapshot par onglet (vide / plein / dégradé) — un par état depuis le bloc 10

## 7. v1.5 — look btop
- [x] Graphe braille (U+2800) de la série CPU/RAM de la sélection — panneau retiré au bloc 11, les
      sparklines braille restent dans les cartes
- [x] Thèmes = les 9 palettes de bashtop + catppuccin-mocha, `[themes.<nom>]` dans la config, cycle `t`
- [x] Dégradé par la teinte (chemin court du cercle chromatique) : l'interpolation RGB donne un beige ;
      3 paliers ANSI sur un terminal sans truecolor
- [x] Barres CPU par cœur — panneau retiré au bloc 11 (le header donne le total et le nombre de cœurs)
- [x] Sélecteur de thème en direct (`t`)
- [x] Icônes Nerd Font optionnelles + repli ASCII
- [x] Critère : rendu stable en 80×24 et 200×50

## 8. v2 — distribution
- [x] `flake.nix` : `packages.dashtop` via `crane`
- [ ] Build musl statique x86_64 + aarch64 (cross-compilation nixpkgs + `crt-static`, pas de
      `cargo-zigbuild` à installer) en CI
- [ ] CI : fmt + clippy `-D warnings` + nextest + snapshot
- [x] `--json` (export pour scripter)
- [x] Module NixOS (service + user/group) — retiré sur demande : le module ne fait que le thème
      (`stylix`, binaire dans le PATH), aucun service systemd et aucun utilisateur dédié
- [x] Module NixOS sous `programs.dashtop` (`enable`, `package`, `stylix`) et non `services.*` :
      `enable = true` est ce qui met le binaire dans le PATH, le nom du namespace ne peut plus se lire
      comme un daemon
- [x] Thème `stylix` : le module NixOS écrit `/etc/dashtop/config.toml` depuis `config.lib.stylix.colors`
      (fond, texte, accent, sélection, vert/jaune/rouge), config système lue en repli de `$XDG_CONFIG_HOME`,
      fichier produit vérifié en CI (`checks.stylix` = `cmp` des fixtures de la config)
- [x] README : install, groupes `docker` / `wheel`/`systemd-journal`, limites connues
- [ ] Critère : binaire musl exécutable sur une Debian/Alpine vierge

## 9. Accueil épinglable

- [x] `/` ouvre la zone de recherche : tous les services et containers de la machine, filtre tapé,
      flèches, `Entrée` épingle (sans borne : la grille défile par pages), `Échap` ferme
- [x] Ordre de la zone de recherche **gelé à l'ouverture** : les lignes sont prises des entités triées
      au moment du `/`, les échantillons suivants changent les valeurs à l'écran et ne déplacent rien
      sous le curseur ; `s` change le tri, le prochain `/` l'utilise
- [x] Écran d'accueil (`h`, écran de départ) : les cartes épinglées en grille (deux colonnes à 80
      colonnes), dans l'ordre
      d'épinglage ; `d` vide l'accueil ; une entité épinglée qui part laisse sa carte partir — `h` et la
      liste retirés au bloc 10, l'accueil est devenu le seul écran
- [x] Carte : ascii art = la première lettre du nom en points braille, 3 cellules sur 2 (case 16,
      remplace la table de mots-clés nginx/postgres/docker…), CPU %, RAM, pids, trois graphes
      braille (CPU, réseau, écriture disque), zone de logs
- [x] Compteurs réseau et écriture disque par entité (`io.stat`, `/proc/<pid>/io`, `networks` et `blkio`
      de l'API) : les octets/s sont la delta entre deux échantillons, `non mesuré` quand la source n'a
      pas le compteur (le réseau n'existe pas par service)
- [x] Logs : la carte sélectionnée est lue par la boucle (un seul subprocess), les autres cartes
      gardent les dernières lignes déjà lues, et se lisent en arrière-plan dès l'ouverture (case 16) ;
      `Entrée` agrandit les logs de la carte
- [x] Critère : accueil rendu en 60×18, 80×24 et 200×60 sans panic, grille de cartes bornée

## 10. Vue unique : les cartes

- [x] Retrait des vues Services / Containers / Incidents / Logs : seul écran = la grille des cartes
      épinglées (`Tab`, `h`, la liste et le panneau de détail disparaissent)
- [x] Le tri `s` ne porte plus que sur l'ordre de la zone de recherche
- [x] Statut, code de sortie, OOM, uptime et redémarrages portés sur le titre et les compteurs de la carte
- [x] Avertissements du journal (`journalctl -p warning`, 5 min) retirés avec la vue Incidents : les logs
      de la carte sélectionnée se lisent sur place, `Entrée` les agrandit
- [x] Clés : `q j k g G / Entrée d s r t ? Échap`
- [x] Critère : snapshots `insta` par état (vide / plein / dégradé), cartes puis logs agrandis

## 11. Écran allégé : les graphes dans les cartes

- [x] Panneau « cœurs » (barres de CPU par cœur) retiré : le header porte le CPU total et le nombre de cœurs
- [x] Panneau « graphe » de la sélection retiré : les seuls graphes de l'écran sont les trois sparklines
      de chaque carte (CPU, réseau, écriture disque)
- [x] Sparkline braille corrigée : la table de bits allumait les points 1-4 d'une colonne et les points
      9-10, hors de la cellule et non dessinés par la plupart des polices → illisible. Elle allume
      maintenant 7/5/3/1 à gauche et 8/6/4/2 à droite, du bas vers le haut, et le niveau maximal
      n'est plus ramené au point du bas
- [x] Header : le CPU et la RAM du processus dashtop (lu dans `/proc/self`) + jauge de RAM
- [x] Graphes des cartes en **aire braille remplie** (le modèle de btop : tous les points du bas jusqu'au
      niveau), dégradé du thème pris de la hauteur de chaque colonne
- [x] Critère : le header tient en 6 lignes et ses stats tiennent en 80 colonnes

## 12. Carte en grand, navigation et logs

- [x] `↑↓` (`j`/`k`) descendent d'**une carte**, `←→` (`h`/`l`) sautent une **colonne** (les rangées
      posées au rendu) : les flèches suivent la géométrie de la grille, pas un pas fixe
- [x] Taille minimale d'une carte (40 colonnes, 10 lignes) et grille dynamique **en priorité en
      rangées** : la hauteur donne les rangées (bornées au nombre de cartes), la carte suivante se pose
      en dessous à toute la largeur, les colonnes viennent après dans la limite de la largeur ; ce qui
      ne tient pas suit la carte sélectionnée, page par page, la dernière ligne de l'écran annonce la page
- [x] `Entrée` ouvre **la carte sélectionnée en grand** : les autres cartes sont effacées, le header est
      conservé, les graphes prennent 2 rangées par série ; `Entrée` ou `Échap` la referme
- [x] Navigation dans les logs de la carte en grand : `j`/`k` ligne par ligne, `g`/`G` en haut / en bas du
      flux, fenêtre bornée à `logs::MAX_LINES` (une fenêtre, pas un pager)
- [x] Recherche dans les logs : `/` ouvre la saisie, la ligne porteuse est surlignée, `n`/`N` suivent la
      correspondance suivante et précédente, le titre de la zone compte les correspondances
- [x] Règle de traits entre les graphes et les logs, dans la carte comme dans la carte agrandie
- [x] Couleur des points par **rangée** et non par colonne : un caractère braille ne porte qu'une seule
      couleur (comme btop), donc la teinte change d'une rangée à l'autre — vert en bas, orange au milieu,
      rouge en haut, colonne basse entièrement verte
- [x] Critère : 143 tests, fmt + clippy `-D warnings`, snapshots par état (cartes, carte en grand)

## 13. Les épinglages survivent à l'ouverture

- [x] `l` (et Entrée dans `p`) écrit l'ordre courant des cartes épinglées, `d` écrit le vide
- [x] Sauvegardé dans `~/.local/state/dashtop/layout.toml` : jamais dans `config.toml`, le fichier
      écrit à la main garde ses commentaires et ses réglages
- [x] À l'ouverture, les cartes épinglées reviennent dans l'ordre sauvegardé, sélection sur la première
- [x] `layout.toml` de travers, illisible ou absent = grille vide, un `tracing::warn` au journal,
      jamais de panique
- [x] Critère : 148 tests, fmt + clippy `-D warnings` ; écriture et relecture vérifiées à la main sur
      le vrai fichier (ordre de 2 puis 3, suppression, écriture vide après `d`)
- [x] L'ouverture se peuple **tout de suite** : le collecteur ne dort plus une intervalle avant son
      premier échantillon, et la sonde `journalctl` ne bloque plus le premier rendu (la ligne
      « journal : en cours » devient son résultat)
      - **Ce que je vois** : les cartes épinglées sont dessinées avec leurs chiffres dès le premier
        œil, pas ~1 s après.
      - **Ce que j'ai vérifié** : `dashtop --json` passe de 1,005 s à 0,003 s sur la même machine,
        avant/après ; test `le_premier_echantillon_nattend_pas_linterval` (interval de 30 s, snapshot
        exigé en moins de 2 s). 149 tests.
      - **Ce que je n'ai pas pu vérifier** : le rendu à l'œil sur un vrai terminal.

## 14. Le journal de la machine réelle

- [x] **Plus de `WARN … stats : missing field 'read'` à chaque tick** : la réponse `stats` de
      podman n'a pas les champs Docker que `bollard` exige, l'appel est donc un échec permanent.
      Il est journalisé **une fois par container**, pas à chaque tick, et dit ce qu'il coûte
      (« réseau et écriture non mesurés »).
      - **Ce que je vois** : le journal reste lisible ; la carte écrit `net non mesuré`.
      - **Ce qui casse si ce n'est pas fait** : 9 containers × 1 ligne par tick = le journal
        de l'outil devient du bruit, et la vraie panne s'y noie.
- [x] **CPU et RAM des containers podman lus dans leur cgroup** : les candidats comprenaient
      `app.slice/libpod-<id>.pod` (podman ≤ 3) et rien de l'emplacement de podman ≥ 4,
      `…/user@<uid>.service/user.slice/libpod-<id>.scope/container` — d'où l'appel à l'API. Le
      sous-cgroup `container/` est cherché avant le scope : c'est là que `cpu.stat` et
      `memory.current` comptent, le scope au-dessus reste à 0.
      - **Ce que j'ai vérifié** : test de lecture sur un arbre posé comme sur la machine ;
        149 tests, fmt + clippy `-D warnings`. L'emplacement est celui que podman documente
        (`podman inspect -f '{{.State.CgroupPath}}`).
      - **Ce que je n'ai pas pu vérifier** : ta machine. `find /sys/fs/cgroup -maxdepth 6 -name
        'libpod-*'` (dans ta session) doit rendre les scopes de tes containers ; si l'arborescence
        est ailleurs, la source retombe sur l'API et le warning une fois par container revient.

## 15. Panique à l'ouverture (machine réelle)

- [x] **`dashtop a paniqué : JoinHandle polled after completion`** : la sonde de journal, mise à
      côté du premier rendu pour que l'écran démarre vite, était repollée à chaque tour du loop.
      Tokio panique quand on repoll une tâche dont le résultat est déjà lu. La branche porte
      maintenant `if !probe.is_finished()` : le résultat est lu une fois, la branche se ferme.
      - **Ce que je vois** : dashtop s'ouvre, la ligne du header passe de « journal : en cours »
        à son résultat, et rien ne panique.
      - **Ce qui casse si ce n'est pas fait** : dashtop ne s'ouvre pas du tout, terminal rendu.
      - **Ce que j'ai vérifié** : contre-épreuve jouée — la garde retirée dans le test, le
        journal du test rend exactement `JoinHandle polled after completion` à `tokio/task/core.rs`,
        la ligne de ta panic ; la garde remise, 150 tests passent, fmt + clippy `-D warnings`.
      - **Ce que je n'ai pas pu vérifier** : `run` en entier sur un vrai terminal (la sandbox n'a
        pas de tty) : le test exerce la forme exacte de la boucle, pas la boucle elle-même.

## 16. Logs de toutes les cartes, marge et lettre (corrections demandées après usage)

Trois corrections demandées après usage, sur la carte elle-même :

- [x] Logs à l'ouverture : les logs de **toutes** les cartes épinglées s'affichent sans qu'on
      passe dessus une par une. La boucle lit la carte sélectionnée en priorité (le panneau vivant)
      et lance en arrière-plan une lecture par autre carte épinglée, 4 en parallèle maximum, une
      fois par carte. Un résultat arrivé remplit la carte concernée, ouverte ou non ; changer de
      sélection repart des lignes déjà lues au lieu d'un écran vide.
      - **Ce que je vois** : dashtop s'ouvre, chaque carte affiche ses lignes dès la première
        seconde (celle sous le curseur en premier), et « chargement des logs de X … » ne reste
        que le temps de la lecture.
      - **Ce qui casse si ce n'est pas fait** : la grille s'ouvre pleine de « Entrée sur cette
        carte », et il faut faire défiler toute la grille pour lire quoi que ce soit.
      - **Ce que j'ai vérifié** : une lecture d'une carte non sélectionnée remplit sa carte et ne
        touche pas le panneau ouvert ; passer sur cette carte affiche aussitôt les lignes en cache.
        Le plafond de 4 lectures garde un `journalctl` à la fois, jamais un par frame.
- [x] Marge d'une case avant et après les lignes de log, carte petite comme carte agrandie : les
      lignes ne touchent plus la bordure.
      - **Ce que je vois** : une case libre entre le `│` de la carte et la première colonne de
        texte, à gauche comme à droite.
      - **Ce qui casse si ce n'est pas fait** : les logs collent au cadre, le texte se lit mal et
        déborne sur la carte voisine dans la grille.
- [x] Ascii art = la première lettre du nom de l'entité en demi-blocs (`▀ ▄ █`), 5 colonnes de large
      sur 3 rangées, soit 5 points de large sur 6 de haut, avec une case de marge à sa gauche et une
      au-dessus (`nginx.service` → `█▄  █`, `grafana` → `▄▀▀▀▀`, `1password` → ` ▄█  `), tracés à la
      main sur une grille 5×6 dans l'esprit de `smbraille.tlf` (TOIlet, Sam Hocevar, 2006, licence
      WTFPL). La table de mots-clés (nginx, postgres, docker, grafana, 24 entrées) et son repli
      engrenage/caisson sont supprimés, ainsi que leur test. Une lettre hors table (accents,
      cyrillique) affiche `?`.
      - **Ce que je vois** : une lettre pleine, sans points, dans 5 colonnes sur 3 rangées, décalée
        d'une case à droite et d'une case vers le bas ; la tête de carte passe de 3 à 4 rangées, la
        carte prend une ligne de plus et les compteurs gardent les colonnes restantes.
      - **Ce qui casse si ce n'est pas fait** : rien ; la table restait muette pour 90 % des noms
        (`geth`, `home-assistant`, `vault`).
- [x] Critère : 154 tests, fmt + clippy `-D warnings`, snapshots `insta` à jour

## 17. Marge du dessus retirée, marge autour des graphes

- [x] Lettre sans marge au-dessus : la tête de carte revient à 3 rangées, la lettre colle au haut
      de la carte ; la marge d'une case à sa gauche reste.
- [x] Graphes encadrés d'une case de marge à gauche (devant les labels `cpu`, `net`, `io`) et à
      droite, dans la carte comme dans la carte agrandie, comme les logs.
- [x] Test `les_graphes_ont_une_case_de_marge` ; README et Architecture alignés.
- [x] Critère : 152 tests, fmt + clippy `-D warnings`, snapshots `insta` à jour

## Différé (v2+)

- [ ] GPU via `nvml-wrapper` (exige `libnvidia-ml` sur l'hôte)
- [ ] Support souris
- [ ] Actions restart/stop — flag + confirmation, seulement si besoin réel
