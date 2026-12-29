//! Historique, transactions et annulation d'un commit, à la manière de Git.

use crate::{
    Access, EXIT_ISSUES, Env, Failure, OpenProject, ProjectArgs, describe_count, open_project,
    print_result,
};
use archibald_core::{ChangeSet, Conflict, Project, Resolution, Resolutions, merge};
use archibald_export::{
    ChangeAction, ChangeLine, describe_changes, describe_conflict, one_line, summarize_changes,
};
use archibald_i18n::Lang;
use archibald_store::{
    LoggedCommit, Revision, RevisionChange, Signature, Store, StoreError, Transaction,
    TransactionId, TransactionStatus,
};
use clap::{Args, Subcommand};
use jiff::{Timestamp, tz::TimeZone};
use std::io::Write;
use uuid::Uuid;

/// Nombre d'essais quand un autre poste écrit pendant qu'on fusionne.
const ATTEMPTS: usize = 5;

#[derive(Args)]
pub(crate) struct ConflictArgs {
    /// On conflict, keep the MAIN version (the project as it is now)
    #[arg(long, conflicts_with = "theirs")]
    ours: bool,
    /// On conflict, take the INCOMING side (the transaction, or the undo of the commit)
    #[arg(long)]
    theirs: bool,
}

impl ConflictArgs {
    fn preferred_side(&self) -> Option<Resolution> {
        match (self.ours, self.theirs) {
            (true, _) => Some(Resolution::KeepTarget),
            (_, true) => Some(Resolution::TakeIncoming),
            _ => None,
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum TransactionCommand {
    /// List the transactions (open and submitted ones; --all adds closed ones)
    List(ListArgs),
    /// Show a transaction: its commits and its net changes
    Show(TransactionArgs),
    /// Merge a transaction into the main version
    Apply(ApplyArgs),
    /// Abandon a transaction
    Discard(TransactionArgs),
}

impl TransactionCommand {
    pub fn lang(&self) -> Option<Lang> {
        match self {
            Self::List(a) => a.common.lang,
            Self::Show(a) | Self::Discard(a) => a.common.lang,
            Self::Apply(a) => a.id.common.lang,
        }
    }
}

#[derive(Args)]
pub(crate) struct ListArgs {
    #[command(flatten)]
    common: ProjectArgs,
    /// Also list applied and discarded transactions
    #[arg(long)]
    all: bool,
}

#[derive(Args)]
pub(crate) struct TransactionArgs {
    #[command(flatten)]
    common: ProjectArgs,
    /// Full or abbreviated id, as printed by `transaction list`
    id: String,
}

#[derive(Args)]
pub(crate) struct ApplyArgs {
    #[command(flatten)]
    id: TransactionArgs,
    #[command(flatten)]
    conflicts: ConflictArgs,
    /// Message of the resulting commit (default: the transaction title)
    #[arg(short, long)]
    message: Option<String>,
}

#[derive(Args)]
pub(crate) struct RevertArgs {
    #[command(flatten)]
    pub common: ProjectArgs,
    /// Full or abbreviated id, as printed by `history`
    commit: String,
    #[command(flatten)]
    conflicts: ConflictArgs,
    /// Message of the new commit (default: says which commit is undone)
    #[arg(short, long)]
    message: Option<String>,
}

// --- Identifiants abrégés ---

/// Forme courte affichée : les 8 derniers chiffres, la partie aléatoire d'un UUID v7 (le début
/// ne change que toutes les minutes et ne distinguerait rien).
fn short_id(id: Uuid) -> String {
    let simple = id.simple().to_string();
    simple[simple.len() - 8..].to_owned()
}

/// Accepte l'identifiant complet, ou un début ou une fin (au moins 4 caractères) non ambigus ; le
/// début de sa forme courte aussi, la seule que l'on voie.
fn find_by_id<T: Copy>(
    lang: Lang,
    query: &str,
    candidates: impl IntoIterator<Item = (Uuid, T)>,
) -> Result<T, Failure> {
    let wanted: String = query
        .trim()
        .chars()
        .filter(|c| *c != '-')
        .collect::<String>()
        .to_lowercase();
    let matches: Vec<_> = candidates
        .into_iter()
        .filter(|(id, _)| {
            let simple = id.simple().to_string();
            let ends = simple.starts_with(&wanted) || simple.ends_with(&wanted);
            wanted.len() >= 4 && (ends || short_id(*id).starts_with(&wanted))
        })
        .collect();
    match matches.as_slice() {
        [(_, one)] => Ok(*one),
        [] => Err(lang.tr_with("export.cli_unknown_id", &[("query", query)])),
        many => {
            let ids: Vec<_> = many.iter().map(|(id, _)| short_id(*id)).collect();
            Err(lang.tr_with(
                "export.cli_ambiguous_id",
                &[("query", query), ("ids", &ids.join(", "))],
            ))
        }
    }
}

pub(crate) fn find_transaction(
    opened: &mut OpenProject,
    query: &str,
) -> Result<TransactionId, Failure> {
    let all = opened.with_store(|s| s.list_transactions(true))?;
    find_by_id(opened.lang, query, all.iter().map(|t| (t.id.0, t.id)))
}

// --- Affichage ---

/// `AAAA-MM-JJ HH:MM` à l'heure de l'utilisateur. Sans fuseau connu, l'heure est en UTC et le dit :
/// elle passerait sinon pour l'heure locale.
fn format_time(ms: i64, time_zone: Option<&TimeZone>) -> String {
    // Une date hors du calendrier ne peut venir que d'une base abîmée : elle reste lisible telle
    // quelle et n'empêche pas de lire le reste de l'historique.
    let Ok(time) = Timestamp::from_millisecond(ms) else {
        return format!("{ms} ms");
    };
    let format = match time_zone {
        Some(_) => "%Y-%m-%d %H:%M",
        None => "%Y-%m-%d %H:%M UTC",
    };
    let zone = time_zone.cloned().unwrap_or(TimeZone::UTC);
    time.to_zoned_datetime(zone).strftime(format).to_string()
}

/// Le signataire. `includes_ai` : une IA a participé, même si c'est un humain qui signe.
fn describe_author(lang: Lang, s: &Signature, includes_ai: bool) -> String {
    let name = one_line(&s.author);
    if s.by_ai {
        format!("{name} {}", lang.tr("export.cli_by_ai"))
    } else if includes_ai {
        format!("{name} {}", lang.tr("export.cli_with_ai"))
    } else {
        name
    }
}

fn describe_status(lang: Lang, s: TransactionStatus) -> &'static str {
    lang.tr(match s {
        TransactionStatus::Open => "export.cli_status_open",
        TransactionStatus::Submitted => "export.cli_status_submitted",
        TransactionStatus::Applied => "export.cli_status_applied",
        TransactionStatus::Discarded => "export.cli_status_discarded",
    })
}

/// Rend compte d'une écriture déjà faite, ou refusée : le code de sortie la décrit déjà, un
/// affichage impossible n'y change rien.
fn report(out: &mut dyn Write, text: &str) {
    let _ = writeln!(out, "{text}");
}

fn write_change_lines(lang: Lang, lines: &[ChangeLine], indent: &str, out: &mut String) {
    for line in lines {
        let mark = match line.action {
            ChangeAction::Added => '+',
            ChangeAction::Modified => '~',
            ChangeAction::Removed => '-',
        };
        out.push_str(&format!("{indent}{mark} {}\n", one_line(&line.title)));
        for d in &line.details {
            let empty = lang.tr("export.empty_value");
            let value = match (&d.before, &d.after, line.action) {
                (None, Some(a), ChangeAction::Added) => a.clone(),
                (Some(b), None, ChangeAction::Removed) => b.clone(),
                (b, a, _) => format!(
                    "{} → {}",
                    b.as_deref().unwrap_or(empty),
                    a.as_deref().unwrap_or(empty)
                ),
            };
            out.push_str(&format!(
                "{indent}    {}\n",
                one_line(
                    &lang.tr_with("export.labeled", &[("label", &d.label), ("value", &value)])
                )
            ));
        }
    }
}

// --- history ---

/// Texte d'un commit : son message, ou une description de son contenu.
fn describe_commit(lang: Lang, commit: &LoggedCommit, before: &Project, after: &Project) -> String {
    if commit.signature.message.trim().is_empty() {
        one_line(&summarize_changes(before, after, &commit.changes, lang))
    } else {
        one_line(&commit.signature.message)
    }
}

pub(crate) fn print_history(
    limit: usize,
    common: &ProjectArgs,
    env: &Env,
    out: &mut dyn Write,
) -> Result<i32, Failure> {
    let mut opened = open_project(common, env, Access::Read)?;
    let lang = opened.lang;
    let commits = opened.with_store(|s| s.history(None, limit))?;
    if commits.is_empty() {
        return print_result(
            lang,
            out,
            &format!("{}\n", lang.tr("export.cli_history_empty")),
        );
    }
    // On remonte le temps : l'état avant un commit est l'état après lui, moins ses changements.
    let mut after = opened.snapshot.project.clone();
    let mut text = String::new();
    for commit in &commits {
        let mut before = after.clone();
        before.apply(&commit.changes.inverse());
        let rev = commit.revision.map_or(String::new(), |r| format!("r{r}"));
        text.push_str(&format!(
            "{}  {rev:<5} {}  {}  {}\n",
            short_id(commit.id.0),
            format_time(commit.created_at_ms, env.time_zone.as_ref()),
            describe_author(lang, &commit.signature, commit.includes_ai),
            describe_commit(lang, commit, &before, &after),
        ));
        after = before;
    }
    print_result(lang, out, &text)
}

// --- transaction ---

pub(crate) fn run_transaction_command(
    command: &TransactionCommand,
    env: &Env,
    out: &mut dyn Write,
) -> Result<i32, Failure> {
    match command {
        TransactionCommand::List(a) => list_transactions(a, env, out),
        TransactionCommand::Show(a) => show_transaction(a, env, out),
        TransactionCommand::Apply(a) => apply_transaction(a, env, out),
        TransactionCommand::Discard(a) => discard_transaction(a, env, out),
    }
}

fn describe_title(lang: Lang, t: &Transaction) -> String {
    if t.signature.message.trim().is_empty() {
        lang.tr("export.cli_untitled").to_owned()
    } else {
        one_line(&t.signature.message)
    }
}

fn list_transactions(a: &ListArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let mut opened = open_project(&a.common, env, Access::Read)?;
    let lang = opened.lang;
    let all = opened.with_store(|s| s.list_transactions(a.all))?;
    if all.is_empty() {
        return print_result(lang, out, &format!("{}\n", lang.tr("export.cli_tx_empty")));
    }
    let mut text = String::new();
    for t in &all {
        text.push_str(&format!(
            "{}  {:<10} {:>3}  {}  {}  {}\n",
            short_id(t.id.0),
            describe_status(lang, t.status),
            t.commits,
            format_time(t.updated_at_ms, env.time_zone.as_ref()),
            describe_author(lang, &t.signature, t.has_ai_commits),
            describe_title(lang, t)
        ));
    }
    print_result(lang, out, &text)
}

fn show_transaction(a: &TransactionArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let mut opened = open_project(&a.common, env, Access::Read)?;
    let lang = opened.lang;
    let id = find_transaction(&mut opened, &a.id)?;
    let snap = opened.with_store(|s| s.read_transaction(id))?;
    let log = opened.with_store(|s| s.read_transaction_commits(id))?;
    let t = &snap.transaction;
    let labeled = |key: &'static str, value: &str| {
        let args = [("label", lang.tr(key)), ("value", value)];
        lang.tr_with("export.labeled", &args).trim_end().to_owned()
    };
    let mut text = format!(
        "{}\n{}\n{}\n{}\n{}\n\n",
        lang.tr_with(
            "export.cli_tx_title",
            &[
                ("id", &short_id(t.id.0)),
                ("status", describe_status(lang, t.status))
            ]
        ),
        labeled("export.cli_label_title", &describe_title(lang, t)),
        labeled(
            "export.cli_label_author",
            &describe_author(lang, &t.signature, t.has_ai_commits)
        ),
        labeled("export.cli_label_base", &format!("r{}", t.base.number)),
        labeled("export.cli_label_commits", &t.commits.to_string()),
    );
    // Chaque commit est décrit par rapport à l'état où il a été écrit.
    let mut state = snap.base.clone();
    if !log.is_empty() {
        text.push_str(&format!(
            "{}\n",
            labeled("export.cli_label_commit_list", "")
        ));
    }
    for commit in &log {
        let mut next = state.clone();
        next.apply(&commit.changes);
        text.push_str(&format!(
            "  {}  {}  {}\n",
            short_id(commit.id.0),
            describe_author(lang, &commit.signature, commit.includes_ai),
            describe_commit(lang, commit, &state, &next)
        ));
        state = next;
    }
    let lines = describe_changes(&snap.base, &snap.project, &snap.changes, lang);
    if !lines.is_empty() {
        text.push_str(&format!("\n{}\n", labeled("export.cli_label_changes", "")));
        write_change_lines(lang, &lines, "  ", &mut text);
    }
    print_result(lang, out, &text)
}

fn discard_transaction(
    a: &TransactionArgs,
    env: &Env,
    out: &mut dyn Write,
) -> Result<i32, Failure> {
    let mut opened = open_project(&a.common, env, Access::Write)?;
    let lang = opened.lang;
    let id = find_transaction(&mut opened, &a.id)?;
    opened.with_store(|s| s.discard_transaction(id))?;
    report(
        out,
        &lang.tr_with("export.cli_discarded", &[("id", &short_id(id.0))]),
    );
    Ok(0)
}

// --- fusion ---

/// Fusionne ; si des conflits subsistent et qu'un côté est choisi, tente de les trancher.
fn merge_resolving(
    main: &Project,
    changes: &ChangeSet,
    side: Option<Resolution>,
) -> Result<ChangeSet, Vec<Conflict>> {
    match merge(main, changes, &Resolutions::new()) {
        Ok(merged) => Ok(merged),
        Err(conflicts) => match side {
            None => Err(conflicts),
            Some(side) => {
                let resolutions = conflicts.iter().map(|c| (c.entity, side)).collect();
                merge(main, changes, &resolutions)
            }
        },
    }
}

fn describe_conflicts(
    lang: Lang,
    main: &Project,
    conflicts: &[Conflict],
    hint: &'static str,
) -> String {
    let mut text = format!(
        "{}\n",
        lang.tr_with(
            "export.cli_conflicts",
            &[(
                "conflicts",
                &describe_count(
                    lang,
                    conflicts.len(),
                    "export.count_conflict_one",
                    "export.count_conflict_many"
                ),
            )]
        )
    );
    for conflict in conflicts {
        let c = describe_conflict(main, conflict, lang);
        text.push_str(&format!(
            "\n  ✗ {}\n    {}\n",
            one_line(&c.title),
            one_line(&c.reason)
        ));
        text.push_str(&format!(
            "    {}\n    {}\n",
            lang.tr_with("export.cli_conflict_main", &[("text", &one_line(&c.main))]),
            lang.tr_with(
                "export.cli_conflict_incoming",
                &[("text", &one_line(&c.incoming))]
            ),
        ));
    }
    text.push_str(&format!("\n{}", lang.tr(hint)));
    text
}

/// Fusionne des changements dans la version principale, et rend la révision obtenue. Si des
/// conflits restent, les explique et rend `None` : rien n'est écrit.
///
/// Un autre poste peut écrire entre la lecture et l'écriture : tout est alors relu et refusionné,
/// quelques fois. `read_incoming` rend les changements et de quoi reconnaître leur version, que
/// reçoit `write`.
fn merge_into_main_version<V>(
    opened: &mut OpenProject,
    out: &mut dyn Write,
    preferred_side: Option<Resolution>,
    conflict_hint: &'static str,
    read_incoming: impl Fn(&mut OpenProject) -> Result<(ChangeSet, V), Failure>,
    write: impl Fn(&mut Store, Revision, &ChangeSet, V) -> Result<RevisionChange, StoreError>,
) -> Result<Option<i64>, Failure> {
    for _ in 0..ATTEMPTS {
        let (changes, version) = read_incoming(opened)?;
        let main = opened.with_store(|s| s.read_project())?;
        let merged = match merge_resolving(&main.project, &changes, preferred_side) {
            Ok(merged) => merged,
            Err(conflicts) => {
                let hint = match preferred_side {
                    Some(_) => "export.cli_unresolved",
                    None => conflict_hint,
                };
                let text = describe_conflicts(opened.lang, &main.project, &conflicts, hint);
                report(out, &text);
                return Ok(None);
            }
        };
        match write(&mut opened.store, main.revision, &merged, version) {
            Ok(commit) => return Ok(Some(commit.after.number)),
            Err(
                StoreError::Stale { .. }
                | StoreError::TransactionStale { .. }
                | StoreError::Conflict(_),
            ) => {}
            Err(e) => return Err(opened.describe_error(&e)),
        }
    }
    Err(opened.lang.tr("export.cli_busy").to_owned())
}

/// Le code de sortie d'une fusion. `done_key` : la phrase qui annonce la révision obtenue.
fn report_merge(
    lang: Lang,
    out: &mut dyn Write,
    revision: Option<i64>,
    done_key: &'static str,
    id: Uuid,
) -> i32 {
    let Some(revision) = revision else {
        return EXIT_ISSUES;
    };
    let args = [("id", &*short_id(id)), ("revision", &revision.to_string())];
    report(out, &lang.tr_with(done_key, &args));
    0
}

fn apply_transaction(a: &ApplyArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let mut opened = open_project(&a.id.common, env, Access::Write)?;
    let lang = opened.lang;
    let id = find_transaction(&mut opened, &a.id.id)?;
    let signature = Signature {
        author: env.author(),
        by_ai: false,
        message: a.message.clone().unwrap_or_default(),
    };
    let revision = merge_into_main_version(
        &mut opened,
        out,
        a.conflicts.preferred_side(),
        "export.cli_conflict_hint_apply",
        |opened| {
            let snapshot = opened.with_store(|s| s.read_transaction(id))?;
            match snapshot.transaction.status {
                TransactionStatus::Applied | TransactionStatus::Discarded => {
                    Err(lang.tr("export.cli_tx_closed").to_owned())
                }
                TransactionStatus::Open | TransactionStatus::Submitted => {
                    Ok((snapshot.changes, snapshot.transaction.commits))
                }
            }
        },
        |store, main, merged, commits| {
            store.apply_transaction(id, commits, main, merged, &signature)
        },
    )?;
    Ok(report_merge(
        lang,
        out,
        revision,
        "export.cli_applied",
        id.0,
    ))
}

// --- revert ---

/// Cherche dans tout l'historique, lu par pages : un commit peut être ancien.
fn find_commit(opened: &mut OpenProject, query: &str) -> Result<LoggedCommit, Failure> {
    const PAGE: usize = 500;
    let mut all: Vec<LoggedCommit> = Vec::new();
    loop {
        let oldest_read = all.last().and_then(|c| c.revision);
        let page = opened.with_store(|s| s.history(oldest_read, PAGE))?;
        let is_last = page.len() < PAGE;
        all.extend(page);
        if is_last {
            break;
        }
    }
    let ids = all.iter().enumerate().map(|(index, c)| (c.id.0, index));
    let index = find_by_id(opened.lang, query, ids)?;
    Ok(all.swap_remove(index))
}

pub(crate) fn revert_commit(
    a: &RevertArgs,
    env: &Env,
    out: &mut dyn Write,
) -> Result<i32, Failure> {
    let mut opened = open_project(&a.common, env, Access::Write)?;
    let lang = opened.lang;
    let commit = find_commit(&mut opened, &a.commit)?;
    let id = commit.id.0;
    let undo = commit.changes.net_effect().inverse();
    let message = a.message.clone().unwrap_or_else(|| {
        // Texte du commit annulé : son message, sinon sa description.
        let after = &opened.snapshot.project;
        let mut before = after.clone();
        before.apply(&undo);
        let text = describe_commit(lang, &commit, &before, after);
        lang.tr_with(
            "export.cli_revert_message",
            &[("id", &short_id(id)), ("text", &text)],
        )
    });
    let signature = Signature {
        author: env.author(),
        by_ai: false,
        message,
    };
    let revision = merge_into_main_version(
        &mut opened,
        out,
        a.conflicts.preferred_side(),
        "export.cli_conflict_hint_revert",
        |_| Ok((undo.clone(), ())),
        |store, main, merged, ()| store.commit_signed(Some(main), merged, &signature),
    )?;
    Ok(report_merge(lang, out, revision, "export.cli_reverted", id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_found_by_any_end_and_by_the_start_of_what_is_shown() {
        let id = Uuid::parse_str("019b6a2e-7c11-7a4d-9f3e-55d0e40c7bcf").expect("uuid");
        let other = Uuid::parse_str("019b6a2e-7c11-7a4d-9f3e-55d0e40d0000").expect("uuid");
        let find = |query: &str| find_by_id(Lang::En, query, [(id, 1), (other, 2)]);
        let whole = id.to_string();
        assert_eq!(short_id(id), "e40c7bcf");
        for query in ["e40c", "E40C7B", "e40c7bcf", "7bcf", &whole] {
            assert_eq!(find(query).ok(), Some(1), "{query}");
        }
        for query in ["e40", "ffff", "", "019b6a2e"] {
            assert!(find(query).is_err(), "{query}");
        }
    }

    #[test]
    fn times_follow_the_time_zone_and_its_daylight_saving() {
        let paris = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").expect("time zone");
        let paris = Some(&paris);
        // 2026-12-22 23:30 UTC : à Paris, c'est déjà le lendemain.
        assert_eq!(format_time(1_797_982_200_000, paris), "2026-12-23 00:30");
        assert_eq!(format_time(1_797_982_200_000, None), "2026-12-22 23:30 UTC");
        // 2026-07-01 12:00 UTC, en heure d'été.
        assert_eq!(format_time(1_782_907_200_000, paris), "2026-07-01 14:00");
        assert_eq!(format_time(0, None), "1970-01-01 00:00 UTC");
        assert_eq!(format_time(i64::MAX, paris), format!("{} ms", i64::MAX));
    }
}
