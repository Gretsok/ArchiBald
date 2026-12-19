//! Le lanceur : un petit programme sans fenêtre qui, à chaque démarrage, choisit la version
//! installée d'ArchiBald qui convient au projet, puis la démarre. Conception :
//! `docs/lanceur-et-versions.md`.
//!
//! Le même programme porte plusieurs noms, à la façon de `rustup` : `archibald` démarre
//! l'application, `archibald-cli` la CLI, `archibald-mcp` le serveur MCP, et `archibald-launcher`
//! gère les versions installées.

mod manage;
mod update;

use archibald_i18n::Lang;
use archibald_store::{Location, PostgresConfig, Store};
use archibald_versions::{
    Choice, Client, Family, Layout, Line, Need, Platform, Project, Release, Request, Version,
    choose,
};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// Version du lanceur lui-même (famille `launcher-v…`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Demande une version précise, comme `+0.3.2` en premier argument.
pub const VERSION_VARIABLE: &str = "ARCHIBALD_VERSION";
/// Donné à la version démarrée : le dossier du lanceur, où elle trouve `archibald-mcp` à confier à
/// une IA et `archibald` pour rouvrir un projet dans une autre version.
pub const LAUNCHER_VARIABLE: &str = "ARCHIBALD_LAUNCHER";
/// Mot de passe d'une base PostgreSQL, comme pour la CLI et le serveur MCP.
const PASSWORD_VARIABLE: &str = "ARCHIBALD_PGPASSWORD";
/// Code de sortie quand la version voulue n'est pas installée (CLI et serveur MCP).
const EXIT_MISSING: u8 = 3;

/// Ce que démarre le lanceur, selon le nom sous lequel on l'appelle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    App,
    Cli,
    Mcp,
    /// `archibald-launcher` : gestion des versions.
    Manage,
}

impl Tool {
    /// Depuis le nom de l'exécutable, sans extension ni casse (Windows).
    pub fn from_exe(stem: &str) -> Self {
        match stem.to_ascii_lowercase().as_str() {
            "archibald" => Self::App,
            "archibald-cli" => Self::Cli,
            "archibald-mcp" => Self::Mcp,
            _ => Self::Manage,
        }
    }

    /// Nom du binaire dans le dossier d'une version.
    pub fn binary(self) -> Option<String> {
        let name = match self {
            Self::App => "archibald",
            Self::Cli => "archibald-cli",
            Self::Mcp => "archibald-mcp",
            Self::Manage => return None,
        };
        Some(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }

    /// L'application a une fenêtre pour poser ses questions ; la CLI et le serveur MCP n'ont que
    /// leur sortie d'erreur.
    fn has_window(self) -> bool {
        self == Self::App
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidVersion(pub String);

/// Sépare un `+0.3.2` de tête des arguments à transmettre. Sans lui, `env_version` (la variable
/// `ARCHIBALD_VERSION`) en tient lieu.
pub fn split_explicit(
    mut args: Vec<OsString>,
    env_version: Option<String>,
) -> Result<(Option<Version>, Vec<OsString>), InvalidVersion> {
    let parse = |text: &str| Version::parse(text).map_err(|_| InvalidVersion(text.to_owned()));
    let head = args
        .first()
        .and_then(|a| a.to_str())
        .and_then(|a| a.strip_prefix('+'));
    if let Some(text) = head {
        let version = parse(text)?;
        args.remove(0);
        return Ok((Some(version), args));
    }
    let version = env_version
        .filter(|v| !v.is_empty())
        .map(|v| parse(&v))
        .transpose()?;
    Ok((version, args))
}

/// Le projet que désignent les arguments : le premier qui est un projet ArchiBald (fichier ou
/// adresse PostgreSQL) et dont on peut lire les paramètres. Les autres arguments (fichier de
/// sortie, options) sont ignorés ; si aucun ne convient, on démarre comme sans projet, et la
/// version démarrée dira elle-même ce qui ne va pas.
pub fn project_of(args: &[OsString], password: Option<&str>) -> Option<Project> {
    args.iter().filter_map(|a| a.to_str()).find_map(|arg| {
        let location = if arg.starts_with("postgres://") || arg.starts_with("postgresql://") {
            let mut config = PostgresConfig::from_url(arg).ok()?;
            if config.password.is_empty() {
                config.password = password.unwrap_or_default().to_owned();
            }
            Location::Postgres(config)
        } else {
            let path = PathBuf::from(arg);
            if !path.is_file() {
                return None;
            }
            Location::Sqlite(path)
        };
        let info = Store::inspect(&location).ok()?;
        Some(Project {
            format: info.format,
            pin: info.pin.map(|p| Line {
                major: p.major,
                minor: p.minor,
            }),
        })
    })
}

/// La version publiée qui comblerait un manque : la version exacte demandée, le dernier
/// correctif de la lignée figée, ou la dernière version stable.
pub fn pick_release<'a>(releases: &'a [Release], need: &Need) -> Option<&'a Release> {
    let app = releases.iter().filter(|r| r.family == Family::App);
    match need {
        Need::Exact(v) => app.into_iter().find(|r| &r.version == v),
        Need::Line(line) => app
            .filter(|r| r.is_stable() && line.contains(&r.version))
            .max_by(|a, b| a.version.cmp(&b.version)),
        // Le format des versions publiées n'est connu qu'une fois installées : la plus récente
        // écrit le plus récent.
        Need::Format(_) | Need::Any => app
            .filter(|r| r.is_stable())
            .max_by(|a, b| a.version.cmp(&b.version)),
    }
}

/// Le lanceur tel qu'il tourne : où sont les versions, dans quelle langue parler.
struct Launcher {
    layout: Layout,
    lang: Lang,
    tool: Tool,
}

impl Launcher {
    fn message(&self, text: &str) {
        if self.tool.has_window() {
            rfd::MessageDialog::new()
                .set_title(self.lang.tr("launcher.title"))
                .set_description(text)
                .set_level(rfd::MessageLevel::Error)
                .show();
        } else {
            eprintln!("{text}");
        }
    }

