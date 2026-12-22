<h1 align="center">ArchiBald</h1>

<p align="center">
  <strong>Draw your project's architecture. Hand it to your AI.</strong>
</p>

<p align="center">
  <a href="https://github.com/Gretsok/ArchiBald/releases/latest"><img alt="Latest version" src="https://img.shields.io/github/v/release/Gretsok/ArchiBald?label=version&color=f26b3a"></a>
  <a href="https://github.com/Gretsok/ArchiBald/actions/workflows/ci.yml"><img alt="Tests" src="https://github.com/Gretsok/ArchiBald/actions/workflows/ci.yml/badge.svg?branch=develop"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-blue"></a>
</p>

<p align="center">
  <a href="#installation">Download</a> ·
  <a href="#getting-started">Getting started</a> ·
  <a href="#work-as-a-team">Work as a team</a> ·
  <a href="#connect-an-ai-assistant">Connect an AI</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="README.fr.md">Français</a>
</p>

![The ArchiBald window: systems of a music streaming service linked by their dependencies, with the inspector open on the Playback system](docs/images/en/overview.png)

ArchiBald is a desktop app for sketching the architecture of a software project as a graph: the
systems it is made of, what each one is responsible for, which ones depend on which, and the
classes inside them. From that graph it writes precise specs, ready to hand to an AI coding
assistant.

It doesn't read your code. It records your **intentions**, the direction you want the code to
take, so that you and your AI agree on it before a line is written.

Use it on your own, in a single file, or **as a team on a shared database**: everyone works on the
same project at the same time, AI assistants included.

Windows, macOS and Linux · English and French · free and open source.

## What you can do

### Sketch your systems at any depth

Systems can contain other systems. Give each one a responsibility, link it to the systems it
relies on, and say why. Open a system to work inside it. Fields you define once (layer, team,
criticality…) are filled in by everything below.

### Describe the classes that matter

![Inside the Playback system, in dark mode: the Player, Queue and Download classes with their attributes and methods](docs/images/en/classes.png)

Attributes, methods, parameters and return types. Give an attribute the type of a class from
another system and ArchiBald adds the missing dependency for you. Mark a list as exhaustive when
nothing else should be added. **Structures**, **enumerations** and collections (`List<Track>`,
`Map<Currency, Amount>`) work the same way.

### Say the rest in your own words

Not everything fits in a diagram. Add a **comment** to any node or attribute, and **context
links** to a web page or a project file. Your AI assistant gets them along with the specs.

### Show what comes in and what goes out

![Inside the subscription service: on the left, an HTTP endpoint and a scheduled task call two actions; on the right, what comes out: a message, an HTTP call to Payments, an invoice file and an email; below, a structure and an enumeration](docs/images/en/nodes.png)

Mark whatever runs as a single executable as an **application**, third-party services as **external
systems**, and place scheduled **tasks** and **HTTP endpoints** where they live.
On the other side, say what the program produces: **HTTP calls**, **files**, **messages** for other
programs, **notifications** to people.
<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>E</kbd> lists all these entries and exits. **Actions** say what each
system can do, with their input and output. Each kind has its own shape and icon.

Need a system described elsewhere? Add a **reference**: it points to that system without copying
it, and a double-click takes you there.

### Work on it together, live

![Several people on one project: the history lists a class added by Malik, a system changed by Léa and Claude's podcasts applied by Camille, while a banner announces "Project updated outside this window"](docs/images/en/team.png)

Put the project on a shared PostgreSQL database and the whole team opens it at once, wherever
they are. What the others change shows up within about two seconds, without moving your view or
interrupting what you're typing; <kbd>F5</kbd> asks for it right away. Each person's AI assistant can connect to it too.

- **Edits combine.** Two people changing different fields of the same system both keep their
  work. On the same field, the latest change wins, and the earlier value stays in the history.
- **Nothing is overwritten behind your back.** Edit something a colleague has just deleted, and
  ArchiBald tells you instead of bringing it back.
- **Every change is signed.** The history shows who did what, and any change can be undone,
  whoever made it.
- **Big changes can wait for review.** Work in a transaction, an isolated copy, and apply it
  once the team agrees.

See [Work as a team](#work-as-a-team) to set it up.

### Let an AI propose, and stay in control

![Reviewing a transaction proposed by Claude: a new Podcasts system, a new class, two dependencies and a filled-in description](docs/images/en/review.png)

AI assistants connect through the bundled MCP server. They read the project and work in their own
**transaction**, an isolated copy, like a Git branch. While they write, ArchiBald follows them: the
graph builds up block by block before your eyes, at the speed you choose, or all at once with
"Skip". Then you see what they changed, item by item,
then apply it or discard it. Every change, yours or theirs, lands in a history you can undo
commit by commit.

### Hand precise specs to your assistant

![The "Export for AI" window showing the generated Markdown specs](docs/images/en/export.png)

Export the whole project or a single system, as Markdown or JSON, in English or French. Copy it
into a chat or save it next to your code. ArchiBald also points out what's missing (an empty
description, a dependency cycle, a required field left blank) without ever stopping you.

### And also

- **Light and dark themes**, adjustable interface scale, animations you can reduce.
- **Pleasant to handle**: blocks pop in, lift and land with a soft thud. Sounds and effects can be
  adjusted, or muted with a shortcut.
- **Keyboard first**: everything works without a mouse. Press <kbd>F1</kbd> to see the shortcuts.
- **Screen readers**: every control has an accessible name.
- **A single file per project** when you work alone, easy to copy and back up.
- **A command-line tool** to export, check and review without opening the app.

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
- **macOS**: unzip and move `ArchiBald.app` to Applications. The first time, right-click it and
  choose **Open**. If macOS still refuses, go to **System Settings › Privacy & Security** and
  click **Open Anyway**.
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
apply its own work (the history still lets you undo it). The server tells it to always pick the
most specific kind of node and to write easy-to-read text. The server's options and limits are
described in [crates/archibald-mcp/README.md](crates/archibald-mcp/README.md) (in French).

## Command line

```sh
archibald-cli export my-project.archibald -o specs.md   # specs as Markdown (or --format json)
archibald-cli check my-project.archibald                # list what's missing
archibald-cli transaction list my-project.archibald     # transactions waiting for review
archibald-cli --help                                    # every command
```

## Work as a team

On your own, a project is a single `.archibald` file. To work on it together, put it on a
PostgreSQL server that everyone can reach:

1. Create an empty database on the server, and an account for each person.
2. One person clicks **Remote database…** on the home screen, chooses **Create a project in this
   database**, gives the project a name, fills in the host, port, database, user and password,
   and clicks **Create project**.
3. Everyone else clicks **Remote database…**, chooses **Open the project in this database**,
   enters the same details with their own account, and clicks **Connect**.

Then work as usual: the others' changes come in by themselves, and **⋯ › History…** shows who
did what.

- The password is never saved: the app asks for it each time you open the project.
- Tick **Encrypted connection (TLS)** as soon as the database is reached over the internet.
- Anyone who can connect to the database can change the project: access is managed with
  PostgreSQL accounts.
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
