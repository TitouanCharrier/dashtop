# dashtop

Dashboard TUI, en lecture seule, des **services systemd**, des **containers Docker/Podman** et des
**processus Linux** d'un serveur : CPU, RAM, état, uptime, redémarrages, incidents et logs à la
demande. Les processus sont épinglables, sans logs. Inspiré de btop/bashtop, pensé pour un serveur
headless. Spec : [`Architecture.md`](Architecture.md).

```
dashtop            # l'écran
dashtop --json     # un échantillon sur stdout, pour scripter
```

## Installer

```bash
nix run .#dashtop                       # depuis le dépôt
nix build .#dashtop                     # ./result/bin/dashtop
cargo install --path .                  # cargo, dans $CARGO_HOME/bin
```

Binaire **musl statique** (aucune lib C à poser, fonctionne sur une Debian/Alpine vierge) :

```bash
nix build .#packages.x86_64-linux.dashtop-musl     # ./result/bin/dashtop
nix build .#packages.aarch64-linux.dashtop-musl    # sur un hôte aarch64 (la CI : ubuntu-24.04-arm)
```

En CI (`check & distribute`), les deux binaires sont publiés en artifacts.

### Depuis l'arbre, sans rien installer

L'app n'est pas dans les paquets : elle se lance depuis le dépôt.

```bash
nix develop          # puis : cargo run, cargo run -- --json, cargo nextest run
nix build .#dashtop  # ./result/bin/dashtop ; .#packages.x86_64-linux.dashtop-musl = binaire statique
just run             # cargo run
```

## Groupes et privilèges

C'est la source n°1 de « ça n'affiche rien ». dashtop démarre toujours, et **écrit à l'écran** ce
qui lui manque — il ne panique jamais sur un socket absent.

| Ce que vous voulez lire | Ce qu'il faut |
|---|---|
| Services systemd (état, uptime, redémarrages) | accès D-Bus système : rien de plus sur un poste desktop ; à distance, groupe `wheel` (sudo) |
| Logs du journal système (`journalctl`) | groupe `systemd-journal` |
| Containers Docker | groupe `docker` (ou accès `/var/run/docker.sock`) |
| Containers Podman | `systemctl --user start podman.socket` (rootless) ; le socket est trouvé seul dans `$XDG_RUNTIME_DIR/podman/podman.sock` |

```bash
sudo usermod -aG docker,systemd-journal $USER   # puis reopening de la session
systemctl --user start podman.socket            # Podman rootless
```

## Configuration

`$XDG_CONFIG_HOME/dashtop/config.toml`, tout optionnel, `/etc/dashtop/config.toml` en repli (c'est
là que le module NixOS écrit). Une clé de travers = défauts + un `tracing::warn` dans le journal,
jamais un refus de démarrer.

```toml
interval = 1.0
theme = "catppuccin-mocha"      # voir la liste ci-dessous, ou un nom de [themes]
sort = "cpu"                    # cpu | ram | name | uptime | status | restarts
limit = 200                      # lignes rendues, toutes sources confondues
icons = false                   # glyphes Nerd Font dans l'en-tête, repli ASCII par défaut

# Thèmes livrés, les palettes de bashtop : catppuccin-mocha (défaut), default_black, flat-remix,
# flat-remix-light, greyscale, gruvbox_dark, monokai, nord, solarized_dark, whiteout. `t` les
# parcourt dans cet ordre. Couleurs vraies si `COLORTERM=truecolor`, sinon 3 paliers ANSI.

[themes.stylix]                 # palette Stylix, écrite par le module NixOS
base = "nord"                   # palette de départ pour les champs laissés de côté
bg = "1e1e2e"                   # base00 ; chaîne vide = couleur du terminal
ink = "cdd6f4"                  # base05
muted = "45475a"                # base03
accent = "89b4fa"               # base0D
selected = "313244"             # base02
good = "a6e3a1"                 # base0B
warn = "f9e2af"                 # base0A
bad = "f38ba8"                  # base08

[sources]
systemd = true
docker = true
podman = true                 # collecté par défaut ; source affichée « podman »
process = true                # processus Linux via /proc, activé par défaut
[sources.docker_config]
socket = "/var/run/docker.sock"
podman_socket = "/run/user/1000/podman/podman.sock"   # rootless ; /run/podman/podman.sock en rootful
```

