# Audit perf — TODO

Liste des correctifs identifiés par l'audit de performances (décembre 2026).
Ordre = ordre de priorité recommandé.

**Statut d'exécution** : 14/16 faits. `cargo test` et `cargo nextest run` : 167 verts ;
`cargo fmt --check` et `cargo clippy --all-targets --all-features -- -D warnings` passent
dans le devshell nix ; `nix build .#dashtop` passe (binaire ELF 6,1 Mo) — le `cargoHash` n'a
**pas** eu besoin d'être recalculé. Les 2 restants (#8, #10) sont expliqués en bas de fichier.

## Must fix

- [x] **1. Bordurer le `spawn_blocking` des stats hôte** (`src/collector.rs:138-157`)
  - Envelopper l'`await` du `spawn_blocking` dans `tokio::time::timeout` (~2 s) et garder les stats hôte précédentes au dépassement.
  - Problème : un montage NFS arrêté fige le tableau de bord après ~8 min (tâches bloquées empilées → pool tokio pleine → collecteur arrêté, écran gelé).
  - **Fait** : struct `HostTask` — timeout 2 s (`HOST_TIMEOUT`), une seule tâche hôte en vol (garde `is_finished`), dernières stats conservées au dépassement : plus d'empilement de threads bloqués sur NFS mort. Test `source_lente_est_coupee_par_le_timeout`.

- [x] **2. Ne pas rappeler `stats` aux containers Podman qui échoueront toujours** (`src/source/docker.rs:132-158`)
  - Vérifier `warned` *avant* l'appel `stats` et sauter les ids déjà dédupliqués. ~2 lignes.
  - Problème : sur Podman sans `XDG_RUNTIME_DIR`, chaque tick = N appels HTTP séquentiels vers un endpoint lent qui rate toujours → source en « Degraded: timeout » en permanence.
  - **Fait** : corps extrait en `collect_one` ; `stats` sauté si l'id est déjà dans `warned` (vérifié avant l'appel), insert à la première erreur.

- [x] **3. Calculer `max` sur la fenêtre visible dans les graphes** (`src/ui/graph.rs:22-25`)
  - Découper d'abord la série (`width×2` derniers points), calculer `max` sur cette fenêtre. 1 ligne.
  - Bug : un pic hors écran étire l'échelle et le graphe courant s'affiche plaqué au bas — le graphe ment sur la charge actuelle.
  - **Fait** : `max` calculé sur la fenêtre visible. Test `un_pic_hors_fenetre_n_aplatit_pas_le_graphe`.

## Should fix

- [x] **4. Collecte Docker en parallèle** (`src/source/docker.rs:122-160`)
  - Passer la boucle par-container en `futures::stream::iter(…).buffer_unordered(16).collect()` — même motif que `systemd.rs:161`. ~10 lignes.
  - Problème : ~300 containers = 300+ allers-retours séquentiels → timeout 900 ms et source coupée (limite documentée du README).
  - **Fait** : `collect_one` + `stream::iter(tasks).buffer_unordered(PARALLEL)` avec `PARALLEL = 16`. Contrainte HRTB : les futures sont construites dans une boucle `for`, pas via closure (voir « Non résolu proprement »).

- [x] **5. Éviter les clones inutiles dans la boucle principale** (`src/lib.rs:153-171`)
  - `if pool.len() >= MAX_LOG_READS { break; }` avant la boucle ; tester `card_logs`/`card_log_errors` par référence avant de cloner l'`Entity`. ~3 lignes.
  - Problème : chaque frappe clone chaque entité épinglée même si ses logs sont déjà lus, et continue de cloner au-delà du pool de 4.
  - **Fait** : coupure du pool avant clone, maps testées par référence.

- [x] **6. Un seul scan disque par tick** (`src/host.rs:100-101`)
  - Garder le `Disks` entre les ticks comme le `System` (motif déjà dans `collector.rs`), un seul `refresh` par tick. ~10 lignes.
  - Problème : `Disks::new_with_refreshed_list()` + `disks.refresh(false)` = double scan complet à chaque tick, coût disque doublé.
  - **Fait** : `Disks` gardé entre les ticks, `disks.refresh(true)` par tick — rescanne `/proc/mounts` et retire les montages disparus (sémantique vérifiée sur sysinfo 0.33.1) : un seul scan, les disques débranchés partent quand même.

