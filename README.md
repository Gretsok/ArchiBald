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
nothing else should be added.

### Let an AI propose, and stay in control

![Reviewing a transaction proposed by Claude: a new Podcasts system, a new class, two dependencies and a filled-in description](docs/images/en/review.png)

AI assistants connect through the bundled MCP server. They read the project and work in their own
**transaction**, an isolated copy, like a Git branch. You see what they changed, item by item,
then apply it or discard it. Every change, yours or theirs, lands in a history you can undo
commit by commit.

### Hand precise specs to your assistant

![The "Export for AI" window showing the generated Markdown specs](docs/images/en/export.png)

Export the whole project or a single system, as Markdown or JSON, in English or French. Copy it
into a chat or save it next to your code. ArchiBald also points out what's missing (an empty
description, a dependency cycle, a required field left blank) without ever stopping you.

### And also

- **Light and dark themes**, adjustable interface scale, animations you can reduce.
- **Keyboard first**: everything works without a mouse. Press <kbd>F1</kbd> to see the shortcuts.
- **Screen readers**: every control has an accessible name.
- **A file per project** (SQLite), or a **PostgreSQL** database to share with a team.
- **A command-line tool** to export, check and review without opening the app.

## Installation

Download the archive for your system from the
[latest release](https://github.com/Gretsok/ArchiBald/releases/latest):

| System | Download |
|---|---|
| Windows 10 and 11 (64-bit) | [ArchiBald-windows-x86_64.zip](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-windows-x86_64.zip) |
| macOS 11 or later (Apple silicon) | [ArchiBald-macos-arm64.zip](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-macos-arm64.zip) |
| Linux (64-bit) | [ArchiBald-linux-x86_64.tar.gz](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-linux-x86_64.tar.gz) |

ArchiBald isn't signed by Apple or Microsoft yet, so the first launch needs one extra step.

- **Windows**: unzip, then run `archibald.exe`. If SmartScreen says "Windows protected your PC",
  click **More info**, then **Run anyway**.
- **macOS**: unzip and move `ArchiBald.app` to Applications. The first time, right-click it and
  choose **Open**. If macOS still refuses, go to **System Settings › Privacy & Security** and
  click **Open Anyway**.
- **Linux**: extract, then run `./archibald`. Needs a graphics driver with Vulkan or OpenGL.

Each archive also holds `archibald-cli` and `archibald-mcp`, the command-line tool and the AI
server. `SHA256SUMS`, attached to each release, lets you check what you downloaded.

## Getting started

1. Click **New project**, give it a name and choose where to save it.
2. Add systems with **New system** (<kbd>Ctrl</kbd>+<kbd>N</kbd>), and describe what each one
   is responsible for.
3. Select a system and press <kbd>D</kbd> to link it to a system it depends on, then say why in
   the panel on the right.
4. Press <kbd>Enter</kbd> to open a system, then add classes with **New class**
   (<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>N</kbd>). <kbd>Backspace</kbd> takes you back up.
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
apply its own work (the history still lets you undo it). The server's options and limits are
described in [crates/archibald-mcp/README.md](crates/archibald-mcp/README.md) (in French).

## Command line

```sh
archibald-cli export my-project.archibald -o specs.md   # specs as Markdown (or --format json)
archibald-cli check my-project.archibald                # list what's missing
archibald-cli transaction list my-project.archibald     # transactions waiting for review
archibald-cli --help                                    # every command
```

## Storing a project

A project is a single `.archibald` file (SQLite) that you can copy, back up or put in a shared
folder. To work as a team on the same project, choose **Remote database…** on the home screen and
connect to PostgreSQL. The app asks for the password and never saves it; the command-line tool and
the AI server read it from the `ARCHIBALD_PGPASSWORD` environment variable.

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
