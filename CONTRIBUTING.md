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
sudo apt-get install libxkbcommon-dev libwayland-dev libxcb-render0-dev libxcb-shape0-dev \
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

Les numéros suivent le [versionnage sémantique](https://semver.org/lang/fr/). Tant qu'on est en
`0.x`, on monte le **mineur** (0.2.0) pour des nouveautés ou une rupture, le **correctif** (0.1.1)
pour des corrections seules. Une préversion s'écrit `0.2.0-beta.1` et paraît comme telle sur
GitHub.

1. **Préparer** depuis `develop` à jour :

   ```sh
   git switch develop && git pull
   git switch -c release/v0.2.0
   cargo xtask bump minor     # ou patch, major, ou un numéro : 0.2.0-beta.1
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
