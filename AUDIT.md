# Audit de dashtop — relecture revérifiée

Audit du 29/12/2026, sur le commit `780e4dd`.

Périmètre : relecture statique du code Rust, des tests, de la configuration, de la documentation et des fichiers de packaging. Seul `AUDIT.md` a été modifié ; aucun correctif du code source n'a été appliqué.

## Verdict

Le collecteur lit les statistiques systemd, Docker et Podman ; la boucle UI ne refait pas ces échantillons, mais lance les lectures de logs. Le programme écrit cependant des fichiers d'état (`layout.toml` et `dashtop.log`). Les tests passent, mais plusieurs valeurs affichées, clés d'épinglage et lectures de logs peuvent être incorrectes.

Les priorités sont : la source Podman étiquetée `docker`, le réseau fabriqué à zéro, les épinglages indexés par nom, la perte des entités après timeout et la limite appliquée avant le delta CPU.

Les anciennes mesures de CPU, RSS, threads, nombre de crates, taille du binaire et gains chiffrés ne sont pas reprises : elles n'ont pas été revérifiées sur ce commit.

## Vérifications effectuées

- `cargo test --all-features` : **168 tests réussis, 0 échec** — 152 tests de librairie, 1 test JSON, 14 tests de rendu et 1 test de snapshot.
- `cargo fmt --check` et `cargo clippy` n'ont pas été validés : les sous-commandes `fmt` et `clippy` sont absents de cet environnement.
- Relecture statique uniquement : aucun daemon Docker/Podman réel, aucun terminal hostile et aucune charge systemd réelle n'ont été testés.
- L'ancienne affirmation d'injection terminal n'est pas confirmée par cette relecture et n'est pas présentée comme une faille démontrée.

## 1. Constats confirmés dans le code

### 1.1 Les conteneurs Podman listés sont étiquetés `docker`

**Fait confirmé.** `sources` construit bien une source nommée `podman` (`src/lib.rs:45-49`), mais `DockerSource::collect_one` appelle `entity` sans lui transmettre `self.name` (`src/source/docker.rs:86-123`). `entity` écrit alors `source: "docker"` en dur (`src/source/docker.rs:330-388`, notamment `:387`).

Les logs utilisent cette étiquette pour choisir le socket (`src/logs.rs:73-91`). Une entité Podman peut donc utiliser le socket Docker si Docker est activé, ou être refusée si Docker est désactivé, au lieu d'utiliser le socket Podman. Les titres de cartes et le picker affichent aussi cette source erronée (`src/ui/mod.rs:383-393`, `src/ui/mod.rs:718-730`).

Nuance : les entités issues du flux d'événements passent `self.name` à `event_entities`/`incident` (`src/source/docker.rs:182-186`, `src/source/docker.rs:199-267`) ; le défaut concerne les entités construites par `entity` à partir de `list_containers` et `inspect`.

### 1.2 Un réseau non mesuré est transformé en zéro mesuré

**Fait confirmé.** `net_bytes` ne lit que les compteurs réseau fournis par l'API (`src/source/docker.rs:309-316`). Or `stats` n'est demandé que lorsque `cgroup.is_none()` (`src/source/docker.rs:95-121`) : lorsqu'un cgroup est lisible, `api` vaut donc `None`. Puis `entity` exécute :

```rust
net_bytes(api).or_else(|| cgroup.map(|_| 0))
```

à `src/source/docker.rs:373`. Le résultat est `Some(0)` au lieu de `None`.

L'UI teste `is_some()` pour décider si le compteur est mesuré et dessine le graphe en conséquence (`src/ui/mod.rs:490-518`, `src/ui/mod.rs:531-545`, `src/ui/mod.rs:648-660`). Un container avec cgroup lisible peut ainsi afficher un débit réseau `0B/s` présenté comme mesuré, alors qu'aucun compteur réseau n'a été lu.

### 1.3 Les épinglages sont indexés par nom affiché, pas par entité stable