- [x] **7. Profil release dans `Cargo.toml`**
  - Ajouter `[profile.release]` : `lto = "fat"`, `codegen-units = 1`, `strip = true`. 3 lignes, zéro changement de code.
  - (`panic = "abort"` en bonus mais change la sémantique des panics — à tester avant.)
  - **Fait** : `lto = "fat"`, `codegen-units = 1`, `strip = true`. `panic = "abort"` écarté (change la sémantique).

- [ ] **8. Limiter l'inspection avant le `limit`** (`src/source/systemd.rs:155-164`, `docker.rs:102-118`)
  - Vrai correctif : passer le top-N du tick précédent au collecteur (via `CpuRates`) pour ne GetAll/inspect que celles-là — **changement de design, ne pas faire à la légère**.
  - Au minimum : monter `PROPS_PARALLEL` (16 est conservateur pour un bus local).
  - ⚠️ Ce point est un chantier, pas un patch : à arbitrer séparément.
  - **Non fait** — voir « Non résolu proprement ».

## Nice to have

- [x] **9. LUT de couleurs pour les graphes** (`src/ui/mod.rs:663-676`, `src/ui/theme.rs:254-283`)
  - Précalculer une LUT de 256 couleurs par thème (au `resolve`/`cycle`), `bars` indexe dedans. ~20 lignes.
  - Problème : `bar_block` alloue un `Span` par cellule braille ; `ramp()` refait RGB→HSV→HSV→RGB par cellule alors que le thème ne change qu'à `t`.
  - **Fait (variante sans LUT quantifiée)** : struct `Ramp` (extrémités HSV précalculées une fois par thème) remplace `ramp_hsv` ; `bars` renvoie `Vec<(Vec<&'static str>, Vec<Color>)>` avec table `BRAILLE: [&str; 25]` — zéro allocation par cellule. Pas de LUT 256 couleurs : la quantification casserait les tests d'égalité exacte des dégradés.

- [ ] **10. Mettre en cache `positions()`** (`src/app.rs:188-209`)
  - Calculer une fois dans `apply()` (après tri), stocker dans `App`, invalider aux changements d'épinglage/tri.
  - Problème : `rows()`/`picker_rows()`/`current()`/`clamp()` reconstruisent chacun un HashMap de 200 entrées, 3-5× par frame + à chaque touche.
  - **Non fait (tenté puis reverté)** — voir « Non résolu proprement ».

- [x] **11. Filtre du picker sans allocation** (`src/app.rs:261-271`)
  - Comparaison insensible à la casse par chars au lieu d'un `to_lowercase()` alloué par entité par frappe.
  - **Fait** : `name_contains(name, &[char])` — aiguille minuscule une fois, comparaison char par char, zéro allocation par entité.

- [x] **12. Cache des hits de recherche de logs** (`src/ui/mod.rs:831-849`)
  - Calculer les hits une fois par changement de `log_query`, renderer lit le cache.
  - Problème : `render_logs` minuscule les 200 lignes et recompte à chaque frame pendant une recherche.
  - **Fait (variante sans cache)** : aiguille minuscule une fois par rendu + `name_contains` sans allocation par ligne ; le compte des hits ne se fait que si la requête est non vide. Le cache inter-frames n'apporterait rien : le coût par ligne est déjà une boucle de chars.

