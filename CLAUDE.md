# ArchiBald

Application de bureau (Rust, egui) pour dessiner l'architecture d'un projet sous forme de graphes et
en tirer des specs pour une IA. Suivi : `tasks.md`.

## Crates

| Crate | Rôle | Dépend de |
|---|---|---|
| `archibald-core` | Modèle, commandes annulables, diagnostics. Aucune E/S. | — |
| `archibald-i18n` | Traductions embarquées (`locales/<langue>.<domaine>.toml`) | — |
| `archibald-sound` | Sons de l'interface, synthétisés et joués dans un fil à part | — |
| `archibald-store` | SQLite / PostgreSQL, révision de synchronisation | core |
| `archibald-export` | Specs Markdown / JSON pour une IA | core, i18n |
| `archibald-canvas` | Thème et graphe nodal (egui) | core, i18n |
| `archibald-app` | Application : écrans, inspecteur, fil de persistance | tout |
| `archibald-cli` | `archibald-cli` : export et contrôle sans interface | core, store, export, i18n |
| `archibald-mcp` | Serveur MCP (stdio) : une IA lit et modifie le projet | core, store, export, i18n |
| `xtask` | `cargo xtask` : numéro de version, journaux des modifications, notes de version | — |

## Flux d'une modification

L'interface ne modifie jamais le projet : elle émet une `Command` → `Workspace::execute` valide et
applique → le `ChangeSet` obtenu sert à l'annulation **et** est écrit par `Store::commit_to_main`. Une
fonctionnalité qui modifie des données passe par ce chemin, sans exception,
y compris celles d'une IA (`archibald-mcp`).

## Transactions (façon Git)

- **Version principale** : le projet. Toute écriture y laisse un commit signé (`Store::history`).
- **Transaction** : copie isolée qui accumule des commits (`begin_transaction`, `commit_to_transaction`), puis est appliquée ou
  abandonnée. L'utilisateur comme l'IA peuvent en ouvrir ; l'IA n'écrit **que** dans une transaction.
- **Appliquer** : `archibald_core::merge` (trois voies, champ par champ) sur la version principale du
  moment, puis `Store::apply_transaction`. Les conflits se règlent entité par entité.
- **Annuler un commit** de l'historique = fusionner son inverse, ce qui crée un nouveau commit. On ne
  réécrit jamais l'historique.
- Par défaut, seul l'utilisateur applique les transactions de l'IA ; `archibald-mcp --allow-apply`
  l'autorise à le faire elle-même.

## Règles du domaine

- La racine (`parent == None`) est le projet ; son nom est celui du projet. Ni supprimable ni
  déplaçable.
- Un champ de métadonnées défini par un système s'applique à **tous ses descendants**, pas à
  lui-même (« transmis », `MetadataScope::Descendants`). Les frères partagent donc la même liste ;
  chaque niveau peut en ajouter. Un champ **propre** (`MetadataScope::Own`) ne s'applique qu'à
  son système, racine comprise, et ne se transmet pas. Changer la portée efface les valeurs qui ne
  s'appliquent plus.
- Donner à un attribut, un paramètre ou un retour le type d'une classe d'un autre système crée la
  dépendance manquante dans la même étape d'annulation. Entre un système et son contenu, la
  dépendance est implicite (`Project::can_use_types_of`).
- `Class::implements` : interfaces et traits suivis (ou étendus, pour une interface). Jamais de
  boucle ; la dépendance manquante est créée comme pour un type.
- `Dependency::linked` : nœuds, attributs et méthodes qu'elle met en jeu, choisis par l'utilisateur
  ou l'IA. Ceux que l'on trouve dans le projet (`Project::uses_behind`) sont calculés, jamais
  enregistrés.
- Pas de dépendance d'un système vers lui-même, un ancêtre ou un descendant ; une seule par couple
  orienté.
