<h1 align="center">ArchiBald</h1>

<p align="center">
  <strong>Draw your project's architecture. Hand it to your AI.</strong>
</p>

<p align="center">
  <a href="https://github.com/Gretsok/ArchiBald/releases/latest"><img alt="Latest version" src="https://img.shields.io/github/v/release/Gretsok/ArchiBald?filter=v*&label=version&color=f26b3a"></a>
  <a href="https://github.com/Gretsok/ArchiBald/actions/workflows/ci.yml"><img alt="Tests" src="https://github.com/Gretsok/ArchiBald/actions/workflows/ci.yml/badge.svg?branch=develop"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-blue"></a>
</p>

<p align="center">
  <a href="#installation">Download</a> ·
  <a href="#getting-started">Getting started</a> ·
  <a href="#connect-an-ai-assistant">Connect an AI</a> ·
  <a href="#work-as-a-team">Work as a team</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="README.fr.md">Français</a>
</p>

![The ArchiBald window: systems of a music streaming service linked by their dependencies, with the inspector open on the Playback system](docs/images/en/overview.png)

AI assistants write code fast, but they guess whatever you didn't tell them. ArchiBald is a desktop
app where you settle the architecture first: which systems exist, what each one is responsible for,
what depends on what, what comes in and what goes out. It turns that graph into precise specs for
your coding assistant.

It doesn't read your code. It records your **intentions**, so that you, your team and your AI agree
before a line is written.

- **Specs that leave no room for guessing.** They say what is required, what is left open, and what
  you haven't decided yet.
- **The AI proposes, you decide.** It works on an isolated copy while you watch. Nothing enters your
  project until you have reviewed it.
- **One project for the whole team.** Everyone edits it at the same time, and every change is signed
  and can be undone.
- **Your data stays with you.** A file on your computer or your own PostgreSQL database. No account,
  no telemetry.

Windows, macOS and Linux · English and French · free and open source (MIT).

## From a graph to specs

You draw the subscription service of a music app:

![Inside the subscription service: on the left, an HTTP endpoint and a scheduled task call two actions; on the right, what comes out: a message, an HTTP call to Payments, an invoice file and an email; below, a structure and an enumeration](docs/images/en/nodes.png)

ArchiBald writes this for your assistant (excerpts):

```markdown
## Entry points
- `Music streaming / Subscriptions` (application)
  - `Subscribe` (HTTP endpoint) — `POST /subscriptions`
  - `Renew` (task)

### Action `Open a subscription`
> Creates an account's trial.

**Author's notes**
> One free trial per account.

**Input**
- `plan: Plan`

**Depends on** (open list)
- `Music streaming / Subscriptions / Announce the trial`
- `Music streaming / Accounts` — Attach to the account

### Enumeration `Status`
> Where a subscription stands.

**Variants** (exhaustive list)
- `Trial(Date)`
- `Active`
- `Cancelled`
```

Every export starts with a short guide that tells the AI how to read it: "exhaustive list" means add
nothing, and whatever is marked as missing must be asked, not invented. Export the whole project or
a single system, in Markdown or JSON.

## What you can do

### Describe a system as precisely as you need

- **Systems inside systems.** Give each one a responsibility, link it to what it relies on, and say
  why. Fields you define once (layer, team, criticality…) are filled in by everything below.
- **What comes in, what goes out.** Applications, external services, HTTP endpoints, scheduled
  tasks, HTTP calls, files, messages and notifications each have their own shape and icon.
  <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>E</kbd> lists every entry and exit of the project.
- **The classes that matter.** Classes, structures, enumerations, interfaces and traits, with their
  attributes, methods and types. Use a type from another system and ArchiBald adds the missing
  dependency. <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>D</kbd> lists every data model of the project.
- **The rest in your own words.** Comments, and links to a web page or a project file, are handed to
  the AI along with the specs.

ArchiBald also points out what is missing, such as an empty description, a dependency cycle or a
required field left blank, without ever blocking you.