**Fait confirmé.** `pinned` est un `Vec<String>` de noms (`src/app.rs:60-70`). `rows` associe les noms à la première entité ayant ce nom (`src/app.rs:188-209`), et `toggle_pin` enregistre également le nom (`src/app.rs:218-230`). Le picker, lui, résout les lignes par `unit` (`src/app.rs:261-269`).

Si un service et un container portent le même nom affiché, une seule entité est résolue pour les cartes épinglées ; le marqueur du picker peut aussi marquer les deux par leur nom (`src/ui/mod.rs:718-724`). Les séries, compteurs et logs utilisent une autre clé, `unit` (`src/app.rs:150-180`, `src/app.rs:313-350`). Une clé stable devrait donc distinguer au moins la source et l'unité, avec une migration du layout existant.

Limite déjà annotée dans le code : `read_pins` applique `strip_service` à tous les épinglages (`src/layout.rs:76-83`). Un container dont le nom se termine par `.service` peut ainsi perdre son épinglage.

### 1.4 Un timeout supprime les entités de la source au lieu de conserver le dernier échantillon

**Fait confirmé.** À timeout, le collecteur fabrique `Vec::new()` et un statut dégradé (`src/collector.rs:90-103`). La fusion et `App::apply` remplacent alors les entités par le snapshot (`src/collector.rs:107-124`, `src/app.rs:133-148`). Les entités de la source expirée disparaissent ; les entités des autres sources restent.

Le timeout interne de systemd contient le commentaire « Le tour précédent reste affiché », mais retourne aussi `Vec::new()` (`src/source/systemd.rs:181-194`). Le test `source_lente_est_coupee_par_le_timeout` vérifie explicitement une liste vide après timeout (`src/collector.rs:375-405`). Aucun dernier échantillon de la source n'est conservé dans ce chemin.

### 1.5 La limite peut exclure une entité avant le calcul de son delta CPU

**Fait confirmé.** Chaque source est triée et tronquée avant `apply_cpu_delta` (`src/collector.rs:107-122`), puis la liste fusionnée est triée et tronquée une seconde fois (`src/collector.rs:123-124`). `apply_cpu_delta` ne met à jour que les entités présentes et ne conserve dans `rates.prev` que ces entités (`src/collector.rs:49-58`).

Une entité exclue avant le delta ne reçoit pas de nouveau pourcentage et perd son état de comparaison ; une entité exclue par la limite globale perd aussi son état après le delta. Une carte épinglée peut donc ne pas figurer dans les entités conservées. Le premier échantillon d'une entité à compteur cumulatif a encore `cpu_pct = 0` (`src/collector.rs:34-43`, `src/collector.rs:49-53`).

### 1.6 Les chemins cgroup sont devinés et le repli ne mesure qu'un PID

**Fait confirmé.** Pour systemd, les candidats sont seulement `system.slice/<unit>` et `user.slice/<unit>` (`src/cgroup.rs:33-39`). `UnitProps` ne contient pas `ControlGroup` (`src/source/systemd.rs:47-68`, `src/source/systemd.rs:261-271`). Si aucun candidat n'est lisible, le repli lit `/proc/<MainPID>` et retourne `pids = 1` (`src/cgroup.rs:153-180`, `src/source/systemd.rs:328-333`).

Une unité placée dans un sous-slice non deviné peut donc être représentée par les statistiques du seul PID principal, et non par celles du cgroup complet. Pour les containers, les chemins sont également énumérés selon plusieurs conventions (`src/cgroup.rs:41-79`) ; le repli API `stats` n'est tenté que si le cgroup est absent et si le container n'a pas déjà été marqué en échec (`src/source/docker.rs:95-121`). L'ampleur de l'erreur sur une machine réelle n'a pas été mesurée.

### 1.7 La recherche insensible à la casse a une limite Unicode explicite

