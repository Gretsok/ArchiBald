//! Export et contrôle d'un projet sans interface. La logique vit ici pour être testable ; le
//! binaire se contente d'appeler [`run`].

mod history;
mod source;
mod versions;

use archibald_core::{Project, Severity, SystemId, diagnose};
use archibald_export::{
    describe_diagnostic, display_name, one_line, ordered_children, path_label, system_label,
    to_json, to_markdown,
};
use archibald_i18n::Lang;
use archibald_store::{Location, PASSWORD_VARIABLE, ProjectAtRevision, Store, StoreError};
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::io::{Read, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Code de sortie de `check` quand il reste des problèmes bloquants pour le mode demandé, et des
/// commandes de fusion quand des conflits restent à résoudre.
pub const EXIT_ISSUES: i32 = 1;
/// Code de sortie d'une erreur d'usage ou d'accès (projet illisible, système inconnu…).
pub const EXIT_FAILURE: i32 = 2;

const AFTER_HELP: &str = "\
Examples:
  archibald-cli new shop.archibald --name \"Shop\"
  archibald-cli export shop.archibald -o specs.md
  archibald-cli export shop.archibald --system \"Orders/Pricing\" --format json
  archibald-cli check shop.archibald --strict
  archibald-cli pin shop.archibald 0.3
  archibald-cli upgrade shop.archibald --backup shop-before.archibald

Exit codes:
  0  success
  1  problems found (check) or conflicts left to resolve (transaction apply, revert)
  2  error: wrong usage, unreadable project, unknown system or id...";

#[derive(Parser)]
#[command(
    name = "archibald-cli",
    version,
    about = "Create, export and check ArchiBald projects",
    after_help = AFTER_HELP
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create an empty project; never overwrites an existing file
    New(NewArgs),
    /// Write the specs of a project (or of one system) for an AI
    Export(ExportArgs),
    /// List the diagnostics of a project; exit code 1 if there are errors
    Check(CheckArgs),
    /// Print the system hierarchy
    Tree(TreeArgs),
    /// Show the commits of the main version, newest first
    History(HistoryArgs),
    /// List, show, apply or discard transactions (isolated copies of the project)
    #[command(subcommand)]
    Transaction(history::TransactionCommand),
    /// Undo a commit of the history by merging its inverse (creates a new commit)
    Revert(history::RevertArgs),
    /// Show or set the version of ArchiBald the project is pinned to (for every member of a team)
    Pin(versions::PinArgs),
    /// Update a project from an older version to this data format; older versions can then no
    /// longer open it
    Upgrade(versions::UpgradeArgs),
    /// Print the PostgreSQL GRANT statements that make a role a team member: it reads and writes
    /// the project, but cannot update or pin it
    Grants(versions::GrantsArgs),
}

#[derive(Args)]
struct NewArgs {
    /// SQLite file to create, or postgres://user@host/database (password: ARCHIBALD_PGPASSWORD)
    project: String,
    /// Name of the project
    #[arg(long)]
    name: String,
    /// Language of the messages (fr or en); defaults to LC_ALL, LC_MESSAGES or LANG, then French
    #[arg(long, value_parser = parse_lang)]
    lang: Option<Lang>,
}

/// Ce que toute commande reçoit : le projet et la langue des messages.
#[derive(Args)]
pub(crate) struct ProjectArgs {
    /// SQLite file, or postgres://user@host/database (password: ARCHIBALD_PGPASSWORD)
    pub project: String,
    /// Language of the output (fr or en); defaults to LC_ALL, LC_MESSAGES or LANG, then French
    #[arg(long, value_parser = parse_lang)]
    pub lang: Option<Lang>,
}

/// Commandes de lecture : elles peuvent regarder une transaction plutôt que la version principale.
#[derive(Args)]
struct ViewArgs {
    #[command(flatten)]
    common: ProjectArgs,
    /// Read this transaction instead of the main version (full or abbreviated id)
    #[arg(long, value_name = "ID")]
    transaction: Option<String>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Md,
    Json,
}

