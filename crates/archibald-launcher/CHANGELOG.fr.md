# Journal des modifications du lanceur

Chaque changement du lanceur d'ArchiBald, du plus récent au plus ancien. Le lanceur est publié à
part (tags `launcher-v…`) : il démarre, pour chaque projet, la version d'ArchiBald qui lui convient.
Le format suit [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/) et les numéros suivent
[le versionnage sémantique](https://semver.org/lang/fr/). Version anglaise :
[CHANGELOG.md](CHANGELOG.md).

## [Non publié]

### Corrections

- **Le lanceur démarre sur un Windows tout neuf.** Il réclamait un composant de Microsoft,
  `VCRUNTIME140.dll`, que d'autres programmes installent souvent, mais pas Windows lui-même.

## [0.3.0] - 2026-12-27

### Ajouts

- **Sur Mac, `ArchiBald.app` a son icône et ouvre vos projets d'un double-clic.** Le lanceur ne
  remplace pas ces fichiers quand il se met à jour : téléchargez-le à nouveau pour les avoir.

## [0.2.0] - 2026-12-22

### Sécurité

- `archibald-launcher install-file` refuse une archive que rien ne permet de vérifier, sauf si vous
  ajoutez `--unverified`.
- Les versions sont désormais signées : le lanceur contrôle qu'elles viennent bien du projet avant
  d'en installer une ou de se mettre à jour. Les fichiers des versions déjà publiées ne peuvent plus être
  remplacés sans que cela se voie.

## [0.1.0] - 2026-12-19

### Ajouts

- **Première version du lanceur.** On le télécharge une fois : il installe ArchiBald, puis démarre,
  pour chaque projet, la version qui lui convient, si bien que plusieurs versions vivent côte à
  côte. Un projet figé par son équipe s'ouvre dans la version qu'elle a choisie.
- **`archibald-launcher`** liste, installe et retire les versions, choisit celle par défaut et met
  le lanceur lui-même à jour.

[Non publié]: https://github.com/Gretsok/ArchiBald/compare/launcher-v0.3.0...HEAD
[0.3.0]: https://github.com/Gretsok/ArchiBald/compare/launcher-v0.2.0...launcher-v0.3.0
[0.2.0]: https://github.com/Gretsok/ArchiBald/compare/launcher-v0.1.0...launcher-v0.2.0
[0.1.0]: https://github.com/Gretsok/ArchiBald/releases/tag/launcher-v0.1.0