**Limite confirmée dans le code.** `name_contains` ne conserve que le premier caractère de `to_lowercase` (`src/app.rs:454-463`). Les correspondances nécessitant un mapping Unicode de plusieurs caractères ne sont donc pas couvertes ; le commentaire `shortcut:` le signale lui-même (`src/app.rs:456-458`). L'impact dépend des noms réellement utilisés.

## 2. Risques de robustesse et de sécurité conditionnels

Les mécanismes ci-dessous sont présents dans le code. Leur exploitation dépend de l'environnement : privilèges, répertoire courant, liens symboliques ou `PATH` contrôlé par un tiers.

### 2.1 Les écritures ne protègent pas contre les liens symboliques

`layout.toml.tmp` est écrit avec `std::fs::write` avant le `rename` (`src/layout.rs:44-50`). Le journal est réécrit avec `std::fs::write` (`src/main.rs:141-164`) et ouvert en ajout avec `OpenOptions`, sans option `O_NOFOLLOW` (`src/main.rs:166-171`, `src/lib.rs:327-333`).

Si un attaquant local peut créer ces chemins comme liens symboliques vers un fichier accessible en écriture, l'écriture peut modifier la cible. Le `rename` final ne protège pas la première écriture. Une exécution privilégiée aggrave le risque ; aucune exploitation n'a été testée.

### 2.2 Une base de journal relative est possible

`log_dir` utilise `XDG_STATE_HOME`, sinon `HOME/.local/state` (`src/lib.rs:312-325`). Si `XDG_STATE_HOME` est présent mais vide, la base est relative `dashtop` ; s'il est absent et `HOME` absent ou vide, elle devient `.local/state/dashtop`, également relative. `main` crée ce répertoire et initialise le journal avant de tester `--json` (`src/main.rs:52-58`).

Depuis un répertoire inscriptible, dashtop peut donc écrire dans un chemin relatif au lieu de refuser cette configuration. Le risque est surtout pertinent avec des privilèges élevés.

### 2.3 Le journal n'est borné qu'au démarrage

`trim_log` ne conserve que les 8 derniers Mo au démarrage (`src/main.rs:138-164`). Pendant la session, le writer ouvre le fichier en ajout et aucune rotation n'est faite (`src/main.rs:166-179`). Un avertissement de timeout peut être émis à chaque tour (`src/collector.rs:93-100`), ce qui peut faire croître le journal sans borne.

### 2.4 L'intervalle n'a pas de validation de finitude ni de borne haute

`clamp_interval` applique seulement `secs.max(0.05)` avant `Duration::from_secs_f64` (`src/lib.rs:335-338`). La configuration et le CLI transportent un `f64` sans validation explicite préalable (`src/config.rs:121-167`, `src/config.rs:209-247`, `src/main.rs:28-30`). Une valeur positive non finie ou trop grande peut provoquer un panic dans le constructeur de `Duration`.

### 2.5 Un panic en mode `--json` peut écrire des séquences terminal sur stdout

Le hook de panic est installé avant la branche `--json` (`src/main.rs:52-58`). Il appelle toujours `restore_terminal`, qui exécute `LeaveAlternateScreen` sur `io::stdout()` (`src/lib.rs:283-309`). Si `export_json` panique (`src/main.rs:80-113`), des séquences de restauration peuvent donc apparaître sur stdout en plus du JSON ou à la place de sa sortie normale. Le chemin JSON nominal ne fait pas cette restauration.

### 2.6 `journalctl` est résolu via `PATH`

`Command::new("journalctl")` lance directement le programme, sans interpreteur shell, mais sa résolution utilise `PATH` (`src/logs.rs:94-106`). Avec une exécution privilégiée et un `PATH` contenant un répertoire inscriptible par un tiers, un autre programme peut être résolu. Ce cas n'a pas été testé.

## 3. Bornes de ressources et lectures de logs

### 3.1 La limite de 200 lignes arrive après la collecte de la sortie