#[derive(Args)]
struct ExportArgs {
    #[command(flatten)]
    view: ViewArgs,
    /// Markdown to be read by an AI, or JSON for tools [default: from the extension of --output,
    /// else md]
    #[arg(long, value_enum)]
    format: Option<Format>,
    /// Only this system and its content: a path like "Parent/Child", a name or an id
    #[arg(long, value_name = "PATH|ID")]
    system: Option<String>,
    /// Write to this file (UTF-8, replaced if it exists) instead of the standard output. Prefer it
    /// to `>` in Windows PowerShell, which changes the encoding
    #[arg(short, long, value_name = "FILE")]
    output: Option<PathBuf>,
}

#[derive(Args)]
struct CheckArgs {
    #[command(flatten)]
    view: ViewArgs,
    /// Warnings also make the exit code 1
    #[arg(long)]
    strict: bool,
}

#[derive(Args)]
struct TreeArgs {
    #[command(flatten)]
    view: ViewArgs,
}

#[derive(Args)]
struct HistoryArgs {
    #[command(flatten)]
    common: ProjectArgs,
    /// Number of commits to show
    #[arg(short = 'n', long, default_value = "20")]
    limit: NonZeroUsize,
}

fn parse_lang(code: &str) -> Result<Lang, String> {
    Lang::from_locale(code).ok_or_else(|| "expected fr or en".to_owned())
}

/// Ce que la CLI lit dans l'environnement du processus, passé explicitement pour les tests.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub pg_password: Option<String>,
    pub locale: Option<String>,
    /// Nom d'utilisateur du système, pour signer les commits.
    pub user: Option<String>,
    /// Fuseau où afficher les dates ; `None` : inconnu, elles restent en UTC et le disent.
    pub time_zone: Option<jiff::tz::TimeZone>,
}

impl Env {
    pub fn from_process() -> Self {
        let var = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
        Self {
            pg_password: var(PASSWORD_VARIABLE),
            locale: var("LC_ALL")
                .or_else(|| var("LC_MESSAGES"))
                .or_else(|| var("LANG")),
            user: var("USERNAME")
                .or_else(|| var("USER"))
                .or_else(|| var("LOGNAME")),
            time_zone: jiff::tz::TimeZone::try_system().ok(),
        }
    }

    pub(crate) fn lang(&self, requested: Option<Lang>) -> Lang {
        requested
            .or_else(|| self.locale.as_deref().and_then(Lang::from_locale))
            .unwrap_or_default()
    }

    pub(crate) fn author(&self) -> String {
        self.user.clone().unwrap_or_else(|| "user".to_owned())
    }
}

/// Exécute la commande et renvoie le code de sortie : 0, 1 (problèmes ou conflits) ou 2.
pub fn run<I, S>(args: I, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> i32
where
    I: IntoIterator<Item = S>,
    S: Into<std::ffi::OsString> + Clone,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            let text = e.render().to_string();
            // Écrire sur un tuyau fermé n'a pas de conséquence sur le code de sortie.
            let _ = if e.use_stderr() {
                err.write_all(text.as_bytes())
            } else {
                out.write_all(text.as_bytes())
            };
            return e.exit_code();
        }
    };
    let (requested, result) = match &cli.command {
        Command::New(a) => (a.lang, create_project(a, env, out)),
        Command::Export(a) => (a.view.common.lang, export_specs(a, env, out)),
        Command::Check(a) => (a.view.common.lang, check_diagnostics(a, env, out)),
        Command::Tree(a) => (a.view.common.lang, print_tree(a, env, out)),
        Command::History(a) => (
            a.common.lang,
            history::print_history(a.limit.get(), &a.common, env, out),
        ),
        Command::Transaction(c) => (c.lang(), history::run_transaction_command(c, env, out)),
        Command::Revert(a) => (a.common.lang, history::revert_commit(a, env, out)),
        Command::Pin(a) => (a.common.lang, versions::show_or_set_pin(a, env, out)),
        Command::Upgrade(a) => (a.common.lang, versions::upgrade_project(a, env, out)),
        Command::Grants(a) => (None, versions::print_grants(a, out)),
    };
    match result {
        Ok(code) => code,
        Err(message) => {
            let text = env
                .lang(requested)
                .tr_with("export.cli_error", &[("message", &message)]);
            // Le message peut citer un argument ou un nom du projet.
            let _ = writeln!(err, "{}", one_line(&text));
            EXIT_FAILURE
        }
    }
}