    fn confirm(&self, text: &str) -> bool {
        rfd::MessageDialog::new()
            .set_title(self.lang.tr("launcher.title"))
            .set_description(text)
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            == rfd::MessageDialogResult::Yes
    }

    fn describe(&self, need: &Need) -> String {
        match need {
            Need::Exact(v) => self
                .lang
                .tr_with("launcher.missing_exact", &[("version", &v.to_string())]),
            Need::Line(line) => self
                .lang
                .tr_with("launcher.missing_line", &[("line", &line.to_string())]),
            Need::Format(_) => self.lang.tr("launcher.missing_format").to_owned(),
            Need::Any => self.lang.tr("launcher.missing_any").to_owned(),
        }
    }

    /// Ce qu'on peut taper pour combler le manque.
    fn install_argument(need: &Need) -> String {
        match need {
            Need::Exact(v) => v.to_string(),
            Need::Line(line) => line.to_string(),
            Need::Format(_) | Need::Any => "latest".to_owned(),
        }
    }

    /// Application seulement : propose d'installer ce qui manque, l'installe, et dit si c'est fait.
    fn offer_install(&self, need: &Need) -> bool {
        let Some(platform) = Platform::current() else {
            self.message(self.lang.tr("launcher.no_release"));
            return false;
        };
        let client = Client::new();
        let release = match client.releases() {
            Ok(releases) => pick_release(&releases, need).cloned(),
            Err(e) => {
                self.message(
                    &self
                        .lang
                        .tr_with("launcher.check_failed", &[("reason", &e.to_string())]),
                );
                return false;
            }
        };
        let Some(release) = release else {
            self.message(self.lang.tr("launcher.no_release"));
            return false;
        };
        let version = release.version.to_string();
        let question = format!(
            "{}\n\n{}",
            self.describe(need),
            self.lang
                .tr_with("launcher.install_question", &[("version", &version)])
        );
        if !self.confirm(&question) {
            return false;
        }
        match client.install(&self.layout, &release, platform) {
            Ok(_) => true,
            Err(e) => {
                self.message(&self.lang.tr_with(
                    "launcher.install_failed",
                    &[("version", &version), ("reason", &e.to_string())],
                ));
                false
            }
        }
    }

    fn resolve(&self, request: &Request) -> Result<Choice, archibald_versions::Error> {
        let installed = self.layout.installed()?;
        Ok(choose(&installed, request))
    }

