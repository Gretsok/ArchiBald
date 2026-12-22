---
name: archibald-flux-de-travail
description: Le flux de travail Git et GitHub d'ArchiBald pour TOUTE modification du dépôt (fonctionnalité, correction, documentation, CI, outils) — partir de develop à jour, nommer la branche, écrire la note de version pour les utilisateurs dans CHANGELOG.md ET CHANGELOG.fr.md (ou poser l'étiquette « sans note de version »), vérifier, commiter, pousser, ouvrir la pull request vers develop, lire les contrôles (CI, « Notes de version »), fusionner par squash, nettoyer, Dependabot. À charger avant de toucher au code ou aux fichiers d'ArchiBald, et dès que l'utilisateur dit « ajoute », « corrige », « implémente », « change », « commite », « pousse », « ouvre une PR », « fusionne », « mets ça sur develop », « où en sont les branches », même sans parler de Git. Pour publier une version (bump, develop → main) : archibald-publier-version.
---

# Le flux de travail d'ArchiBald

Le dépôt `github.com/Gretsok/ArchiBald` est public. Les utilisateurs téléchargent les versions
publiées et lisent leurs notes : chaque changement doit donc arriver par le bon chemin et avec la
bonne note. Les règles complètes sont dans `CONTRIBUTING.md` ; ce skill est la marche à suivre pour
une session.

## Les branches

| Branche | Rôle |
|---|---|
| `develop` | La prochaine version. Reçoit les pull requests, par **squash**. |
| `main` | La dernière version publiée. Branche par défaut du dépôt : préciser toujours `--base develop`. Ne reçoit que `develop` ou `hotfix/…`, par **commit de fusion**, et chaque fusion **publie**. |
| `feature/…` `fix/…` `docs/…` `chore/…` | Un changement, une branche, partie de `develop`. |
| `release/vX.Y.Z`, `hotfix/vX.Y.Z` | Voir `archibald-publier-version`. |

`develop` et `main` sont protégées par des règles GitHub : pull request obligatoire, contrôles verts,
pas de suppression ni de force-push. Un `git push` direct sur l'une d'elles est refusé. Ne jamais
chercher à contourner ces règles (modifier un ruleset, pousser en force) : si elles bloquent, c'est
que le chemin est mauvais.

## Ce qui demande l'accord de l'utilisateur

Commiter, pousser, ouvrir une pull request, la fusionner : seulement quand l'utilisateur l'a
demandé, en mots (« commite », « pousse », « ouvre la PR », « fusionne ») ou par une demande qui
l'implique clairement (« mets ça sur develop »). Un accord vaut pour l'action nommée, pas pour les
suivantes. Toute fusion dans `main` publie une version : jamais sans son accord explicite pour
cette version.

## 1. Partir du bon endroit

```sh
git status --short             # du travail non commité ? ne rien écraser : demander
git fetch origin --prune
git switch develop && git pull --ff-only
git switch -c fix/export-oublie-le-format
```

- Préfixe selon la nature : `feature/` (nouveauté), `fix/` (correction), `docs/`, `chore/` (CI,
  outils, refactorisation, dépendances). Le reste en français court, en minuscules, avec des tirets.
- Si l'utilisateur est déjà sur une branche de travail pour ce sujet, continuer dessus.
- Un sujet par branche. Une demande qui en mélange plusieurs indépendants : plusieurs branches.

## 2. Faire le changement

Les règles de `CLAUDE.md` s'appliquent : test d'abord, aucun texte visible en dur (toutes les
langues), aucune couleur hors du thème, accessibilité, rien de lent dans le fil d'interface.

## 3. Écrire la note de version

**Une note par changement que l'utilisateur peut voir** : comportement de l'application, de
`archibald-cli` ou de `archibald-mcp`, installation, performances ressenties. Elle va sous
`## [Unreleased]` de `CHANGELOG.md` **et** sous `## [Non publié]` de `CHANGELOG.fr.md`, dans la
rubrique qui convient (la créer si elle manque, sans la doubler) :

| Anglais | Français | Pour |
|---|---|---|
| `### Added` | `### Ajouts` | une possibilité nouvelle |
| `### Changed` | `### Changements` | un comportement qui change |
| `### Fixed` | `### Corrections` | un défaut corrigé |
| `### Removed` | `### Retraits` | ce qui disparaît |
| `### Security` | `### Sécurité` | une faille corrigée |

Écrire pour l'utilisateur, pas pour le développeur : ce qu'il remarque, avec les mots de
l'interface (`crates/archibald-i18n/locales/*.toml`).