CLI devant la config : `--config`, `--theme`, `--interval`, `--source systemd|docker|podman`, `--json`.
Ces sélecteurs désactivent aussi `process` ; `process = false` dans `[sources]` retire `/proc`.
Journal de dashtop : `$XDG_STATE_HOME/dashtop/dashtop.log`.

## Clés

`q` quitter · `↑↓` (ou `j`/`k`) carte en dessous · `←→` (ou `h`/`l`) colonne · `g`/`G`
première/dernière carte · `/` rechercher et épingler · `d` désépingle tout · `Entrée` épingle dans la
recherche, ouvre la carte en grand · `Échap` ferme · `s` tri (l'ordre du prochain `/`) · `t` thème (le
pied liste les thèmes tant que `t` est pressé) · `r` rafraîchir · `?` aide.

**Carte en grand** (`Entrée`) : la carte sélectionnée occupe tout l'écran sous le header, les autres
sont effacées. `j`/`k` ligne par ligne, `g`/`G` haut/bas du flux, `/` chercher dans les logs, `n`/`N`
correspondance suivante et précédente, `h`/`l` changer de carte sans fermer, `Entrée` ou `Échap` refermer.

## Cartes épinglées

Vue unique : les cartes épinglées, en grille dynamique — une carte ne descend pas sous 40 colonnes sur
10 lignes. La grille remplit les **rangées d'abord** : la hauteur donne le nombre de rangées, la carte
suivante se pose en dessous de la précédente, à toute la largeur ; les colonnes viennent quand les
rangées sont pleines, dans la limite de la largeur. Deux cartes sont donc l'une sur l'autre à pleine
largeur, pas côte à côte à la moitié. Ce qui ne tient pas est sur la page suivante, la page suit la
carte sélectionnée (`↑↓` pour la changer, `g`/`G` première et dernière), et le bas de l'écran l'annonce
(`page 1/2 · 6 cartes sur 8`).

`/` ouvre la zone de recherche avec tous les services, containers et processus
de la machine, le filtre se tape directement, `Entrée` épingle la ligne courante (`*` = déjà épinglé),
`Échap` referme. Les lignes de la recherche sont prises du tri **au moment du `/`** et ne bougent pas
tant que la zone est ouverte : les échantillons suivants changent les valeurs à l'écran, pas les
positions sous le curseur. Les lignes affichent le nom (commande et PID pour un processus), l'état,
le CPU et la RAM. Aucune limite sur le nombre de cartes épinglées, `d` vide l'écran.

Le nom des services s'affiche **sans son extension** : `nginx`, pas `nginx.service` (les deux
sources sont affichées côte à côte, `nginx · systemd` et `nginx · docker` ne se confondent pas ; la
source sert bien à journalctl et au cgroup, et les épinglages écrits avec l'extension sont repris).

L'ordre des cartes épinglées est écrit dans `~/.local/state/dashtop/layout.toml` à chaque `l` et `d`, et
l'ouverture suivante démarre dessus. Pas dans `config.toml` : celui-là s'écrit à la main, l'app n'y
touche jamais.

```
╭ nginx · systemd · Running ────╮
│ █▄  █ cpu  12.5%  ram 35.0Mi │
│ █▀▄ █ net non mesuré  pids 4  │
│ █  ▀█ io  2.1Ki/s             │
│  cpu  ⣀⣀⣰⣸⣼⣿⣿⣿⣀⣰⣸⣼⣿⣿⣿⣦⣄⣀⣰⣸⣼⣿⣀ │
│  net  ⣀⣀⣀⣠⣰⣰⣰⣼⣼⣼⣾⣿⣿⣿⣶⣴⣰⣀⣠⣰⣸⣀ │
│  io   ⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀ │
│───────────────────────────────│
│  nginx[8123]: worker process  │
╰───────────────────────────────╯
```

Les cadres sont **arrondis** (`╭ ╮ ╰ ╯`), comme bashtop. **La bordure d'une carte porte la couleur
de son état** : verte en service, jaune en démarrage, rouge arrêté/sorti/échoué. La carte **sélectionnée**
se reconnaît à sa **bordure double** (`╔ ╗ ╚ ╝`) à pleine couleur, les autres restent arrondies et
**estompées** — la sélection ne dépend d'aucune couleur, elle se voit aussi en noir et blanc.

