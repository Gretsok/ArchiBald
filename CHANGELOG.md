# Changelog

Every change that matters to ArchiBald users, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and version numbers follow
[Semantic Versioning](https://semver.org/). French version: [CHANGELOG.fr.md](CHANGELOG.fr.md).

## [Unreleased]

## [0.1.0] - 2026-12-18

First public version.

### Added

- **Your architecture as a graph.** Systems nested inside systems, dependencies between them,
  classes with their attributes and methods, on a canvas you can zoom and pan. Open a system to
  work inside it.
- **Metadata that cascades.** A system defines fields (layer, owner, criticality…) that every
  system and class inside it fills in.
- **Diagnostics that inform, never block.** Missing descriptions, cycles, a class typed from a
  system you don't depend on: ArchiBald points them out and lets you decide.
- **Specs for an AI.** Export the whole project or a single system as Markdown or JSON, in English
  or French, ready to hand to a coding assistant.
- **AI assistants can work on your project.** The bundled MCP server (`archibald-mcp`) lets Claude
  and other assistants read the project and propose changes in their own transaction. You review
  the proposal in ArchiBald, then apply or discard it.
- **Git-style history.** Every change is a signed commit. Transactions are isolated copies, merged
  field by field, with conflicts settled one item at a time. Any commit can be undone by a new one.
- **Command-line tool.** `archibald-cli` creates, exports, checks, reviews and applies without
  opening the app.
- **Local or shared storage.** Each project is a single SQLite file, or lives in a PostgreSQL
  database shared by a team.
- **Comfortable to use.** Light and dark themes, English and French, adjustable interface scale,
  short animations that can be reduced.
- **Keyboard and screen readers.** Everything works from the keyboard (F1 lists the shortcuts) and
  every control has an accessible name.

[Unreleased]: https://github.com/Gretsok/ArchiBald/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/Gretsok/ArchiBald/releases/tag/v0.1.0