- [x] **13. Fast path dans `trim_line`** (`src/ui/mod.rs:608-616`)
  - `if line.len() <= limit` → `Borrowed` sans scan. 1 ligne (compte d'octets ≥ compte de chars, test valide).
  - **Fait**.

- [x] **14. `save_pins` en arrière-plan** (`src/layout.rs:30-52`, appelé depuis `lib.rs:91-94`)
  - `tokio::spawn` (fichier minuscule, ordre non critique).
  - Problème : `create_dir_all` + écriture + rename bloquants sur le thread UI à chaque épinglage.
  - **Fait** : `tokio::task::spawn_blocking` (`spawn` seul laisserait l'écriture bloquante sur le pool async). Ordre d'écriture non critique, documenté dans le code.

- [x] **15. Rotation de `dashtop.log`** (`src/main.rs:138-152`)
  - Tronquer/rognier au démarrage si > quelques Mo. ~10 lignes.
  - Problème : append sans borne ; source dégradée = warn par tick (~8 Mo/jour). Idem : le `HashSet warned` de docker.rs ne rétrécit jamais (minime).
  - **Fait** : `trim_log` — au-delà de 8 MiB, on seek à la fin - 8 MiB, on jette la première ligne coupée, on réécrit la queue. Appelée en tête de `init_tracing`. (Le `HashSet warned` : voir « Non résolu proprement ».)

- [x] **16. Réduire les dépendances** (`Cargo.toml:13,18`)
  - `futures` → `futures-util` (seuls `StreamExt`/`TryStreamExt`/`join_all`/`buffer_unordered` sont utilisés).
  - `sysinfo` : `default-features = false, features = ["system", "disk"]` (retire rayon + ~9 crates de l'arbre ; features vérifiées sur le Cargo.toml de v0.33.1).
  - Gain : compile plus rapide, binaire plus petit, moins de code mort.
  - **Fait** : les deux. `Cargo.lock` régénéré ; `nix build .#dashtop` revérifié après coup — il
    passe, le `cargoHash` de `flake.nix` n'avait pas besoin d'être recalculé.

## Non résolu proprement

- **#8 — inspection avant `limit`** : chantier de design (le collecteur devrait connaître le top-N de
  l'affichage), pas un patch. `PROPS_PARALLEL = 16` n'a pas été monté non plus : à mesurer sur un bus
  réel avant de changer une constante au jugé.

- **#10 — cache `positions()`** : tenté (champs `by_name`/`by_unit` reconstruits dans `apply()`),
  reverté. Le champ public `entities` reste la source de vérité : les tests — et tout code qui
  l'affecte directement sans passer par `apply()` — laissaient le cache vide → `rows()` vide,
  « aucune carte épinglée » à l'écran. Tenir le cache juste imposerait de l'invalider partout,
  pour un gain de µs par frame. `positions()` restauré.

- **Workaround HRTB dans `docker.rs`** : une closure retournant un `impl Future` dans un bloc
  `async` ne compile pas (« implementation of `FnOnce` is not general enough ») ; les futures de
  `collect_one` sont donc construites dans une boucle `for` au lieu d'un `.map()`. Verbeux mais
  nécessaire — à réessayer si le compilateur generalize.

- **`HashSet warned` de `docker.rs` ne rétrécit jamais** : minime (ids déjà avertis, borné par le
  nombre de containers vus), laissé pour ne pas complexifier `collect_one`.

- **`name_contains` : minuscules Unicode mono-caractère seulement** (`É → é`) ; les extensions sur
  plusieurs caractères (`İ`) ne correspondent pas. Déjà marqué `shortcut:` dans le code ; à passer
  en `to_lowercase` complet si des noms dans cette écriture apparaissent.

## Notes

- **Vérifié après exécution** : 167 tests verts (`cargo test`, lib + intégration), `cargo fmt
  --check` et `cargo clippy --all-targets --all-features -- -D warnings` passent dans le devshell
  nix, et `nix build .#dashtop` construit le binaire (6,1 Mo ELF) sans recalcul de `cargoHash`.
  Pas de profiling réel (`cargo flamegraph`), CI (`.github/`) non lu, `btop/` vendorisé hors build.
- **Priorités 1-3 = certitudes de code** (bug, gel, source morte). **#9-16 = gains non chiffrés.**
- **Risque #8** : changement de design, pas un patch — à ne pas entreprendre à la légère.
- **DevShell** (`flake.nix:64-91`) : cmake/perl/openssl/patchelf semblent résiduels au vu du principe « zéro lib C » — à vérifier avant de les retirer.
- Le bulk du travail est commité (`4e1b069`) ; seules les dernières retouches de ce fichier
  (verdict `cargoHash`) restent en modification.