L'ascii art d'une carte est **son nom entier** en demi-blocs (`▀ ▄ █`) : 5 points de large sur 6 de
haut par signe, en 5 colonnes de terminal sur 3 rangées, avec une case de marge à sa gauche
(`nginx` → `█▄  █ ▄▀▀▀▀ …` = « ng »). Le nom s'arrête à la dernière signe complète de la largeur de la
carte — la carte agrandie (`Entrée`) le prend en entier, le titre le donne toujours en clair. Tracés
dessinés à la main sur une grille 5×6, dans l'esprit de `smbraille.tlf` (TOIlet, Sam Hocevar, WTFPL) :
36 glyphes plus les séparateurs `.`, `-`, `_`, aucune table de mots-clés à tenir, et des pleins quelle
que soit la police.

**La couleur de l'art est celle de l'état** : vert en service, jaune en démarrage, rouge arrêté, sorti
(`Exited`) ou échoué ; le titre de la carte porte la même couleur.

Le réseau n'existe pas par service systemd : la carte l'écrit (`non mesuré`) au lieu d'inventer un
chiffre — le cgroup n'a pas de compteur réseau, et systemd n'en attache (BPF, compteurs
`IPIngressBytes`/`IPEgressBytes`) que sur les unités qui demandent `IPAccounting=yes` ; dashtop ne les
lit pas. Le réseau des containers vient de l'API Docker/Podman : il manque quand le socket est fermé. Un
compteur que la source ne mesure pas garde **sa rangée de graphe en place, grise**, marquée
`non mesuré` : jamais des points à 0, et jamais une carte qui change de hauteur selon l'entité. Les logs de **toutes** les cartes épinglées se lisent à l'ouverture, la carte sélectionnée en
premier (4 lectures de journal en parallèle maximum) ; il n'y a pas à passer sur chaque carte. Les
lignes sont encadrées d'une case de marge de chaque côté, comme les graphes. Les cartes de processus
affichent CPU/RAM et l'état, mais leurs logs sont désactivés et aucune lecture n'est lancée.

## NixOS

Le module n'existe pas dans nixpkgs : il vient du flake. Tester sans installer : `nix run .#dashtop`.

```nix
# flake.nix de la machine
inputs.dashtop.url = "github:TitouanCharrier/dashtop";   # ou "git+file:///chemin/vers/dashtop" (arbre propre)
# `github:…` = shorthand de `git+https://…`. **Pas** `https://github.com/TitouanCharrier/dashtop` :
# une URL https est téléchargée comme une archive, Nix reçoit la page HTML de GitHub et refuse
# (« Failed to open archive (Unrecognized archive format) »).

