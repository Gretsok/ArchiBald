# ArchiBald

ArchiBald est une application de bureau pour dessiner l'architecture d'un projet sous forme de
graphe : systèmes, dépendances, classes, attributs et méthodes. Le graphe sert à écrire des
specs (Markdown ou JSON) destinées à une IA. L'outil ne vérifie pas le code réel : il fixe les
intentions et la direction architecturale.

Le projet est disponible en français et en anglais.

## Lancer l'application

Prérequis : Rust stable (voir `rust-toolchain.toml`).

```
cargo run --release -p archibald-app
```

## Outil en ligne de commande

```
archibald-cli new <fichier> --name "<nom du projet>"
archibald-cli export <projet> [--format md|json] [--system <nom>] [--lang fr|en] [-o <fichier>]
archibald-cli check <projet> [--strict]
archibald-cli tree <projet>
archibald-cli history <projet> [-n 20]
archibald-cli transaction list|show|apply|discard <projet> [id]
archibald-cli revert <projet> <commit>
```

- `new` crée un projet vide, sans l'application. Un fichier existant n'est jamais écrasé.
- `export` produit les specs. `--format` choisit `md` ou `json` (par défaut, selon l'extension de
  `-o`, sinon `md`), `--system` limite l'export à un système (nom, chemin `Parent/Enfant` ou
  identifiant), `--lang` choisit la langue, `-o` écrit dans un fichier au lieu de la sortie standard.
  Sous Windows PowerShell, préfère `-o` à `>`, qui change l'encodage.
- `check` et `tree` complètent l'export. `export`, `check` et `tree` acceptent `--transaction <id>`
  pour lire une transaction plutôt que la version principale.
- `history` liste les commits de la version principale. `transaction` gère les copies isolées
  (celles de l'IA, notamment) : `apply` les fusionne dans la version principale, `discard` les
  abandonne. `revert` annule un commit par un nouveau commit. Les identifiants affichés sont
  abrégés ; un identifiant abrégé non ambigu suffit.
- En cas de conflit, `apply` et `revert` n'écrivent rien et sortent avec le code 1. `--ours` garde la
  version principale (le projet tel qu'il est maintenant), `--theirs` prend l'autre côté (la
  transaction, ou l'annulation).
- `archibald-cli --help` détaille chaque commande. Codes de sortie : 0, 1 (problèmes ou conflits),
  2 (erreur).

## Connecter une IA

Le binaire `archibald-mcp` expose un projet à une IA (protocole MCP) pour le lire et le modifier.
Exemple avec Claude Code :

```
claude mcp add archibald -- <chemin>/archibald-mcp <projet>
```

L'option `--read-only` interdit toute modification. Les changements faits par l'IA apparaissent
dans l'application si le projet y est ouvert. Détails dans
[crates/archibald-mcp/README.md](crates/archibald-mcp/README.md).

## Stockage

Chaque projet est une base SQLite locale. Une base PostgreSQL distante est possible ; les tests
PostgreSQL ne tournent que si la variable `ARCHIBALD_TEST_POSTGRES` contient une URL de connexion.

## Structure

Le workspace Cargo regroupe plusieurs crates (`archibald-core`, `archibald-store`,
`archibald-export`, `archibald-canvas`, `archibald-app`, `archibald-cli`, etc.). Leur rôle et
leurs dépendances sont décrits dans [CLAUDE.md](CLAUDE.md).

## Ajouter une langue

Voir `crates/archibald-i18n/src/lib.rs` : ajouter une variante à `Lang`, compléter les bras
demandés par le compilateur, puis ajouter les fichiers `locales/<code>.*.toml`. Les tests
vérifient que toutes les langues ont les mêmes clés.

## Licences

Le code est sous licence MIT (voir [LICENSE](LICENSE)). Les polices Inter, Plus Jakarta Sans et
IBM Plex Mono, dans `crates/archibald-canvas/assets/fonts/`, sont sous licence SIL Open Font
License 1.1 (voir les fichiers `OFL-*.txt` du même dossier).

## Projet de démonstration

`cargo run -p archibald-store --example demo -- demo.archibald [--large]` crée un projet d'exemple (l'architecture d'ArchiBald ; `--large` : 2 000 systèmes et 5 000 classes pour mesurer la performance) ; un fichier existant n'est jamais écrasé.