pub(crate) type Failure = String;

/// Projet ouvert : connexion, version principale du moment, langue des messages.
pub(crate) struct OpenProject {
    pub store: Store,
    pub location: Location,
    pub snapshot: ProjectAtRevision,
    pub lang: Lang,
}

impl OpenProject {
    /// Interroge ou modifie la base ; l'erreur est lisible et ne montre jamais le mot de passe.
    pub fn with_store<T>(
        &mut self,
        access: impl FnOnce(&mut Store) -> Result<T, StoreError>,
    ) -> Result<T, Failure> {
        access(&mut self.store).map_err(|e| self.describe_error(&e))
    }

    pub fn describe_error(&self, e: &StoreError) -> Failure {
        match e {
            StoreError::TransactionNotFound => self.lang.tr("export.cli_tx_not_found").to_owned(),
            StoreError::TransactionClosed => self.lang.tr("export.cli_tx_closed").to_owned(),
            other => describe_store_error(self.lang, other, &self.location),
        }
    }
}

/// Erreur de la base dans la langue de l'utilisateur quand elle a un remède, sinon telle quelle.
pub(crate) fn describe_store_error(lang: Lang, e: &StoreError, location: &Location) -> Failure {
    let path = location.display_name();
    match e {
        StoreError::NotAProject => lang.tr_with("export.cli_not_a_project", &[("path", &path)]),
        StoreError::AlreadyExists => lang.tr_with("export.cli_new_exists", &[("path", &path)]),
        StoreError::NewerSchema { .. } => lang.tr("export.cli_newer_schema").to_owned(),
        StoreError::OutdatedSchema { .. } => lang.tr("export.cli_outdated_schema").to_owned(),
        other => source::redact_password(&other.to_string(), location),
    }
}

/// Écrit le résultat d'une commande, et rend le code de sortie d'un succès. Un tuyau fermé
/// (`| head`) n'est pas une erreur ; un disque plein en est une, sinon un script croirait avoir un
/// export complet.
pub(crate) fn print_result(lang: Lang, out: &mut dyn Write, text: &str) -> Result<i32, Failure> {
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
            Err(lang.tr_with("export.cli_output_failed", &[("reason", &e.to_string())]))
        }
        _ => Ok(0),
    }
}

/// « 0 erreur », « 2 erreurs » : le singulier français couvre zéro, pas l'anglais.
pub(crate) fn describe_count(
    lang: Lang,
    n: usize,
    one: &'static str,
    many: &'static str,
) -> String {
    let singular = match lang {
        Lang::Fr => n < 2,
        Lang::En => n == 1,
    };
    lang.tr_with(
        if singular { one } else { many },
        &[("count", &n.to_string())],
    )
}

