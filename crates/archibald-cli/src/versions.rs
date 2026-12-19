//! Ce qui touche aux versions d'un projet : droits d'un membre de l'équipe, version figée, mise à
//! jour du format des données. Voir `docs/lanceur-et-versions.md`.

use crate::{Access, Common, Env, Failure, check_file, emit, locate, open, store_message};
use archibald_store::{FORMAT, Pin, Store, StoreError, member_grants};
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
    pub common: Common,
    /// MAJOR.MINOR to pin the project to (patches stay free), or "none" to unpin. Without it,
    /// show the current pin
    version: Option<String>,
}

#[derive(Args)]
pub(crate) struct UpgradeArgs {
    #[command(flatten)]
    pub common: Common,
    /// Keep a copy of the project, at its current format, in this new SQLite file
    #[arg(long, value_name = "FILE", required_unless_present = "no_backup")]
    backup: Option<PathBuf>,
    /// Update without keeping a copy
    #[arg(long, conflicts_with = "backup")]
    no_backup: bool,
}

/// Les `GRANT` à exécuter, en tant que responsable du projet, pour un membre de l'équipe.
pub(crate) fn grants(args: &GrantsArgs, out: &mut dyn Write) -> Result<i32, Failure> {
    emit(
        archibald_i18n::Lang::default(),
        out,
        &member_grants(&args.role),
    )?;
    Ok(0)
}

pub(crate) fn pin(args: &PinArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let lang = env.lang(args.common.lang);
    let Some(text) = &args.version else {
        let mut opened = open(&args.common, env, Access::Read)?;
        let info = opened.store.info().map_err(|e| opened.fail(e))?;
        let line = match info.pin {
            Some(pin) => lang.tr_with("export.cli_pin_show", &[("version", &pin.to_string())]),
            None => lang.tr("export.cli_pin_none").to_owned(),
        };
        emit(lang, out, &format!("{line}\n"))?;
        return Ok(0);
    };
    // Avant d'ouvrir : une faute de frappe ne doit rien toucher.
    let pin = match text.as_str() {
        "none" => None,
        _ => Some(
            text.parse::<Pin>()
                .map_err(|_| lang.tr_with("export.cli_bad_pin", &[("version", text)]))?,
        ),
    };
    let mut opened = open(&args.common, env, Access::Write)?;
    if !opened.store.is_maintainer().map_err(|e| opened.fail(e))? {
        return Err(lang.tr("export.cli_not_maintainer").to_owned());
    }
    opened.store.set_pin(pin).map_err(|e| opened.fail(e))?;
    let line = match pin {
        Some(pin) => lang.tr_with("export.cli_pin_set", &[("version", &pin.to_string())]),
        None => lang.tr("export.cli_pin_cleared").to_owned(),
    };
    emit(lang, out, &format!("{line}\n"))?;
    Ok(0)
}

pub(crate) fn upgrade(args: &UpgradeArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let lang = env.lang(args.common.lang);
    let location = locate(&args.common.project, env, lang)?;
    check_file(&location, lang)?;
    let from = Store::inspect(&location)
        .map_err(|e| store_message(lang, &e, &location))?
        .format;
    if from > FORMAT {
        return Err(store_message(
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
        emit(lang, out, &format!("{line}\n"))?;
        return Ok(0);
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
                &[("reason", &store_message(lang, &e, &location))],
            ),
        })?;
        text.push_str(&lang.tr_with("export.cli_backup_done", &[("path", &shown)]));
        text.push('\n');
    }
    Store::upgrade(&location).map_err(|e| store_message(lang, &e, &location))?;
    let done = lang.tr_with(
        "export.cli_upgraded",
        &[("from", &from.to_string()), ("to", &FORMAT.to_string())],
    );
    text.push_str(&done);
    text.push('\n');
    emit(lang, out, &text)?;
    Ok(0)
}