# configuration
{ inputs, config, pkgs, lib, ... }:
{
  imports = [ inputs.dashtop.nixosModules.default ];
  programs.dashtop = {
    enable = true;                                # le binaire dans le PATH
    # Le paquet du SYSTEME de la machine, jamais un nom de systeme écrit à la main :
    # sur un serveur aarch64, packages.x86_64-linux refuse de build (« platform mismatch »).
    package = inputs.dashtop.packages.${pkgs.system}.dashtop;   # OBLIGATOIRE : pkgs.dashtop n'existe pas
    stylix = true;                              # palette Stylix comme thème (défaut : false)
  };
  # Logs du journal + socket Docker : les deux portes qui amputent l'affichage sans ces groupes.
  users.users.titouan.extraGroups = [ "systemd-journal" ]
    ++ lib.optional config.virtualisation.docker.enable "docker";
}
```

**`programs.dashtop`, pas `services.dashtop`** : dashtop est une appli de terminal lancée à la main,
pas un daemon. Le module n'apporte **que deux choses** : `enable = true` met le binaire dans le PATH
(`environment.systemPackages`), `stylix = true` écrit `/etc/dashtop/config.toml`. Pas de service
systemd, pas d'utilisateur `dashtop`, pas de `logFile` : l'export horodaté se demande à la main
(`dashtop --json` dans un cron, un script, un `watch`).

Sans le module, pour avoir seulement la commande :
`environment.systemPackages = [ inputs.dashtop.packages.${pkgs.system}.dashtop ];`.

### Thème Stylix

```nix
{ inputs, pkgs, ... }:
{
  imports = [ inputs.dashtop.nixosModules.default ];

  stylix.enable = true;
  stylix.base16Scheme = "${pkgs.base16-schemes}/share/themes/gruvbox-dark-hard.yaml";

  programs.dashtop = {
    enable = true;        # le binaire dans le PATH
    stylix = true;        # palette du thème système comme thème dashtop
    package = inputs.dashtop.packages.${pkgs.system}.dashtop;
  };
}
```

`stylix = true` écrit `/etc/dashtop/config.toml`, thème nommé `stylix` :

| rôle dashtop | base16 | | rôle dashtop | base16 |
|---|---|---|---|---|
| `bg` fond des panneaux | `base00` | | `good` service actif | `base0B` |
| `ink` texte | `base05` | | `warn` en cours / instable | `base0A` |
| `muted` texte discret | `base03` | | `bad` échoué | `base08` |
| `accent` titres, raccourcis | `base0D` | | `selected` ligne sélectionnée | `base02` |

- Stylix doit être **activé au niveau système** (`stylix.enable = true`) : la palette est lue dans
  `config.lib.stylix.colors`. Stylix côté home-manager seul ne donne rien, dashtop garde alors les
  couleurs du terminal.
- Dashtop lit `$XDG_CONFIG_HOME/dashtop/config.toml`, puis `/etc/dashtop/config.toml` en repli : un
  `theme = "nord"` dans ta config utilisateur **gagne** sur Stylix. `dashtop --theme stylix` force le
  thème sans rien écrire.
- Après `nix run .#switch-to-configuration switch` (ou `nixos-rebuild switch`), `cat
  /etc/dashtop/config.toml` montre la palette injectée. `t` affiche le thème courant, le nom
  affiché est `stylix`.

## Export JSON

```bash
dashtop --json | jq '.entities[] | select(.status=="Failed") | .name'
```

Une ligne, un échantillon : `published` (époque Unix), `host`, `entities`, `sources` (avec la raison
de chaque source absente). `dashtop` n'ouvre pas de terminal dans ce mode.

## Limites connues

- **Lecture seule** : dashtop ne démarre et n'arrête rien.
- **Ouverture** : le premier échantillon est collecté sans attendre l'interval, et la sonde
  `journalctl` ne bloque pas le premier rendu — les cartes épinglées se peuplent dès le premier
  échantillon. Le CPU % d'une entité reste `0.0` jusqu'au second.
- CPU % = delta de compteurs cumulatifs entre deux échantillons ; le premier tick d'une entité
  affiche 0.0, c'est normal.
- Collecte séquentielle par source : au-delà de ~300 containers, le timeout de 900 ms du tick
  coupe la source (`Degraded: timeout`) — l'écran reste lisible, l'état est affiché.
- Logs = `journalctl` en subprocess borné (200 lignes, 5 s), tué quand la zone de logs se ferme ;
  podman via son socket API.
- **Réseau et écriture d'un container** : ils viennent de l'API `stats` du daemon. Podman n'en
  renvoie pas les champs Docker → pour un container Podman ces deux compteurs restent
  `non mesuré`, et le journal le dit **une fois par container** (pas à chaque tick). CPU et RAM
  viennent du cgroup, Podman rootless compris : `…/user@<uid>.service/user.slice/libpod-<id>.scope/container`,
  ce qui demande `XDG_RUNTIME_DIR`, donc de tourner dans la session de l'utilisateur.
- Fenêtres bornées par conception : événements Docker sur 60 s (20 max). Un crash vu il y a plus
  longtemps ne s'affiche pas.
- **Processus Linux** : la source `/proc` utilise `USER_HZ = 100` pour les ticks. Son coût de
  collecte n'a pas été mesuré sur un parc réel ; un PID illisible ou sans `VmRSS` est omis et la
  source est marquée `Degraded` plutôt que d'inventer une valeur. Les logs de processus sont désactivés.
- cgroup v1 : RAM/CPU du seul processus principal (repli `/proc`), pas la somme de la cgroup.
- Pas de Kubernetes, pas de GPU, pas de souris, pas d'historique persistant : voir « Hors scope ».

## Une machine n'a souvent qu'une seule source

C'est le chemin normal : chaque source absente s'écrit en haut de l'écran avec la raison et la
commande qui la répare (`podman rootless : systemctl --user start podman.socket`). Pour n'afficher
que ce qui tourne ici, sans les lignes de dégradation des autres :

```bash
dashtop --source podman     # | systemd | docker
```
