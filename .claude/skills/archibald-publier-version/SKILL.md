---
name: archibald-publier-version
description: Publier une nouvelle version d'ArchiBald sur GitHub — relire et compléter les notes de version (anglais et français, écrites pour les utilisateurs), régénérer les images du README, `cargo xtask bump` sur une branche release/vX.Y.Z, pull requests vers develop puis main, suivi du workflow « Publication » et contrôle des archives publiées ; correctif urgent par hotfix. À utiliser quand l'utilisateur dit « publie une version », « sors la 0.2 », « fais une release », « mets à jour l'app pour les utilisateurs », « prépare les patch notes », « corrige en urgence la version publiée », ou demande ce qui partirait dans la prochaine version.
---

# Publier une version d'ArchiBald

Le fonctionnement (branches, journaux, contrôles) est décrit dans `CONTRIBUTING.md` ; ce skill dit
comment le mener de bout en bout sans rien publier par surprise. Pour les pull requests ordinaires
(branches, notes, contrôles, fusion par squash), voir `archibald-flux-de-travail`.

## Ce qui est public, et quand demander

Fusionner dans `main` **publie** : tag, page de version, archives téléchargées par les
utilisateurs. Avant chaque fusion dans `main`, montrer à l'utilisateur le numéro et les notes, et
attendre son accord explicite. Une approbation vaut pour une version. Ne jamais pousser sur `main`
ni sur `develop` directement, ne jamais supprimer un tag publié.

## Deux paquets

Le dépôt publie deux paquets, chacun avec son numéro, ses journaux et ses tags :

| Paquet | Numéro | Journaux | Tags | Sur GitHub |
|---|---|---|---|---|
| Application | `Cargo.toml` racine | `CHANGELOG.md`, `CHANGELOG.fr.md` | `vX.Y.Z` | jamais « Latest » |
| Lanceur | `crates/archibald-launcher/Cargo.toml` | ceux de `crates/archibald-launcher/` | `launcher-vX.Y.Z` | « Latest » |

Les commandes `cargo xtask` visent l'application, ou le lanceur avec `launcher` en tête
(`cargo xtask bump launcher patch`, `cargo xtask notes launcher`). Une même fusion dans `main` peut
publier les deux. Si la version de l'application demande un lanceur plus récent, monter
`min_launcher` dans `[workspace.metadata.archibald]` du `Cargo.toml` racine et publier ce lanceur
avec elle. Les journaux du lanceur se relisent comme ceux de l'application.

## 1. Faire le point

```sh
git fetch --tags origin
git log --oneline "$(git -c versionsort.suffix=- tag --list 'v*' --sort=-v:refname | head -n 1)"..origin/develop
gh run list --branch develop --limit 3        # develop doit être vert
```

Lire `## [Unreleased]` de `CHANGELOG.md` et `## [Non publié]` de `CHANGELOG.fr.md`, et les
confronter aux pull requests fusionnées depuis le dernier tag :

