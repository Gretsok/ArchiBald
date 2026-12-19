# Journal des modifications du lanceur

Chaque changement du lanceur d'ArchiBald, du plus récent au plus ancien. Le lanceur est publié à
part (tags `launcher-v…`) : il démarre, pour chaque projet, la version d'ArchiBald qui lui convient.
Le format suit [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/) et les numéros suivent
[le versionnage sémantique](https://semver.org/lang/fr/). Version anglaise :
[CHANGELOG.md](CHANGELOG.md).

## [Non publié]

### Ajouts

- **Première version du lanceur.** On le télécharge une fois : il installe ArchiBald, puis démarre,
  pour chaque projet, la version qui lui convient, si bien que plusieurs versions vivent côte à
  côte. Un projet figé par son équipe s'ouvre dans la version qu'elle a choisie.
- **`archibald-launcher`** liste, installe et retire les versions, choisit celle par défaut et met
  le lanceur lui-même à jour.
