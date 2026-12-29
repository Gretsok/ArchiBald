# Launcher changelog

Every change to the ArchiBald launcher, newest first. The launcher is published on its own
(`launcher-v…` tags): it starts, for each project, the version of ArchiBald that fits it. The
format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and version numbers follow
[Semantic Versioning](https://semver.org/). French version: [CHANGELOG.fr.md](CHANGELOG.fr.md).

## [Unreleased]

### Fixed

- **The launcher starts on a brand-new Windows.** It asked for a Microsoft component,
  `VCRUNTIME140.dll`, which other programs often install but Windows itself does not.

## [0.3.0] - 2026-12-27

### Added

- **On a Mac, `ArchiBald.app` has its icon, and opens your projects with a double-click.** The
  launcher does not replace these files when it updates itself: download it again to get them.

## [0.2.0] - 2026-12-22

### Security

- `archibald-launcher install-file` refuses an archive that nothing allows it to check, unless you
  add `--unverified`.
- Versions are now signed: the launcher checks that they really come from the project before
  installing one or updating itself. Files of versions already published can no longer be swapped unnoticed.

## [0.1.0] - 2026-12-19

### Added

- **First version of the launcher.** Download it once: it installs ArchiBald, then starts, for each
  project, the version that fits it, so that several versions can live side by side. A project
  pinned by its team opens with the version the team chose.
- **`archibald-launcher`** lists, installs and removes versions, chooses the default one and updates
  the launcher itself.

[Unreleased]: https://github.com/Gretsok/ArchiBald/compare/launcher-v0.3.0...HEAD
[0.3.0]: https://github.com/Gretsok/ArchiBald/compare/launcher-v0.2.0...launcher-v0.3.0
[0.2.0]: https://github.com/Gretsok/ArchiBald/compare/launcher-v0.1.0...launcher-v0.2.0
[0.1.0]: https://github.com/Gretsok/ArchiBald/releases/tag/launcher-v0.1.0
