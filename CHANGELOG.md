# Changelog

Every change that matters to ArchiBald users, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and version numbers follow
[Semantic Versioning](https://semver.org/). French version: [CHANGELOG.fr.md](CHANGELOG.fr.md).

## [Unreleased]

### Added

- **ArchiBald keeps a log, and tells you after a crash.** The next time it starts, a window says what
  happened, shows the log and offers to report the problem on GitHub with the version and the place
  already filled in. Nothing is sent without you, and the log stays on your computer. "Application
  logs", in the "…" menu, opens their folder.
- **All your data models in one window.** Ctrl+Shift+D, or the "{ }" button in the top bar, lists the
  classes, structures, enumerations, interfaces and traits of the project, arranged by system. Search
  by name, attribute or kind, and read beside the list what each one contains and what uses it.
- **Interfaces and traits.** Add one like a class, then say in "Implements" which classes follow it. A
  dashed arrow shows it on the graph, and the export tells the AI.
- **A dependency can name what it involves.** In its details, link it to the actions, attributes and
  methods concerned. ArchiBald also shows there the ones it finds by itself in the content of the two
  systems.

### Changed

- **Saved projects change format** to hold these additions. ArchiBald asks you when it opens one, and
  can keep a copy. An older version will no longer open a converted project.
- **The AI describes what your project does more clearly.** It now knows what each kind of node
  stands for. What a system does becomes actions, with inputs and outputs typed by your data
  structures, instead of text on the dependencies. ArchiBald reviews its work and tells it what is
  missing.
- **The AI opens ArchiBald as soon as it uses it**, even just to read your project, and no longer only
  before its first change.
- **Actions created by an AI read from left to right**, in the order they happen.
- **ArchiBald draws with the most economical graphics card.** On a laptop with two of them, it woke
  the powerful one for nothing and used more memory.

### Fixed

- **A frame that the system refuses to show is asked for again right away.** The window could keep an
  empty or old image until the next movement, especially when it wasn't in front.
- **An AI can change a very large project again.** Beyond about 25,000 nodes, opening a transaction
  failed. Transactions also take much less room in the file.
- **A large project uses about half as much memory**, above all while an AI works on it.
- **The AI finds its way in a very large project.** It received everything at once, far more than it
  can read. ArchiBald now shows it a view that fits, and tells it where to look next.
- **A name in Arabic, Chinese or emoji no longer spills out of its card** when no installed font can
  draw it.
- **In a small window, the buttons of "Export for AI" stay visible.**
- **In a small, enlarged window, "New system" no longer leaves the screen.** The buttons that no longer
  fit are in the "…" menu.
- **`archibald-cli` accepts the beginning of a commit or transaction id**, like Git. It only
  recognized the end of the one it shows.
- **The AI reads all of its instructions.** Claude Code cut off the end, including the part about
  transactions and opening the application.
- **ArchiBald starts on a brand-new Windows.** It asked for a Microsoft component,
  `VCRUNTIME140.dll`, which other programs often install but Windows itself does not.
- **On a PostgreSQL project, a connection cut between two actions no longer makes the next one
  fail.** ArchiBald reconnects and carries on. It could report a connection error, to you and to
  the AI, although the server was already answering again.

## [0.4.0] - 2026-12-27

### Added

- **The AI opens ArchiBald so you can watch it work.** Before its first change, it opens your project
  in the application if it isn't open already, and you follow its changes live instead of finding
  them at the end. Tell it not to if you prefer: it doesn't reopen a window you closed.
- **ArchiBald opens straight on a PostgreSQL project** when you start it with the address of the
  database, as it already did with a file.
- **On a Mac, double-clicking a project opens it in ArchiBald**, even when the application is already
  running: your current project is saved, then replaced. This needs launcher 0.3.0, downloaded
  again: letting the launcher update itself is not enough.

### Fixed

- **On a Mac, the window opened by the AI is recognised as ArchiBald**, with its name in the menu bar
  and in the Dock. It used to appear as a nameless program.
- **The Mac installation steps work on recent versions.** Since macOS 15, right-clicking the
  application no longer gets past the first refusal: the README now goes through System Settings.
- **The AI knows it can introduce your project.** ArchiBald told it that it could only rename it, and
  the beginning of the specs stayed empty. It now asks the AI to write what the project is for, with
  a comment and links if needed.
- **The command-line tool shows dates in your own time**, in the history and in the list of
  transactions. They were in universal time (UTC), without saying so. If your time zone cannot be
  found, they stay in UTC and are marked "UTC".

## [0.3.0] - 2026-12-22

### Added

- **New kinds of nodes, easy to tell apart at a glance.** Besides systems, you can now add an
  **application** (a whole that runs as a single executable), an **external system** (a service
  outside the project), an **action** (something a system can do), a **task** (scheduled,
  repeating) and an **HTTP endpoint**. Create them from the graph's menu, the N key or the top
  bar; the inspector changes the kind of an existing node.
- **Actions inside systems.** An action has an input and an output, as typed values, free text or
  both, and can have its own dependencies. A system's card lists its first actions.
- **Say what leaves the program.** Four exit points are available: the **HTTP call** (method,
  address, what is sent, the response), the **file** written, the **message** published for another
  program (queue, event, webhook) and the **notification** sent to someone (email, SMS, push). The
  notch in their left edge sets them apart from entry points, which point to the right.
- **A plan that feels good to handle.** A block pops in when you create it, lifts when you grab it
  and lands with a short tap: a small bounce, a ripple, a glowing grid, neighbours that quiver.
  Arrows draw themselves and deleted blocks shrink away. "Graph effects" in the menu offers none,
  light or generous; reduced animations turn them all off.
- **Quiet sounds for each gesture**: creating, moving, linking, deleting, undoing, applying a
  transaction, and small clicks for the buttons, checkboxes and fields. They match the kind of block
  and vary when you repeat an action. ArchiBald asks whether to keep them when you open your first
  project. "Sounds" in the menu sets the volume and the tone (soft, wood, bubble or glass), and
  Ctrl+Shift+M turns the sound off or back on. Typing stays silent.
- **Watch the AI build the project live.** As soon as an AI starts writing, ArchiBald follows it: the
  graph builds up block by block before your eyes, and the view moves from system to system with it.
  A bar shows what is arriving and how far along it is: pause (Ctrl+Shift+L), speed from ×½ to ×4,
  the list of changes, and "Skip" (Ctrl+Shift+R) to go straight to the result. A colleague's changes
  are replayed the same way. ArchiBald waits until you have finished your gesture or your typing, and
  never takes you out of your own transaction. "Live changes" in the menu sets it all.
- **Every entry and exit in one place.** Ctrl+Shift+E shows the project's tasks, HTTP endpoints and
  exit points, sorted by application and system. Filter by direction, name, address or file, then
  press Enter to go to the node.
- **Refer to a system from another graph.** "New reference…" adds a node that points to a system
  described elsewhere, without copying it. Double-click to go there; "Show references", in the
  target's menu, lists every reference to it.
- **Structures and enumerations**, alongside classes. Like a class, they can be marked exhaustive
  or left for the AI to complete.
- **Arrays and dictionaries.** A type can be written `List<Order>` or `Map<String, Price>`, nested
  if needed. The dependency on the class's system is still added for you.
- **Comments everywhere.** Every node, attribute, method, parameter, return value, input and output
  takes free-form notes, passed on to the AI with the specs.
- **Context links on every node**: web pages and, for a project saved in a file, file paths
  relative to its folder.
- **Refresh on demand.** The "Refresh" button or F5 reloads the project right away when you know a
  colleague has just changed it.
- **AIs know about all this.** Through the MCP server they read and create all these nodes, and are
  told to always pick the most specific one and to write precise, easy-to-read text. They list every
  entry and exit point the work needs, even those you didn't mention, and tell you what they assumed.
- **Choose what the mouse wheel does.** On a Mac, a mouse with smooth scrolling (Magic Mouse,
  Logitech mice) looks like a trackpad, so its wheel panned the graph instead of zooming.
  "Settings > Mouse wheel" sets it to "Zooms", "Pans the graph" or "Automatic", as before. Shift
  still pans and pinching still zooms.

### Changed

- **The project format changes.** Opening a project from an earlier version offers to update it,
  keeping a copy if you like. On PostgreSQL, the maintainer must then grant members their rights
  again with `archibald-cli grants <role>`.
- **Exports describe all the new nodes**, with "Entry points" and "Exit points" sections. JSON
  moves to version 2: version 1 fields keep their names and meaning.

### Security

- **Context links no longer open just anything.** Only web pages, email addresses and files open;
  an address that could start a program is refused, and the inspector says why. A link to a file on
  your computer or outside the project folder still opens, but shows a warning with its real target.
- **Versions are now signed.** "ArchiBald versions" checks that a version really comes from the
  project before installing it. Files of versions already published can no
  longer be swapped unnoticed.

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

[Unreleased]: https://github.com/Gretsok/ArchiBald/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/Gretsok/ArchiBald/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/Gretsok/ArchiBald/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/Gretsok/ArchiBald/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Gretsok/ArchiBald/releases/tag/v0.1.0
