# Audit de dashtop — correctifs revérifiés

Audit initial du 29/12/2026 sur le commit `780e4dd`. Correctifs appliqués et commités le 30/12/2026.
Le chantier processus suivant part de `f7ec81c` ; le code et les tests sont commités dans `2284091`.

Périmètre : relecture statique du code Rust, des tests, de la configuration et de la
documentation, puis exécution de la suite de tests. Aucun daemon Docker/Podman ou systemd réel,
aucun terminal hostile, NFS ou charge système n'a été validé.

## Verdict

Les correctifs de justesse demandés ont été appliqués et revérifiés : identification des sources,
absence de compteurs inventés, épinglages stables avec migration des layouts anciens,
conservation des derniers échantillons, delta CPU avant troncature, chemins cgroup exacts
prioritaires et Unicode complet. Le diff de travail contient aussi les protections de chemins,
du journal et des logs déjà présentes.

Les limites restantes sont explicites : les candidats cgroup Docker/Podman restent un repli
heuristique lorsque `/proc/<pid>/cgroup` est indisponible ; si le fichier du PID est lisible mais
ne donne pas de chemin v2 valide, aucun repli deviné n'est utilisé. La limite globale peut encore
exclure du rendu une carte épinglée, et les séries, compteurs et logs conservent leur clé `unit`
existante. Les chantiers de design « inspection avant limit » et « cache positions() » n'ont pas
été entrepris.

## Chantier processus — 30/12/2026

- `Kind::Process` réutilise le modèle unique `Entity` (`src/source/mod.rs:20`). La source
  `src/source/process.rs` lit `/proc/<pid>/stat`, `status` et `cmdline` sans dépendance nouvelle ;
  l'identité stable est `pid:starttime`, et la clé d'épinglage est `process:pid:starttime`.
- La source est activée par `[sources] process = true` et branchée dans `sources()`
  (`src/lib.rs:53`). Le delta CPU est calculé avant la limite, y compris pour un compteur nul
  (`src/collector.rs:49`).
- La vue `/` affiche nom/commande, état, CPU et RAM, puis réutilise les cartes et les séries
  existantes (`src/ui/mod.rs`). Les logs de processus sont désactivés : `logs_open` reste vide,
  aucune lecture en arrière-plan n'est lancée et la carte affiche un message explicite.
- Vérification de la suite complète : **187 tests réussis** (170 librairie, 1 JSON, 15 rendu,
  1 snapshot). Un export JSON sur la machine courante a montré 7 processus et `process Ready` ;
  cela ne valide pas un parc réel. Le coût de collecte `/proc` n'a pas été mesuré.
- Limites : `USER_HZ = 100` est une hypothèse codée en dur. Un PID illisible ou sans `VmRSS` est
  omis et la source est marquée `Degraded`, sans valeur inventée. Aucun terminal hostile, NFS,
  daemon Docker/Podman/systemd réel ou permission `/proc` hostile n'a été validé.

## Vérifications effectuées

- Baseline avant le chantier processus : `cargo test --all-features` : **178 tests réussis,
  0 échec** — 162 tests de librairie, 1 test JSON, 14 tests de rendu et 1 test de snapshot.
- `git diff --check` : aucune erreur d'espace ou de fin de ligne.
- `cargo fmt --check` et `cargo clippy` n'ont pas pu être exécutés : les sous-commandes sont
  absents de cet environnement.
- La baseline avant correctifs était de 168 tests réussis. Les tests ajoutés ou étendus couvrent
  Unicode, l'épinglage stable et sa migration, le dernier échantillon, le delta avant limite,
  l'intervalle, les liens symboliques, la lecture bornée, `ControlGroup` absolu/traversal et le
  cgroup exact du PID d'un container.

## 1. Constats initiaux et correctifs

### 1.1 Les conteneurs Podman listés étaient étiquetés `docker` — corrigé

`DockerSource::collect_one` transmet désormais `self.name` à `entity`. Les entités listées et
inspectées portent donc `docker` ou `podman` selon la source, y compris pour le choix du socket
dans `logs::socket_for`. Les événements utilisaient déjà cette source.

### 1.2 Un réseau non mesuré était transformé en zéro mesuré — corrigé

`entity` utilise `net_bytes(api)` sans repli `cgroup.map(|_| 0)`. Si l'API ne fournit pas de
compteur réseau, `net_bytes` reste `None` et l'UI continue à afficher « non mesuré ».

### 1.3 Les épinglages étaient indexés par nom affiché — corrigé pour les épinglages

Les nouvelles entrées utilisent `pin_key = source:unit`. `App::apply` migre les alias anciens
dès que les entités sont connues : un alias non ambigu devient une clé stable ; si un ancien nom
correspond à plusieurs entités, toutes les correspondances sont épinglées plutôt que de choisir
arbitrairement la première. La migration marque `layout_dirty`, et la boucle écrit `layout.toml`
après le snapshot. `read_pins` ne retire plus `.service`. `rows` résout d'abord la clé stable,
puis les alias ; `toggle_pin` et `is_pinned` utilisent la même priorité. Les index évitent le
produit cartésien pins × entités.

Les séries, compteurs et logs conservent leur clé `unit` existante ; aucune migration de ces
structures n'a été faite dans ce correctif.

### 1.4 Un timeout supprimait les entités de la source — corrigé