- Les diagnostics informent, ils ne bloquent jamais.
- **Genres** : tout nœud de graphe est un `System` avec un `SystemKind` (Standard, Application,
  External, Action, Task, HttpEndpoint, HttpCall, File, Message, Notification, Reference) ; toute structure de données est une `Class` avec
  un `ClassKind` (Class, Struct, Interface, Trait, Enumeration, dont les attributs sont les variantes). Action, Task,
  HttpEndpoint, Reference et les points de sortie sont des feuilles ; External ne contient que des actions
  (`accepts_child`, `accepts_classes`). Changer de genre efface ce qui ne s'applique plus.
- **Points d'entrée** (Task, HttpEndpoint) et **points de sortie** (HttpCall, File, Message,
  Notification) : l'entrée d'une sortie est ce qu'elle envoie. Seul HttpCall a une réponse
  (`accepts_io`) et une adresse (`route`) ; les autres ont une `destination`. Ni base de données
  (système externe) ni journaux techniques.
- **Référence** (« renvoi ») : ne vit ni dans le parent de sa cible ni plus haut, n'est jamais
  l'extrémité d'une dépendance stockée (`Project::reference_target_or_self` donne la cible) et disparaît avec elle.
- Chemins locaux des liens de contexte : proposés seulement en SQLite
  (`Location::supports_local_paths`).

## Conventions

- TDD : le test d'abord, il échoue, puis le code.
- Commentaires et docs en français, identifiants en anglais. Commenter le pourquoi, pas le quoi.
- Aucun texte visible en dur : `lang.tr("section.cle")`, à ajouter dans **toutes** les langues.
- Aucune couleur en dur hors de `archibald-canvas/src/theme.rs`.
- Accessibilité : tout est faisable au clavier, chaque élément interactif a un nom AccessKit, aucune
  information portée par la couleur seule.
- **Sons et effets** : le graphe signale les gestes (`CanvasState::take_reported_gestures`), l'application choisit
  le son (`archibald_sound::Cue`). Jamais seuls porteurs d'une information. Tests : `SilentOutput`, aucun
  vrai son.
- **Lecture en direct** (`replay.rs`) : ce qui vient d'ailleurs se rejoue étape par étape
  (`archibald_core::steps_between`). Seul l'affichage est en retard : `Session::project()` est toujours à
  jour, et toute action qui modifie passe d'abord au résultat (`show_actual_project`). On ne mène
  l'utilisateur dans la transaction d'une IA que s'il est libre (`is_user_idle`).
- **Fenêtre ouverte par une IA** (`open_app`) : l'application tient un verrou par projet ouvert
  (`archibald_store::OpenProjects`), que le serveur MCP consulte. Une fenêtre fermée par
  l'utilisateur n'est jamais rouverte sans qu'il le demande.
- Rien de lent dans le fil d'interface : la base est lue et écrite par un fil dédié.
- `unsafe` interdit. Pas d'`unwrap`/`expect` hors tests, sauf invariant expliqué.

## Branches et versions

Dépôt : `github.com/Gretsok/ArchiBald`. Détails dans `CONTRIBUTING.md`.

- On ne commite jamais sur `main` ni sur `develop` : une branche `feature/…`, `fix/…`, `docs/…` ou
  `chore/…` partie de `develop`, puis une pull request vers `develop`.
- Chaque changement visible ajoute sa note, écrite pour les utilisateurs, dans `CHANGELOG.md`
  (anglais) **et** `CHANGELOG.fr.md` (français), sous `[Unreleased]` / `[Non publié]`. Sinon,
  l'étiquette `sans note de version` sur la pull request.
- Publier : `cargo xtask bump` sur une branche `release/vX.Y.Z`, puis `develop` → `main` par commit
  de fusion ; le workflow « Publication » fait le reste.
- Skills : `archibald-flux-de-travail` pour toute modification (branche, note, pull request),
  `archibald-publier-version` pour une version.

## Vérifier

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask check
```

Captures de référence : `UPDATE_SNAPSHOTS=1 cargo test -p archibald-app` puis **regarder** les PNG de
`tests/snapshots/`. PostgreSQL : les tests ne tournent que si `ARCHIBALD_TEST_POSTGRES` contient une
URL de connexion (la CI en fournit une). Images du README : `UPDATE_SNAPSHOTS=1 cargo test -p
archibald-app --test readme -- --ignored`, puis les regarder.