fn create_project(args: &NewArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let lang = env.lang(args.lang);
    let name = one_line(&args.name);
    if name.is_empty() {
        return Err(lang.tr("export.cli_new_empty_name").to_owned());
    }
    let location = parse_project_location(&args.project, env, lang)?;
    if let Location::Sqlite(path) = &location {
        // Même vide ou illisible : ce qui existe n'est pas à nous. Un lien cassé compte aussi.
        if path.symlink_metadata().is_ok() {
            return Err(describe_store_error(
                lang,
                &StoreError::AlreadyExists,
                &location,
            ));
        }
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
        if let Some(parent) = parent.filter(|p| !p.is_dir()) {
            let parent = parent.display().to_string();
            return Err(lang.tr_with("export.cli_new_no_directory", &[("path", &parent)]));
        }
    }
    Store::create(&location, &Project::new(name.as_str())).map_err(|e| match e {
        StoreError::AlreadyExists => describe_store_error(lang, &e, &location),
        e => lang.tr_with(
            "export.cli_new_failed",
            &[("reason", &describe_store_error(lang, &e, &location))],
        ),
    })?;
    // Le projet existe : un affichage impossible n'y change rien.
    let path = location.display_name();
    let text = lang.tr_with("export.cli_created", &[("name", &name), ("path", &path)]);
    let _ = writeln!(out, "{text}");
    Ok(0)
}

pub(crate) fn parse_project_location(
    project: &str,
    env: &Env,
    lang: Lang,
) -> Result<Location, Failure> {
    source::parse_location(project, env.pg_password.as_deref())
        .map_err(|reason| lang.tr_with("export.cli_bad_url", &[("reason", &reason)]))
}

/// Ce que la commande fera du projet. En lecture, le fichier n'est ni migré ni modifié : on peut
/// contrôler un projet archivé, protégé, ou ouvert ailleurs.
#[derive(Clone, Copy)]
pub(crate) enum Access {
    Read,
    Write,
}

/// Un fichier de projet absent ou qui est un dossier : un message qui dit quoi faire.
pub(crate) fn ensure_file_exists(location: &Location, lang: Lang) -> Result<(), Failure> {
    if let Location::Sqlite(path) = location
        && !path.is_file()
    {
        let key = if path.is_dir() {
            "export.cli_is_directory"
        } else {
            "export.cli_file_not_found"
        };
        return Err(lang.tr_with(key, &[("path", &path.display().to_string())]));
    }
    Ok(())
}

/// Ouvre le projet. Les messages d'erreur ne contiennent jamais le mot de passe.
pub(crate) fn open_project(
    common: &ProjectArgs,
    env: &Env,
    access: Access,
) -> Result<OpenProject, Failure> {
    let lang = env.lang(common.lang);
    let location = parse_project_location(&common.project, env, lang)?;
    ensure_file_exists(&location, lang)?;
    let opened = match access {
        Access::Read => Store::open_read_only(&location),
        Access::Write => Store::open(&location),
    };
    match opened {
        Ok((store, snapshot)) => Ok(OpenProject {
            store,
            location,
            snapshot,
            lang,
        }),
        Err(
            e @ (StoreError::NotAProject
            | StoreError::NewerSchema { .. }
            | StoreError::OutdatedSchema { .. }),
        ) => Err(describe_store_error(lang, &e, &location)),
        Err(e) => Err(lang.tr_with(
            "export.cli_open_failed",
            &[("reason", &describe_store_error(lang, &e, &location))],
        )),
    }
}

/// Le projet à lire : la version principale, ou la vue d'une transaction.
fn read_viewed_project(view: &ViewArgs, env: &Env) -> Result<(Project, Lang), Failure> {
    let mut opened = open_project(&view.common, env, Access::Read)?;
    let lang = opened.lang;
    let project = match &view.transaction {
        None => opened.snapshot.project.clone(),
        Some(query) => {
            let id = history::find_transaction(&mut opened, query)?;
            opened.with_store(|s| s.read_transaction(id))?.project
        }
    };
    Ok((project, lang))
}

/// Une base SQLite : écrire des specs par-dessus détruirait sans doute un projet.
fn is_database(path: &Path) -> bool {
    let mut header = [0; 16];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut header))
        .is_ok_and(|()| &header == b"SQLite format 3\0")
}