![Inside the Playback system, in dark mode: the Player, Queue and Download classes with their attributes and methods](docs/images/en/classes.png)

### Let an AI propose, and stay in charge

![Claude is building a Podcasts system: the new blocks appear one by one in the graph, with a bar to pause, change speed or skip](docs/images/en/live.png)

Claude Code, Claude Desktop and other [MCP](https://modelcontextprotocol.io) assistants connect to
your project through the included server.

1. **They work apart.** Each piece of work goes into a **transaction**, an isolated copy, like a Git
   branch.
2. **You watch.** They open ArchiBald on your project if it isn't open, and the graph builds itself
   block by block as they write. Pause, speed up or skip to the result.
3. **You review.** See what changed, item by item, then apply it or discard it.
4. **You can go back.** Once applied, the work is one entry in the history, and you can undo it.

![Review of a transaction proposed by Claude: a Podcasts system, a class, two dependencies and a completed description](docs/images/en/review.png)

### Work on it together, live

![Several people on one project: the history lists a class added by Malik, a system changed by Léa and Claude's podcasts applied by Camille, while a banner announces "Project updated outside this window"](docs/images/en/team.png)

Put the project in a shared PostgreSQL database and the whole team opens it at once. Other people's
changes show up within about two seconds, without moving your view or interrupting what you type.

- **Changes combine.** Two people changing different fields of the same system both keep their work.
  On the same field, the latest change wins and the previous value stays in the history.
- **Nothing is overwritten behind your back.** Edit something a colleague has just deleted, and
  ArchiBald tells you instead of bringing it back.
- **Big changes can wait for a review.** Work in a transaction and apply it once the team agrees.

## Built to be relied on

- **Nothing gets lost.** Changes are saved as you go, and each one enters a history that is never
  rewritten: undoing an old change adds a new entry.
- **Private by design.** ArchiBald contacts GitHub to look for and download new versions, and you can
  turn the daily check off. Beyond that, it only talks to the database you choose. Connections to a
  shared database are encrypted by default, and its password is never saved.
- **No lock-in.** Projects are plain SQLite or PostgreSQL databases, exported to Markdown or JSON
  whenever you like, from the app or the command line.
- **No surprise updates.** The launcher keeps several versions side by side, and a team can pin its
  project to one of them.
- **Usable by everyone.** Everything can be done from the keyboard, every control has a name for
  screen readers, and nothing relies on color alone. Light and dark themes, adjustable interface
  size; animations and sounds can be turned down or off.
- **Tested on every change.** About a thousand automated tests run on Windows, macOS and Linux, and
  against a real PostgreSQL server. Dependencies are scanned for known vulnerabilities and
  incompatible licenses. ArchiBald is written in Rust, with no `unsafe` code of its own.

## Every feature

**Describing the project**

| | |
|---|---|
| Structure | Systems, applications and external systems, nested up to 64 levels deep |
| Behaviour | Actions, with a typed or free-text input and output |
| Entry points | HTTP endpoints (method, route) and tasks (when they run, how often they repeat) |
| Exit points | HTTP calls (address, what is sent, the response), files, messages (queue, event, webhook) and notifications (email, SMS, push) |
| Data | Classes, structures, enumerations, interfaces and traits, with what implements them; attributes, methods, parameters and return values; `List<…>` and `Map<…>`, nested if needed; passing by copy or by reference |
| Dependencies | With their reason and the actions, attributes and methods they involve. **Strict** ones forbid the AI from using anything else |
| References | Show a system in another graph without copying it, and find every place that refers to it |
| Metadata | Your own fields, free text or a list of choices, required or not, passed down to the content or kept for one system |
| Context | Comments on every node and member, input and output; links to web pages and, for a project in a file, to local files |
| Checks | Missing names, descriptions, required fields, routes, destinations or schedules; duplicate names; dependency cycles; types used without the matching dependency; entries and exits outside any application |

**Working in the graph**

| | |
|---|---|
| Navigation | Zoom, pan, fit to view, path back to the parent systems, search across systems, classes, attributes and methods |
| Editing | Create, rename, link, reverse a link, change a node's kind, undo and redo |
| Reorganizing | Copy, cut and paste between systems, and copy from one project to another; drag items into a system; "Move to…" |
| Overview | Every entry and exit of the project in one window, and every data model in another, with filters |
| Comfort | Light, dark or system theme, interface size, mouse wheel behaviour, animations, graph effects, sounds (volume and tone) |

**Reviewing and going back**

| | |
|---|---|
| Transactions | Yours or an AI's: open several, switch between them, apply or discard |
| Review | Every addition, change and deletion, field by field; conflicts are settled one item at a time |
| Live changes | The AI's or a colleague's, replayed one by one: pause, speed from ×½ to ×4, list of changes, skip; or shown at once |
| History | Who changed what and when, with the AI's work marked; undo any change, even an old one |
| Connection lost | Unsaved changes are kept and can be retried; ArchiBald warns you before you leave |

**AI, command line and versions**

| | |
|---|---|
| AI assistants | Read the specs, search, list entries and exits, check, read the history, and propose any change you could make yourself. Read-only mode available |
| Exports | Whole project or one system, Markdown or JSON, English or French, with a preview |
| Command line | Create, export, check, browse, review, apply, undo, pin and update projects without opening the app |
| Versions | Install, remove and choose versions; pin a project to one; update an older project only when you agree, keeping a copy if you like, or just read it |

## Installation

Download the **ArchiBald launcher** for your system from the
[latest release](https://github.com/Gretsok/ArchiBald/releases/latest). On first start, it installs
ArchiBald, then keeps several versions side by side: each project opens in the version that fits
it, and a team can pin its project to one version.

| System | Download |
|---|---|
| Windows 10 and 11 (64-bit) | [ArchiBald-Launcher-windows-x86_64.zip](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-Launcher-windows-x86_64.zip) |
| macOS 11 or later (Apple silicon) | [ArchiBald-Launcher-macos-arm64.zip](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-Launcher-macos-arm64.zip) |
| Linux (64-bit) | [ArchiBald-Launcher-linux-x86_64.tar.gz](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-Launcher-linux-x86_64.tar.gz) |

ArchiBald isn't signed by Apple or Microsoft yet, so the first launch needs one extra step.

- **Windows**: unzip, then run `archibald.exe`. If SmartScreen says "Windows protected your PC",
  click **More info**, then **Run anyway**.
- **macOS**: unzip and move `ArchiBald.app` to Applications. Open it once: macOS
  refuses. Then go to **System Settings › Privacy & Security**, scroll down and click **Open
  Anyway**. On macOS 14 and earlier, right-clicking the app and choosing **Open** also works.
- **Linux**: extract, then run `./archibald`. Needs a graphics driver with Vulkan or OpenGL.

Next to it, `archibald-cli` and `archibald-mcp` start the command-line tool and the AI server of
the right version, and `archibald-launcher` manages the installed versions (`archibald-launcher
help`). `SHA256SUMS`, attached to each release, lets you check what you downloaded; the launcher
checks what it installs.

## Getting started

1. Click **New project**, give it a name and choose where to save it.
2. Add systems with **New system** (<kbd>Ctrl</kbd>+<kbd>N</kbd>), and describe what each one
   is responsible for.
3. Select a system and press <kbd>D</kbd> to link it to a system it depends on, then say why in
   the panel on the right.
4. Press <kbd>Enter</kbd> to open a system, then add classes with **New class**
   (<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>N</kbd>), or another kind of node with
   <kbd>N</kbd>. <kbd>Backspace</kbd> takes you back up.
5. Click **Export for AI** (<kbd>Ctrl</kbd>+<kbd>E</kbd>) and copy the specs into your assistant.

Everything is saved as you go. <kbd>Ctrl</kbd>+<kbd>Z</kbd> undoes, <kbd>Ctrl</kbd>+<kbd>P</kbd>
finds anything by name, and **⋯ › History…** shows every change and who made it.

## Connect an AI assistant

`archibald-mcp` lets an assistant that speaks [MCP](https://modelcontextprotocol.io) (Claude Code,
Claude Desktop and others) read and change a project, even while it's open in ArchiBald.

The simplest way: open your project, click **⋯ › Connect an AI…**, and copy the configuration
shown for Claude Code or Claude Desktop. With Claude Code, it looks like this:

```sh
claude mcp add archibald -- /path/to/archibald-mcp /path/to/my-project.archibald
```

By default the AI only writes in its own transaction: nothing reaches your project until you
have reviewed and applied it. Add `--read-only` to let it read only, or `--allow-apply` to let it
apply its own work (the history still lets you undo it).

These options limit the server, not the assistant: an AI that also has a terminal could change the
project file without going through it. The [server's documentation](crates/archibald-mcp/README.md)
(in French) explains how to guarantee the review.

## Command line

```sh
archibald-cli export my-project.archibald -o specs.md         # specs as Markdown (or --format json)
archibald-cli export my-project.archibald --system "Orders"   # a single system
archibald-cli check my-project.archibald                      # list what's missing
archibald-cli transaction list my-project.archibald           # transactions waiting for review
```

| Command | What it does |
|---|---|
| `new` | Create an empty project |
| `export`, `tree` | Write the specs, print the system hierarchy |
| `check` | List what's missing; the exit code lets a script or CI fail on errors (`--strict` includes warnings) |
| `transaction` | List, show, apply or discard transactions |
| `history`, `revert` | List the changes, undo one |
| `pin`, `upgrade` | Pin the project to a version, update its format |
| `grants` | Print the PostgreSQL rights a team member needs |

`archibald-cli <command> --help` lists the options. Wherever a project
is expected, you can give a file or the address of a shared project.

## Work as a team

On your own, a project is a single `.archibald` file. To work on it together, put it on a
PostgreSQL server that everyone can reach:

1. Create an empty database on the server, and an account for each person.
2. One person clicks **Remote database…** on the home screen, chooses **Create a project in this
   database**, gives the project a name, fills in the host, port, database, user and password,
   and clicks **Create project**.
3. Everyone else clicks **Remote database…**, chooses **Open the project in this database**,
   enters the same details with their own account, and clicks **Connect**.

4. The person who created the project gives the others their rights: `archibald-cli grants <role>`
   prints the statements to run on the database.

Then work as usual: the others' changes come in by themselves, and **⋯ › History…** shows who
did what.

- The password is never saved: the app asks for it each time you open the project.
- Keep **Encrypted connection (TLS)** ticked, as it is by default, whenever the database is reached
  over the internet.
- Access is managed with PostgreSQL accounts: anyone with these rights can change the project.
- The command-line tool and the AI server take an address such as
  `postgres://lea@db.example.com/music` and read the password from the `ARCHIBALD_PGPASSWORD`
  environment variable.

Sharing a `.archibald` file through a synced folder (Dropbox, OneDrive…) to edit it at the same
time isn't safe: use a shared database for that.

## Build from source

You need [Rust](https://rustup.rs) (stable). On Linux, also install the packages listed in
[CONTRIBUTING.md](CONTRIBUTING.md#compiler).

```sh
git clone https://github.com/Gretsok/ArchiBald.git
cd ArchiBald
cargo run --release -p archibald-app
```

## Contributing

Bug reports and ideas are welcome in [issues](https://github.com/Gretsok/ArchiBald/issues), in
English or French. To change the code, read [CONTRIBUTING.md](CONTRIBUTING.md) (in French). To
report a security issue, see [SECURITY.md](SECURITY.md).

## License

ArchiBald is released under the [MIT license](LICENSE). The bundled fonts, Inter, Plus Jakarta
Sans and IBM Plex Mono, are under the SIL Open Font License 1.1
(see `crates/archibald-canvas/assets/fonts/`).