Le collecteur conserve un dernier `Vec<Entity>` par source. Un timeout, ou une liste vide avec un
statut `Degraded`, réutilise ce dernier échantillon au lieu de renvoyer une liste vide. Le dernier
pourcentage CPU est conservé sur ce chemin. Le test `source_lente_garde_dernier_echantillon`
vérifie ce comportement.

### 1.5 La limite excluait une entité avant son delta CPU — corrigé pour les compteurs

`update_cpu_delta` est appelé sur chaque échantillon complet de source avant le tri et la
troncature. L'ensemble `seen` est construit avant la limite, donc `rates.prev` ne purge pas les
compteurs des entités simplement exclues de l'affichage. La limite globale reste une borne de
rendu ; elle ne garantit pas qu'une carte épinglée exclue sera affichée.

### 1.6 Chemins cgroup devinés et repli sur un PID — corrigé pour les chemins fournis

Systemd lit `UnitProps.ControlGroup` et le normalise avec `control_group_path` : un chemin absolu
est rebasé sous `cgroup_root`, et un traversal `..` est refusé. Si le chemin est vide ou invalide,
aucune statistique n'est inventée ; les candidats devinés et le repli `/proc/<MainPID>` ne sont
plus utilisés par cette source.

Docker/Podman lisent `/proc/<pid>/cgroup` (`0::`) via `container_stats` et utilisent ce chemin exact
en priorité. Si le fichier du PID est lisible mais ne fournit pas de chemin v2 valide, aucun
candidat deviné n'est utilisé. Si `/proc` est indisponible, `container_candidates` reste un repli
heuristique ; son exactitude sur une machine réelle n'a pas été mesurée.

### 1.7 Recherche insensible à la casse limitée à un caractère Unicode — corrigé

`name_contains` parcourt `flat_map(|c| c.to_lowercase())`, donc les mappings Unicode de plusieurs
caractères sont pris en compte sans allocation par entité. Les tests couvrent notamment `İ` et son
mapping minuscule.

## 2. Risques de robustesse et de sécurité

### 2.1 Écritures suivant les liens symboliques — protections ajoutées

`write_no_follow`, `open_append_no_follow` et `open_read_no_follow` appliquent `libc::O_NOFOLLOW`
à l'ouverture. Le journal, son trim et le fichier temporaire du layout utilisent ces helpers. Un
test vérifie qu'un lien symbolique final est refusé et que sa cible n'est pas modifiée.

La protection porte sur le dernier composant ; les répertoires parent symboliques ne sont pas
audités comme une protection contre toutes les attaques de chemins.

### 2.2 Base de journal relative — corrigé

`log_dir` et `log_path` retournent `Option<PathBuf>` et refusent une base vide ou relative. `main`
refuse de démarrer avec un chemin d'état invalide au lieu d'écrire dans le répertoire courant.

### 2.3 Journal borné seulement au démarrage — corrigé

`LogWriter` vérifie la taille à chaque écriture et appelle `trim_log` au-delà de 8 MiB. La rotation
conserve la fin du journal et saute la première ligne coupée.

### 2.4 Intervalle non fini ou non borné — corrigé

`clamp_interval` borne les valeurs finies à `[0,05 s ; 86400 s]` et remplace NaN/infinis par 1 s.
Les tests couvrent les valeurs invalides et les bornes.

### 2.5 Panic en mode `--json` écrivant sur stdout — corrigé

`install_panic_hook(log, terminal)` ne restaure le terminal que lorsque `terminal` vaut vrai.
`main` passe `!args.json`, donc le mode JSON n'émet pas de séquence de restauration sur stdout.

### 2.6 `journalctl` résolu via `PATH` — corrigé

`logs::run` essaie uniquement `/usr/bin/journalctl`, `/bin/journalctl` et
`/run/current-system/sw/bin/journalctl`, sans résolution via `PATH`.

## 3. Bornes de ressources et lectures de logs

### 3.1 Sortie de `journalctl` et logs de container non bornés en mémoire — corrigé

La sortie standard et l'erreur standard de `journalctl` sont lues en parallèle avec une limite de
1 MiB chacune (un octet supplémentaire sert à détecter le dépassement), sous un timeout global. Les
logs de container sont consommés pendant le stream avec les bornes `MAX_LINES` et `MAX_BYTES` ;
la lecture s'arrête dès que la borne est atteinte.

### 3.2 Pool de logs sans clé en vol — corrigé

La boucle suit les unités en vol dans un `HashSet` jusqu'à la réception du résultat. Le pool
conserve `(unité, JoinHandle)` et ne relance pas une lecture dont le résultat est encore en vol.
La limite de quatre lectures reste en place.

## 4. Documentation et limites

- `Architecture.md` a été resynchronisé : `futures-util` et `libc` sont listés, `palette` et
  `thiserror` sont retirés, et les comportements de cgroup, logs, épinglages et journal sont mis à
  jour.
- Les coûts systemd/Docker/hôte déjà listés dans l'audit initial ne sont pas présentés comme des
  gains mesurés.
- Les tests ne valident pas un vrai systemd, Docker, Podman, NFS ou terminal. Les risques
  conditionnels liés aux privilèges et aux chemins parent symboliques restent à reproduire avant
  d'être qualifiés d'exploitabilité démontrée.
