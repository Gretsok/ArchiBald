# Journal des modifications du lanceur

Chaque changement du lanceur d'ArchiBald, du plus récent au plus ancien. Le lanceur est publié à
part (tags `launcher-v…`) : il démarre, pour chaque projet, la version d'ArchiBald qui lui convient.
Le format suit [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/) et les numéros suivent
[le versionnage sémantique](https://semver.org/lang/fr/). Version anglaise :
[CHANGELOG.md](CHANGELOG.md).

## [Non publié]

### Sécurité

- `archibald-launcher install-file` refuse une archive que rien ne permet de vérifier, sauf si vous
  ajoutez `--unverified`.
- Le lanceur contrôle la signature du projet, dès que les versions en portent une, avant d'installer
  une version ou de se mettre à jour. Les fichiers des versions déjà publiées ne peuvent plus être
  remplacés sans que cela se voie.

## [0.1.0] - 2026-12-19

### Ajouts

- **Première version du lanceur.** On le télécharge une fois : il installe ArchiBald, puis démarre,
  pour chaque projet, la version qui lui convient, si bien que plusieurs versions vivent côte à
  côte. Un projet figé par son équipe s'ouvre dans la version qu'elle a choisie.
- **`archibald-launcher`** liste, installe et retire les versions, choisit celle par défaut et met
  le lanceur lui-même à jour.

[Non publié]: https://github.com/Gretsok/ArchiBald/compare/launcher-v0.1.0...HEAD
[0.1.0]: https://github.com/Gretsok/ArchiBald/releases/tag/launcher-v0.1.0