- un changement visible sans note → l'écrire ;
- une note écrite pour un développeur (« refactor du worker ») → la réécrire pour un utilisateur
  (« L'export ne fige plus la fenêtre sur un gros projet ») ;
- les deux langues disent la même chose, chacune écrite naturellement ;
- les libellés sont ceux de l'interface (`crates/archibald-i18n/locales/*.toml`).

Choisir le numéro selon la section « Choisir le numéro » de `CONTRIBUTING.md`, d'après ce que
contiennent les notes en attente et le diff `origin/main..origin/develop` :

- `patch` : des corrections seules, **sans** nouvelle migration dans
  `crates/archibald-store/src/schema.rs` (un correctif ne change jamais le format des données :
  les projets figés le reçoivent sans qu'on leur demande ; `cargo xtask bump patch` le refuse) ;
- `minor` : au moins une nouveauté ou une migration de schéma ; avant 1.0, aussi pour une rupture ;
- `major` (à partir de 1.0) : au moins une rupture du contrat (projets enregistrés, export JSON,
  serveur MCP, CLI) ;
- préversion (`0.3.0-beta.1`) pour faire essayer.

Vérifier aussi que chaque rupture et chaque migration de schéma ont leur ligne dans les notes. Le
cas échéant, l'ajouter dans les deux langues. Proposer le numéro à l'utilisateur, avec la raison.

## 2. Préparer la branche

```sh
git switch develop && git pull
git switch -c release/vX.Y.Z
cargo xtask bump minor        # ou patch, major, X.Y.Z-beta.1
cargo xtask notes             # les notes telles qu'elles paraîtront
```

Si l'interface a changé visiblement depuis la dernière version, régénérer les images du README et
les **regarder** :

```sh
UPDATE_SNAPSHOTS=1 cargo test -p archibald-app --test readme -- --ignored
```

L'accueil et les fenêtres de versions affichent le numéro : régénérer aussi leurs captures
(`UPDATE_SNAPSHOTS=1 cargo test -p archibald-app`). Seul le numéro doit y changer.

Puis les contrôles de `CLAUDE.md`, un commit « Version X.Y.Z », `git push -u origin
release/vX.Y.Z`, et `gh pr create --base develop --title "Version X.Y.Z" --body-file <notes>`.
Fusion par squash une fois la CI verte.

## 3. Publier

```sh
cargo xtask notes > notes.md
gh pr create --base main --head develop --title "Version X.Y.Z" --body-file notes.md
```

Le contrôle « Version prête » doit passer. Montrer les notes, obtenir l'accord, puis
`gh pr merge <n> --merge` (commit de fusion : jamais squash vers `main`).

Suivre le workflow « Publication » lancé par la fusion (`gh run watch` en arrière-plan), puis
vérifier soi-même :

```sh
gh release view vX.Y.Z --json assets --jq '.assets[].name'
```

Quatre fichiers attendus par version : `ArchiBald-windows-x86_64.zip`, `ArchiBald-macos-arm64.zip`,
`ArchiBald-linux-x86_64.tar.gz`, `SHA256SUMS` (pour le lanceur, `gh release view launcher-vX.Y.Z` :
les mêmes, préfixés `ArchiBald-Launcher-`). Puis, avec un `ARCHIBALD_HOME` dans le dossier
temporaire de la session : télécharger le lanceur Windows, contrôler sa somme, `archibald-launcher
install X.Y.Z`, et lancer `archibald.exe` pour voir la version affichée sur l'accueil (skill
`archibald-verifier-en-vrai`). Une nouvelle version du lanceur : `archibald-launcher self-update`
depuis la précédente.

## Correctif urgent

Pour un défaut de la version publiée qui ne peut pas attendre `develop` :

```sh
git switch main && git pull && git switch -c hotfix/vX.Y.Z
# test qui échoue, correction, notes dans les deux journaux
cargo xtask bump patch
```

Pull request vers `main` (commit de fusion, après accord), puis pull request `main` → `develop`
(commit de fusion) pour que `develop` reçoive le correctif.

## Quand ça coince

| Symptôme | Cause | Remède |
|---|---|---|
| `bump` : « aucun changement en attente » | Une des deux sections est vide | Écrire les notes dans les deux fichiers |
| « Version prête » : « doit suivre la dernière publiée » | Pas de `bump` sur develop | Branche release/…, `cargo xtask bump` |
| « Notes de version » échoue | Un seul journal modifié | Compléter l'autre, ou étiquette `sans note de version` |
| « Publication » ne publie rien | Les deux tags existent déjà | Monter le numéro ; ne pas réécrire un tag publié |
| « Version prête » : « aucune version nouvelle » | Ni l'application ni le lanceur n'ont été montés | `cargo xtask bump` ou `cargo xtask bump launcher` |
| `bump patch` : « le format des données est passé de … » | Une migration depuis la dernière version | `cargo xtask bump minor` |
| `check --release` : « il a changé après `cargo xtask bump` » | Une migration ajoutée après le bump | Refaire le bump (ou mettre `format` à jour dans `[workspace.metadata.archibald]`) |
| Archive à essayer sans publier | — | Actions › Publication › Run workflow, « À blanc » coché |