fn export_specs(args: &ExportArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let (project, lang) = read_viewed_project(&args.view, env)?;
    let scope = match &args.system {
        Some(query) => resolve_system(&project, query, lang)?,
        None => project.root(),
    };
    let json = |p: &PathBuf| {
        p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    };
    let format = args.format.unwrap_or(match &args.output {
        Some(path) if json(path) => Format::Json,
        _ => Format::Md,
    });
    let text = match format {
        Format::Md => to_markdown(&project, scope, lang),
        Format::Json => to_json(&project, scope),
    };
    match &args.output {
        Some(path) if is_database(path) => {
            let path = path.display().to_string();
            Err(lang.tr_with("export.cli_output_is_project", &[("path", &path)]))
        }
        Some(path) => match std::fs::write(path, text) {
            Ok(()) => Ok(0),
            Err(e) => {
                let (path, reason) = (path.display().to_string(), e.to_string());
                let args = [("path", path.as_str()), ("reason", &reason)];
                Err(lang.tr_with("export.cli_write_failed", &args))
            }
        },
        None => print_result(lang, out, &text),
    }
}

fn check_diagnostics(args: &CheckArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let (project, lang) = read_viewed_project(&args.view, env)?;
    let diagnostics = diagnose(&project);
    let total = |severity| {
        diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    };
    let mut text = String::new();
    for d in &diagnostics {
        text.push_str(&one_line(&describe_diagnostic(&project, d, lang)));
        text.push('\n');
    }
    text.push_str(&if diagnostics.is_empty() {
        lang.tr("export.cli_no_issues").to_owned()
    } else {
        let count = |severity, one, many| describe_count(lang, total(severity), one, many);
        let errors = count(
            Severity::Error,
            "export.count_error_one",
            "export.count_error_many",
        );
        let warnings = count(
            Severity::Warning,
            "export.count_warning_one",
            "export.count_warning_many",
        );
        let infos = count(
            Severity::Info,
            "export.count_info_one",
            "export.count_info_many",
        );
        lang.tr_with(
            "export.cli_summary",
            &[
                ("errors", &errors),
                ("warnings", &warnings),
                ("infos", &infos),
            ],
        )
    });
    text.push('\n');
    print_result(lang, out, &text)?;
    let failing = total(Severity::Error) > 0 || (args.strict && total(Severity::Warning) > 0);
    Ok(if failing { EXIT_ISSUES } else { 0 })
}

fn print_tree(args: &TreeArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let (project, lang) = read_viewed_project(&args.view, env)?;
    let mut text = one_line(&display_name(lang, project.name()));
    text.push('\n');
    write_tree_level(&project, project.root(), "", lang, &mut text);
    print_result(lang, out, &text)
}

fn write_tree_level(
    project: &Project,
    parent: SystemId,
    prefix: &str,
    lang: Lang,
    out: &mut String,
) {
    let children = ordered_children(project, parent);
    let last = children.len().saturating_sub(1);
    for (i, child) in children.into_iter().enumerate() {
        let (branch, next) = if i == last {
            ("└── ", "    ")
        } else {
            ("├── ", "│   ")
        };
        // Le genre et la cible d'une référence : sans eux, un renvoi passerait pour un système vide.
        out.push_str(&format!(
            "{prefix}{branch}{}\n",
            one_line(&system_label(project, child.id, lang))
        ));
        write_tree_level(project, child.id, &format!("{prefix}{next}"), lang, out);
    }
}

/// Systèmes que désigne un chemin `Parent/Enfant` sous `from`. Un nom peut contenir « / » : on
/// compare des noms entiers au lieu de découper le chemin.
fn find_by_path(project: &Project, from: SystemId, path: &str, found: &mut Vec<SystemId>) {
    for child in project.child_systems(from) {
        let name = child.name.trim();
        let Some(rest) = path.strip_prefix(name).filter(|_| !name.is_empty()) else {
            continue;
        };
        let rest = rest.trim_start();
        if rest.is_empty() {
            found.push(child.id);
        } else if let Some(rest) = rest.strip_prefix('/') {
            find_by_path(project, child.id, rest.trim_start(), found);
        }
    }
}