`journal` demande `-n 200` (`src/logs.rs:38-42`), mais `run` attend `child.wait_with_output()` avant d'appliquer `.lines().take(MAX_LINES)` (`src/logs.rs:94-132`). La sortie standard et l'erreur standard sont donc collectées en mémoire avant la borne de lignes ; une ligne JSON très longue n'est pas bornée en octets.

Les logs de container collectent aussi les chunks du flux avant de les découper en lignes et d'appliquer `take(MAX_LINES)` (`src/logs.rs:45-69`). Le timeout borne la durée d'attente, pas la taille mémoire des chunks. Aucune consommation mémoire maximale n'a été mesurée.

### 3.2 Le pool de logs ne suit pas les unités déjà en vol

Le pool conserve seulement des `JoinHandle`, sans clé d'unité (`src/lib.rs:152-178`). Une entité absente de `card_logs` et de `card_log_errors` peut être relancée alors qu'une lecture est encore dans le pool ou que son résultat n'a pas encore été appliqué (`src/app.rs:313-330`).

Des frappes clavier pendant une lecture lente peuvent ainsi produire des lectures dupliquées pour la même carte. La limite de quatre handles borne la mémoire du pool, pas le nombre de lectures en vol par unité.

## 4. Coûts présents dans le code, gains non mesurés

Les appels suivants existent, mais leur coût en CPU, threads ou octets n'a pas été mesuré sur ce commit :

1. **Systemd :** `ListUnits`, puis un `GetAll` par service à chaque échantillon, avec un parallélisme borné à 16 (`src/source/systemd.rs:105-133`, `src/source/systemd.rs:145-180`). Un cache est une piste, pas un gain démontré.
2. **Docker/Podman :** `inspect` pour chaque container listé et lecture du flux `events` à chaque échantillon (`src/source/docker.rs:86-123`, `src/source/docker.rs:147-193`, `src/source/docker.rs:197-228`). Le repli `stats` est conditionnel, pas systématique.
3. **Hôte :** `disks.refresh(true)` à chaque échantillon hôte effectivement lancé, alors que seule la monture `/` est affichée (`src/host.rs:97-114`). `HostTask` évite les échantillons concurrents et conserve les dernières statistiques en cas de timeout (`src/collector.rs:139-195`). Le coût d'un montage bloquant n'a pas été mesuré.
4. **Processus dashtop :** `self_proc` divise le temps CPU cumulé par le temps écoulé depuis `starttime` (`src/host.rs:48-79`), et l'UI affiche cette valeur (`src/ui/mod.rs:148-175`). Il s'agit d'une moyenne depuis le démarrage du processus, pas du CPU de l'intervalle courant.

## 5. Tests, documentation et limites déjà annotées

- Les tests actuels sont verts, mais plusieurs tests d'intégration appellent `App::start`, qui lit le layout réel de l'utilisateur (`src/app.rs:122-130`, `tests/render.rs:348-416`). Le test de layout modifie aussi `XDG_STATE_HOME` (`src/layout.rs:153-177`). Leur isolation dépend donc de l'environnement, même si la suite passe.
- `Architecture.md:250-254` liste `palette` et `thiserror`, absents des dépendances de `Cargo.toml:9-30`. La documentation omet aussi `futures-util`, déclaré à `Cargo.toml:14`. Ces deux points doivent être resynchronisés.
- Les séries ne couvrent que les entités conservées par `limit` (`src/app.rs:154-155`, `src/collector.rs:113-124`). La limite et ses conséquences sont donc une limite explicite du code, pas une optimisation mesurée.
- Les affirmations sur crane/`cargoHash`, les versions de dépendances et les gains de crates ou de binaire ne sont pas revérifiées et ne sont pas reprises comme constats.

## Limites de cette relecture

Cet audit est statique, complété par l'exécution des tests sur le commit `780e4dd`. Il ne mesure pas les performances et ne valide pas le comportement sur un vrai systemd, Docker, Podman, NFS ou terminal. Les risques conditionnels doivent être reproduits avant d'être qualifiés d'exploitabilité démontrée.