| À éviter | À écrire |
|---|---|
| `- Refactor export worker to Background<T>` | `- Exporting a large project no longer freezes the window.` |
| `- Fix bug #12` | `- Les flèches restent attachées aux systèmes après un déplacement au clavier.` |

Les deux langues disent la même chose, chacune écrite naturellement. `cargo xtask check` contrôle
le format.

**Pas de note** pour ce que l'utilisateur ne voit pas : tests, refactorisation, CI, outils,
documentation pour les développeurs, skills. La pull request porte alors l'étiquette
`sans note de version`.

## 4. Vérifier, commiter, pousser

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace         # long : en arrière-plan
cargo xtask check
```

Pour un changement visible : `UPDATE_SNAPSHOTS=1 cargo test -p archibald-app` (et
`-p archibald-canvas`), puis **regarder** les PNG modifiés avant de les commiter.

Message de commit en français : une première ligne qui dit le changement (moins de 72 caractères),
puis le pourquoi si besoin, puis la ligne `Co-Authored-By` demandée par la session. L'identité Git
de ce dépôt est l'adresse noreply de GitHub (`git config user.email`) : ne pas la changer.

```sh
git push -u origin fix/export-oublie-le-format
```

## 5. La pull request

```sh
gh pr create --base develop --title "La fenêtre d'export garde le format choisi" --body-file <corps>
# sans note de version : ajouter --label "sans note de version"
```

Corps : les rubriques du modèle (`.github/pull_request_template.md`) : ce qui change, pourquoi, ce
qui a été vérifié.

Contrôles exigés par `develop` : `Format et clippy`, `Tests (ubuntu-latest)`,
`Tests (windows-latest)`, `Compilation (macOS)`, `Tests PostgreSQL`,
`Dépendances (failles, licences, provenance)`, `Notes de version`. Dans l'application Claude, lier
la pull request (outils `ccd_pr`) et proposer Auto-fix plutôt que surveiller soi-même ; sinon,
`gh pr checks <n> --watch` en arrière-plan, une fois.

| Échec | Lecture | Remède |
|---|---|---|
| `Notes de version` | Un des deux journaux n'a pas changé | Ajouter la note dans les deux, ou poser l'étiquette `sans note de version` (le contrôle repart seul) |
| `Tests (…)` sur une capture | L'image diffère de la référence | `gh run download <run> -n captures-ubuntu-latest` (ou `-windows-latest`), regarder `.diff.png` ; corriger, ou régénérer en local et regarder |
| `Format et clippy` | Formatage, clippy ou journal mal formé | `cargo fmt --all`, corriger clippy, `cargo xtask check` |
| `Dépendances` | Faille ou licence signalée par cargo-deny | Mettre à jour la dépendance ; sinon en parler à l'utilisateur |

## 6. Fusionner et nettoyer

Une fois les contrôles verts, et avec l'accord de l'utilisateur :

```sh
gh pr merge <n> --squash --delete-branch
git switch develop && git pull --ff-only
git branch -d fix/export-oublie-le-format
```

Toujours **squash** vers `develop`, sauf le report de `main` après un correctif urgent (commit de
fusion). Ne pas fusionner `develop` dans `main` ici : c'est publier, voir
`archibald-publier-version`.

## Dependabot

Une fois par mois, Dependabot ouvre des pull requests groupées vers `develop`, déjà étiquetées
`dependencies` et `sans note de version`. Si la CI est verte : les proposer à la fusion (squash). Si
une montée de version casse la compilation (egui, eframe, wgpu…) : branche `chore/` dédiée, et
une note de version si le comportement change.

## Où en est le dépôt

```sh
gh pr list                                  # pull requests ouvertes
gh run list --branch develop --limit 5      # santé de develop
git log --oneline origin/main..origin/develop   # ce que publierait la prochaine version
```

## Quand ça coince

| Symptôme | Cause | Remède |
|---|---|---|
| `push` refusé : « protected branch » ou « rule violations » | On est sur `develop` ou `main` | `git switch -c <type>/<nom>`, pousser cette branche ; `develop` local se recale par `git reset --hard origin/develop` **seulement** si les commits sont bien sur la nouvelle branche |
| Conflit dans un `CHANGELOG` | Deux pull requests ont ajouté une note | Garder les deux lignes, dans les deux fichiers |
| La pull request vise `main` par erreur | Mauvaise base choisie | `gh pr edit <n> --base develop` |
| Rien ne se passe après une fusion dans `develop` | Normal : seule une fusion dans `main` publie | — |
