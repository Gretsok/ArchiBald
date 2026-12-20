# Changelog

Every change that matters to ArchiBald users, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and version numbers follow
[Semantic Versioning](https://semver.org/). French version: [CHANGELOG.fr.md](CHANGELOG.fr.md).

## [Unreleased]

### Added

- **Choose what the mouse wheel does.** On a Mac, a mouse with smooth scrolling (Magic Mouse,
  Logitech mice) looks like a trackpad, so its wheel panned the graph instead of zooming.
  "Settings > Mouse wheel" sets it to "Zooms", "Pans the graph" or "Automatic", as before. Shift
  still pans and pinching still zooms.

## [0.2.0] - 2026-12-19

### Added

- **Projects are updated only when you say so.** Opening a project saved by an older version now
  asks first: update it, keeping a copy at the old format if you like, or just read it. A project
  read this way can be updated later from the banner at the top of the window.
- **Read-only when a newer version takes over.** If a team member updates a shared project with a
  newer version of ArchiBald, your window switches to read-only instead of failing to save, and
  tells you how many unsaved changes could not be kept.
- **Offer to pin a shared project.** The first time its maintainer opens a PostgreSQL project, the
  app offers to pin it to the version in use, so the whole team stays on it.
- **New versions, announced quietly.** Started from the launcher, ArchiBald looks once a day for a
  new version and offers it at the bottom of the home screen; it installs in the background.
  "Settings > ArchiBald versions…" lists the installed and published versions, installs or removes
  them, chooses the default one, and turns the daily check off. "Connect an AI" now hands the AI
  the launcher's server, which picks the right version for each project.
- **Pin a project to a version of ArchiBald.** `archibald-cli pin my-project.archibald 0.3` keeps
  every member of a team on the same version: newer versions are no longer offered to whoever
  opens it, patches still are. Only the maintainer of the project can change it.
- **Update a project explicitly.** A project saved by an older version is now read as it is, and
  updated only on request: `archibald-cli upgrade my-project.archibald --backup copy.archibald`
  keeps a copy at the old format, for the members still on the older version.
- **Team rights on PostgreSQL.** `archibald-cli grants <role>` prints the rights that let a team
  member read and change the project without updating or pinning it.
- **Own metadata.** A system, the project included, can now have metadata of its own: fields it
  fills in for itself and does not pass down to the systems inside it. They appear in the
  inspector, on the system's card and in the exports, and AI assistants can create them too.
- **Copy and paste between systems.** Select items in the graph, press Ctrl+C (or "Copy" in their
  menu), open another system and press Ctrl+V (or "Paste here" on the background). A copied system
  brings everything it contains: systems, classes, dependencies and metadata. Pasting works from
  one project to another too.
- **Cut to move.** Ctrl+X (or "Cut") fades the items until you paste them: they then move where you
  paste, keeping their links. Escape cancels the cut.
- **Drag items into a system.** Drop items onto a system in the graph, or onto a system in the path
  at the top of the window, to move them inside it.

### Changed

- **"Move to…" places items beside what the destination already contains**, instead of where they
  were in their former system, so they no longer land on top of other items.
- **ArchiBald is now installed with its launcher.** Download `ArchiBald-Launcher-…` for your system
  once: it installs this version and the next ones, and opens each project with the version that
  fits it. The `ArchiBald-…` archives are the versions the launcher installs.
- **Clearer metadata names in the inspector.** A system now shows "Inherited metadata" (with the
  system each one comes from), "Own metadata" and "Metadata passed down", which replaces "Fields
  defined here" and says that every system inside it is asked to fill them in.
- **Projects updated by this version no longer open in 0.1.0.** The update is only made when you
  accept it, and can keep a copy that 0.1.0 still opens.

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

[Unreleased]: https://github.com/Gretsok/ArchiBald/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/Gretsok/ArchiBald/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Gretsok/ArchiBald/releases/tag/v0.1.0