    /// Choisit, installe au besoin, puis démarre. Rend le code de sortie de la version démarrée.
    fn start(&self, args: Vec<OsString>) -> ExitCode {
        let (explicit, args) = match split_explicit(args, std::env::var(VERSION_VARIABLE).ok()) {
            Ok(split) => split,
            Err(InvalidVersion(text)) => {
                self.message(
                    &self
                        .lang
                        .tr_with("launcher.invalid_version", &[("version", &text)]),
                );
                return ExitCode::from(2);
            }
        };
        let password = std::env::var(PASSWORD_VARIABLE).ok();
        let request = Request {
            explicit,
            project: project_of(&args, password.as_deref()),
            default: self.layout.settings().default,
        };
        let mut offered = false;
        loop {
            match self.resolve(&request) {
                Ok(Choice::Use(version)) => return self.run(&version, args),
                Ok(Choice::Missing(need)) => {
                    if self.tool.has_window() && !offered {
                        offered = true;
                        if self.offer_install(&need) {
                            continue;
                        }
                        return ExitCode::from(EXIT_MISSING);
                    }
                    let hint = self.lang.tr_with(
                        "launcher.install_hint",
                        &[("version", &Self::install_argument(&need))],
                    );
                    self.message(&format!("{}\n{hint}", self.describe(&need)));
                    return ExitCode::from(EXIT_MISSING);
                }
                Err(e) => {
                    self.message(&e.to_string());
                    return ExitCode::FAILURE;
                }
            }
        }
    }

    fn run(&self, version: &Version, args: Vec<OsString>) -> ExitCode {
        let Some(binary) = self.tool.binary() else {
            return ExitCode::FAILURE;
        };
        let path = self.layout.version_dir(version).join(binary);
        let failed = |reason: String| {
            self.message(&self.lang.tr_with(
                "launcher.start_failed",
                &[("version", &version.to_string()), ("reason", &reason)],
            ));
            ExitCode::FAILURE
        };
        // Une version plus récente que ce lanceur peut attendre de lui ce qu'il ne sait pas faire.
        match self.layout.manifest(version) {
            Ok(manifest) if !launcher_suffices(&manifest.min_launcher) => {
                self.message(&self.lang.tr_with(
                    "launcher.too_old",
                    &[
                        ("version", &version.to_string()),
                        ("needed", &manifest.min_launcher.to_string()),
                        ("current", VERSION),
                    ],
                ));
                return ExitCode::FAILURE;
            }
            Ok(_) => {}
            Err(e) => return failed(e.to_string()),
        }
        let mut command = Command::new(&path);
        command.args(&args);
        if let Some(dir) = launcher_dir() {
            command.env(LAUNCHER_VARIABLE, dir);
        }
        match run_replacing(command) {
            Ok(code) => code,
            Err(e) => failed(e.to_string()),
        }
    }
}

/// Ce lanceur est-il au moins de la version `needed` ?
pub fn launcher_suffices(needed: &Version) -> bool {
    Version::parse(VERSION).is_ok_and(|own| own >= *needed)
}

/// Dossier du lanceur en cours d'exécution.
fn launcher_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(Path::to_path_buf)
}

/// Unix : le lanceur cède sa place à la version démarrée (même processus, mêmes flux).
#[cfg(unix)]
fn run_replacing(mut command: Command) -> std::io::Result<ExitCode> {
    use std::os::unix::process::CommandExt;
    // `exec` ne revient qu'en cas d'échec.
    Err(command.exec())
}

/// Windows : pas de remplacement de processus ; l'enfant hérite des flux (le serveur MCP parle
/// par stdio) et son code de sortie devient le nôtre.
#[cfg(not(unix))]
fn run_replacing(mut command: Command) -> std::io::Result<ExitCode> {
    let status = command.status()?;
    let code = status.code().unwrap_or(1);
    Ok(ExitCode::from(u8::try_from(code & 0xff).unwrap_or(1)))
}

fn system_lang() -> Lang {
    sys_locale::get_locales()
        .find_map(|locale| Lang::from_locale(&locale))
        .unwrap_or(Lang::En)
}

/// Point d'entrée des deux exécutables.
pub fn main() -> ExitCode {
    let mut args = std::env::args_os();
    let exe = args.next().map(PathBuf::from);
    let stem = std::env::current_exe()
        .ok()
        .or(exe)
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let tool = Tool::from_exe(&stem);
    let lang = system_lang();
    update::clean_leftovers();
    let layout = match Layout::from_env() {
        Ok(layout) => layout,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let launcher = Launcher { layout, lang, tool };
    let args: Vec<OsString> = args.collect();
    match tool {
        Tool::Manage => manage::run(&launcher.layout, lang, args),
        _ => launcher.start(args),
    }
}

#[cfg(test)]
mod tests;
