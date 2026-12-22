# Contribuer à ArchiBald

> **In English, briefly.** Issues and pull requests in English are welcome. Work happens on
> branches cut from `develop` and merged back through a pull request once CI is green. Every
> pull request adds a line for users to both `CHANGELOG.md` (English) and `CHANGELOG.fr.md`
> (French), under *Unreleased* / *Non publié*, unless it carries the `sans note de version`
> label. `main` only receives published versions. Code comments are in French, identifiers in
> English: see [CLAUDE.md](CLAUDE.md).

Le projet, ses crates et ses règles (flux d'une modification, transactions, conventions) sont
décrits dans [CLAUDE.md](CLAUDE.md). Ce guide couvre le reste : compiler, vérifier, proposer un
changement et publier une version.

## Compiler

Rust stable, choisi par `rust-toolchain.toml`. Sous Linux (Debian, Ubuntu), eframe et la
connexion PostgreSQL demandent :

```sh
sudo apt-get install libasound2-dev libxkbcommon-dev libwayland-dev libxcb-render0-dev libxcb-shape0-dev \
  libxcb-xfixes0-dev libssl-dev pkg-config
```

```sh
cargo run -p archibald-app                                   # l'application
cargo run -p archibald-store --example demo -- demo.archibald # un projet d'exemple
```

## Vérifier

Ce que la CI contrôle, à lancer avant d'ouvrir une pull request :

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask check
```

- **Captures de référence** : un changement visible se régénère avec
  `UPDATE_SNAPSHOTS=1 cargo test -p archibald-app` (et `-p archibald-canvas`), puis on **regarde**
  les PNG de `tests/snapshots/` avant de les commiter.
- **Images du README** : `UPDATE_SNAPSHOTS=1 cargo test -p archibald-app --test readme -- --ignored`
  régénère `docs/images/`, en anglais et en français. À refaire quand l'interface change
  visiblement, au plus tard avant une version.
- **PostgreSQL** : ses tests ne tournent que si `ARCHIBALD_TEST_POSTGRES` contient une URL de
  connexion. La CI en fournit une.

## Les branches

| Branche | Rôle | Reçoit |
|---|---|---|
| `main` | La dernière version publiée. Chaque fusion publie une version. | `develop`, `hotfix/*` |
| `develop` | La prochaine version. Branche par défaut. | `feature/*`, `fix/*`, `docs/*`, `chore/*`, `release/*` |
| `feature/…`, `fix/…`, `docs/…`, `chore/…` | Un changement, une branche. | — |
| `release/vX.Y.Z` | Le passage à la version X.Y.Z. | — |
| `hotfix/vX.Y.Z` | Un correctif urgent de la version publiée. | — |

Les deux branches principales sont protégées : on n'y pousse jamais directement, tout passe par
une pull request dont la CI est verte. Vers `develop`, on fusionne par **squash** (un commit par
changement). Vers `main`, par **commit de fusion**, pour que `develop` et `main` gardent la même
histoire.

## Proposer un changement

1. Partir de `develop` à jour : `git switch develop && git pull`, puis
   `git switch -c feature/nom-court`.
2. Écrire le test d'abord, puis le code (voir [CLAUDE.md](CLAUDE.md)).
3. Ajouter la note de version dans **les deux** journaux, sous `## [Unreleased]` et
   `## [Non publié]`.
4. Ouvrir la pull request vers `develop`. La CI vérifie le code, les deux journaux et leur format.

### Écrire une note de version

Les notes sont lues par les **utilisateurs**, pas par les développeurs. Elles disent ce qui change
pour eux, pas comment le code a changé.

- Une ligne par changement, sous la bonne rubrique : `### Added` / `### Ajouts`,
  `### Changed` / `### Changements`, `### Fixed` / `### Corrections`, `### Removed` /
  `### Retraits`, `### Security` / `### Sécurité`.
- Le même contenu dans les deux langues, chacune écrite pour de bon (pas une traduction mot à
  mot).
- Nommer les éléments comme l'interface les nomme : « Exporter pour l'IA », pas `ShowExport`.

```markdown
### Fixed

- The export window no longer forgets the chosen format when it is reopened.
```

```markdown
### Corrections

- La fenêtre d'export n'oublie plus le format choisi quand on la rouvre.
```

Un changement invisible pour les utilisateurs (refactorisation, tests, CI) n'a pas de note : on
pose l'étiquette **`sans note de version`** sur la pull request.

## Publier une version

Les numéros suivent le [versionnage sémantique](https://semver.org/lang/fr/) :
`MAJEUR.MINEUR.CORRECTIF`.

### Choisir le numéro

Le numéro dit à l'utilisateur ce qu'il risque en mettant à jour. Il se décide d'après **ce qui
part dans la version**, relu dans les notes en attente, et le mainteneur le valide.

**Ce sur quoi les utilisateurs comptent** (le contrat) :

| Surface | Ce qui en fait partie |
|---|---|
| Projets enregistrés | Un projet (SQLite ou PostgreSQL) s'ouvre dans toutes les versions suivantes, migré automatiquement et sans perte. |
| Export JSON | Les noms, types et sens des champs, repérés par `format_version`. |
| Serveur MCP (`archibald-mcp`) | Les outils, les opérations, leurs paramètres et leurs options de lancement. |
| `archibald-cli` | Les commandes, les options et les codes de sortie. |

L'interface graphique et le texte de l'export Markdown n'en font pas partie : les renommer ou les
réorganiser est un simple changement.

**Est une rupture** tout ce qui oblige un utilisateur, un script ou une IA à changer sa façon de
faire :

- retirer ou renommer un champ de l'export JSON, ou en changer le sens (`format_version` monte
  alors) ;
- retirer ou renommer un outil, une opération ou un paramètre MCP, rendre obligatoire un paramètre
  facultatif, changer ce qu'une opération fait ;
- retirer ou renommer une commande ou une option de `archibald-cli`, changer un code de sortie ;
- un projet existant qui ne s'ouvrirait plus, ou perdrait des données en s'ouvrant. C'est interdit,
  sauf décision explicite du mainteneur, annoncée dans les notes.

**N'est pas une rupture** : ajouter un champ à l'export JSON, un paramètre MCP facultatif, une
option à la CLI, une fonctionnalité ; changer l'interface ou le texte Markdown.

**Changement du schéma de la base** (une migration de plus dans `archibald-store`) : les projets
existants restent lisibles, mais une fois ouverts par la nouvelle version, les versions
précédentes refusent de les ouvrir. Ce n'est pas une rupture, mais ça n'arrive **jamais** dans un
correctif, et les notes le disent (rubrique `### Changed` / `### Changements`) pour que
l'utilisateur sache qu'il ne pourra pas revenir en arrière.

**Le numéro :**

| Ce que contient la version | Avant 1.0 | À partir de 1.0 |
|---|---|---|
| Corrections seules, sans migration de schéma | correctif : 0.1.1 | correctif : 1.0.1 |
| Au moins une nouveauté ou une migration de schéma | mineur : 0.2.0 | mineur : 1.1.0 |
| Au moins une rupture | mineur : 0.2.0 | **majeur** : 2.0.0 |

Toute rupture a sa propre ligne dans les notes, sous `### Changed` / `### Changements` (ou
`### Removed` / `### Retraits`), qui dit ce qui ne marche plus et quoi faire à la place.

**Avant 1.0**, le mineur couvre aussi les ruptures : le format se cherche encore. **La 1.0** sera
publiée quand le format des projets, l'export JSON, les opérations MCP et la CLI n'auront plus de
rupture prévue. C'est une décision du mainteneur, pas un automatisme. **À partir de 1.0**, une
rupture s'annonce d'abord : une version mineure garde l'ancienne forme et dit dans ses notes
qu'elle sera retirée, puis la version majeure suivante la retire. Seule une faille de sécurité
peut s'en dispenser.

**Préversion** : pour faire essayer avant de publier, `0.2.0-beta.1`, puis `beta.2`… et enfin
`0.2.0`. Elle paraît comme préversion sur GitHub. Le numéro final se choisit avec les mêmes
règles.

1. **Préparer** depuis `develop` à jour :

   ```sh
   git switch develop && git pull
   git switch -c release/v0.2.0
   cargo xtask bump minor     # selon « Choisir le numéro » : patch, minor, major, ou 0.2.0-beta.1
   cargo xtask notes          # relire les notes telles qu'elles paraîtront
   ```

   `bump` date du jour les sections en attente des deux journaux, met le numéro dans
   `Cargo.toml` et `Cargo.lock`, et refuse s'il n'y a rien à publier. C'est le moment de relire
   les notes et de régénérer les images du README si l'interface a changé.

2. **Fusionner dans `develop`** : commit « Version 0.2.0 », pull request `release/v0.2.0` →
   `develop`, squash.

3. **Publier** : pull request `develop` → `main`, intitulée « Version 0.2.0 », avec les notes en
   description. Le contrôle « Version prête » vérifie que le numéro suit le dernier tag et que les
   notes existent dans les deux langues. Fusionner par **commit de fusion**.

4. Le workflow **Publication** compile Windows, macOS et Linux, crée le tag `v0.2.0` et la page de
   la version avec ses notes, ses archives et `SHA256SUMS`. Rien d'autre à faire.

Pour essayer la compilation et l'empaquetage sans rien publier : onglet *Actions* › *Publication*
› *Run workflow*, case « à blanc » cochée. Les archives restent téléchargeables depuis l'exécution.

### Le lanceur

Le lanceur (`crates/archibald-launcher`) a son propre numéro, dans son `Cargo.toml`, ses propres
journaux à côté, et ses tags `launcher-v…`. Une note qui le concerne va dans **ses** journaux. On le
publie de la même façon, éventuellement dans la même version que l'application :

```sh
cargo xtask bump launcher minor   # numéro et journaux du lanceur
cargo xtask notes launcher
```

Le workflow **Publication** publie chaque paquet dont le tag n'existe pas encore. Le lanceur est
marqué « Latest » sur GitHub (c'est lui que le README fait télécharger) ; l'application ne l'est
jamais. Si une version de l'application demande un lanceur plus récent, monter `min_launcher`
dans `[workspace.metadata.archibald]` du `Cargo.toml` racine, et publier ce lanceur avant ou avec
elle.

### Signature des versions

Les sommes SHA-256 sont publiées au même endroit que les archives : elles ne protègent pas contre
quelqu'un qui remplacerait les fichiers d'une version sur GitHub. `SHA256SUMS` est donc signé
(Ed25519), et l'application comme le lanceur contrôlent cette signature avant d'installer. La
signature n'est **exigée qu'une fois la clé publique présente** dans
`crates/archibald-versions/release-key.pem`. Mise en place, une seule fois, sur votre machine :

1. `gh auth login` si ce n'est pas déjà fait, avec un compte administrateur du dépôt.
2. `cargo xtask signing-key ../archibald-release-key` : crée la paire, limite l'environnement GitHub
   `publication` à la branche `main`, y met la clé privée (secret `RELEASE_SIGNING_KEY`) et ajoute la
   clé publique à `release-key.pem`.
3. Ranger le fichier `../archibald-release-key` dans un gestionnaire de mots de passe, puis l'effacer.
4. Commiter `release-key.pem`, par une pull request.

Pour plus de sûreté, exiger une approbation manuelle : *Settings › Environments › publication ›
Required reviewers*.

Une version publiée **sans** signature avant l'étape 4 serait refusée ensuite : mettre la clé en
place avant la prochaine publication, ou ajouter la somme de son `SHA256SUMS` à la liste `UNSIGNED`
de `signature.rs`. Le lanceur 0.1.0 ne connaît pas la signature : la protection commence au lanceur
suivant. Changer de clé oblige les utilisateurs à retélécharger le lanceur : ne pas la perdre.

### Un correctif ne change jamais le format des données

Les projets d'une ligne figée (0.3) reçoivent ses correctifs sans qu'on leur demande rien : un
correctif ne doit donc ni changer le schéma ni le sens des données. `cargo xtask bump patch` le
refuse si `archibald_store::FORMAT` a changé depuis la version précédente ; il faut alors une
mineure.

### Correctif urgent

Quand la version publiée a un défaut qui ne peut pas attendre les nouveautés de `develop` :

1. `git switch main && git pull && git switch -c hotfix/v0.2.1`
2. Corriger, ajouter les notes, `cargo xtask bump patch`.
3. Pull request `hotfix/v0.2.1` → `main`, commit de fusion : la version 0.2.1 est publiée.
4. Pull request `main` → `develop`, commit de fusion, pour que `develop` reçoive le correctif.

## Signaler un problème

Les [issues](https://github.com/Gretsok/ArchiBald/issues) proposent un formulaire pour un bogue et
un pour une idée. Pour une faille de sécurité, voir [SECURITY.md](SECURITY.md) : jamais d'issue
publique.