/// Un identifiant, un chemin `Parent/Enfant` depuis la racine (le nom du projet en tête est
/// accepté mais facultatif), ou à défaut un nom seul, où qu'il soit.
fn resolve_system(project: &Project, query: &str, lang: Lang) -> Result<SystemId, Failure> {
    let query = query.trim();
    if let Ok(uuid) = Uuid::parse_str(query)
        && let Some(s) = project.systems().find(|s| s.id.0 == uuid)
    {
        return Ok(s.id);
    }
    let path = query.trim_matches('/').trim();
    let mut found = Vec::new();
    find_by_path(project, project.root(), path, &mut found);
    let root = project.name().trim();
    if found.is_empty()
        && !root.is_empty()
        && let Some(rest) = path.strip_prefix(root)
    {
        let rest = rest.trim_start();
        if rest.is_empty() {
            return Ok(project.root());
        }
        if let Some(rest) = rest.strip_prefix('/') {
            find_by_path(project, project.root(), rest.trim_start(), &mut found);
        }
    }
    if found.is_empty() && !path.is_empty() {
        let named = project.systems().filter(|s| s.name.trim() == path);
        found.extend(named.map(|s| s.id));
    }
    match found.as_slice() {
        [one] => Ok(*one),
        [] => Err(lang.tr_with("export.cli_unknown_system", &[("query", query)])),
        many => {
            let ids: Vec<_> = many
                .iter()
                .map(|id| format!("{id} ({})", one_line(&path_label(project, *id, lang))))
                .collect();
            Err(lang.tr_with(
                "export.cli_ambiguous_system",
                &[("query", query), ("ids", &ids.join(", "))],
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Position, System, SystemKind};

    #[test]
    fn the_tree_names_kinds_and_reference_targets() {
        let mut project = Project::new("P");
        let root = project.root();
        let mut app = System::new(Some(root), "Serveur", Position::new(0.0, 0.0));
        app.kind = SystemKind::Application;
        let plain = System::new(Some(root), "Compta", Position::new(10.0, 0.0));
        let mut reference = System::new(Some(app.id), "", Position::default());
        reference.kind = SystemKind::Reference;
        reference.target = Some(plain.id);
        let all =
            project
                .entities()
                .into_iter()
                .chain([app.into(), plain.into(), reference.into()]);
        project = Project::from_entities(all).expect("one root");
        let mut text = String::new();
        write_tree_level(&project, root, "", Lang::Fr, &mut text);
        assert_eq!(
            text,
            "├── Serveur (application)\n│   └── → P / Compta\n└── Compta\n"
        );
    }

    #[test]
    fn the_tree_names_exit_points() {
        let mut project = Project::new("P");
        let root = project.root();
        let kinds = [
            SystemKind::HttpCall,
            SystemKind::File,
            SystemKind::Message,
            SystemKind::Notification,
        ];
        let nodes = kinds.iter().zip(["A", "B", "C", "D"]).map(|(kind, name)| {
            let mut node = System::new(Some(root), name, Position::default());
            node.kind = *kind;
            node.into()
        });
        project =
            Project::from_entities(project.entities().into_iter().chain(nodes)).expect("one root");
        for (lang, expected) in [
            (
                Lang::Fr,
                "├── A (appel HTTP)\n├── B (fichier)\n├── C (message)\n└── D (notification)\n",
            ),
            (
                Lang::En,
                "├── A (HTTP call)\n├── B (file)\n├── C (message)\n└── D (notification)\n",
            ),
        ] {
            let mut text = String::new();
            write_tree_level(&project, root, "", lang, &mut text);
            assert_eq!(text, expected);
        }
    }
}
