//! Ce qui touche aux versions d'un projet : droits d'un membre de l'équipe, version figée, mise à
//! jour du format des données. Voir `docs/lanceur-et-versions.md`.

use crate::{
    Access, Env, Failure, ProjectArgs, describe_store_error, ensure_file_exists, open_project,
    parse_project_location, print_result,
};
use archibald_i18n::Lang;
use archibald_store::{FORMAT, PinnedVersion, Store, StoreError, member_grants};
use clap::Args;
use std::io::Write;
use std::path::PathBuf;

#[derive(Args)]
pub(crate) struct GrantsArgs {
    /// PostgreSQL role of the team member
    role: String,
}

#[derive(Args)]
pub(crate) struct PinArgs {
    #[command(flatten)]
    pub common: ProjectArgs,
    /// MAJOR.MINOR to pin the project to (patches stay free), or "none" to unpin. Without it,
    /// show the current pin
    version: Option<String>,
}

#[derive(Args)]
pub(crate) struct UpgradeArgs {
    #[command(flatten)]
    pub common: ProjectArgs,
    /// Keep a copy of the project, at its current format, in this new SQLite file
    #[arg(long, value_name = "FILE", required_unless_present = "no_backup")]
    backup: Option<PathBuf>,
    /// Update without keeping a copy
    #[arg(long, conflicts_with = "backup")]
    no_backup: bool,
}

/// Les `GRANT` à exécuter, en tant que responsable du projet, pour un membre de l'équipe.
pub(crate) fn print_grants(args: &GrantsArgs, out: &mut dyn Write) -> Result<i32, Failure> {
    print_result(Lang::default(), out, &member_grants(&args.role))
}

pub(crate) fn show_or_set_pin(
    args: &PinArgs,
    env: &Env,
    out: &mut dyn Write,
) -> Result<i32, Failure> {
    let lang = env.lang(args.common.lang);
    let Some(text) = &args.version else {
        let mut opened = open_project(&args.common, env, Access::Read)?;
        let info = opened.with_store(|s| s.read_info())?;
        let line = match info.pin {
            Some(pin) => lang.tr_with("export.cli_pin_show", &[("version", &pin.to_string())]),
            None => lang.tr("export.cli_pin_none").to_owned(),
        };
        return print_result(lang, out, &format!("{line}\n"));
    };
    // Avant d'ouvrir : une faute de frappe ne doit rien toucher.
    let pin = match text.as_str() {
        "none" => None,
        _ => Some(
            text.parse::<PinnedVersion>()
                .map_err(|_| lang.tr_with("export.cli_bad_pin", &[("version", text)]))?,
        ),
    };
    let mut opened = open_project(&args.common, env, Access::Write)?;
    if !opened.with_store(|s| s.is_maintainer())? {
        return Err(lang.tr("export.cli_not_maintainer").to_owned());
    }
    opened.with_store(|s| s.set_pinned_version(pin))?;
    let line = match pin {
        Some(pin) => lang.tr_with("export.cli_pin_set", &[("version", &pin.to_string())]),
        None => lang.tr("export.cli_pin_cleared").to_owned(),
    };
    print_result(lang, out, &format!("{line}\n"))
}

pub(crate) fn upgrade_project(
    args: &UpgradeArgs,
    env: &Env,
    out: &mut dyn Write,
) -> Result<i32, Failure> {
    let lang = env.lang(args.common.lang);
    let location = parse_project_location(&args.common.project, env, lang)?;
    ensure_file_exists(&location, lang)?;
    let from = Store::read_info_without_opening(&location)
        .map_err(|e| describe_store_error(lang, &e, &location))?
        .format;
    if from > FORMAT {
        return Err(describe_store_error(
            lang,
            &StoreError::NewerSchema { found: from },
            &location,
        ));
    }
    if from == FORMAT {
        let line = lang.tr_with(
            "export.cli_upgrade_current",
            &[("format", &from.to_string())],
        );
        return print_result(lang, out, &format!("{line}\n"));
    }
    let mut text = String::new();
    if let Some(path) = &args.backup {
        let shown = path.display().to_string();
        Store::backup(&location, path).map_err(|e| match e {
            StoreError::AlreadyExists => {
                lang.tr_with("export.cli_backup_exists", &[("path", &shown)])
            }
            e => lang.tr_with(
                "export.cli_backup_failed",
                &[("reason", &describe_store_error(lang, &e, &location))],
            ),
        })?;
        text.push_str(&lang.tr_with("export.cli_backup_done", &[("path", &shown)]));
        text.push('\n');
    }
    Store::upgrade_format(&location).map_err(|e| describe_store_error(lang, &e, &location))?;
    let done = lang.tr_with(
        "export.cli_upgraded",
        &[("from", &from.to_string()), ("to", &FORMAT.to_string())],
    );
    text.push_str(&done);
    text.push('\n');
    print_result(lang, out, &text)
}
