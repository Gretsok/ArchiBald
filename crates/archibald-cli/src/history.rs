//! Historique, transactions et annulation d'un commit, à la manière de Git.

use crate::{Access, Common, Env, Failure, Opened, count, emit, open};
use archibald_core::{ChangeSet, Conflict, Project, Resolution, Resolutions, merge};
use archibald_export::{
    ChangeAction, ChangeLine, describe_changes, describe_conflict, one_line, summarize,
};
use archibald_i18n::Lang;
use archibald_store::{
    CommitId, LoggedCommit, Signature, StoreError, Transaction, TransactionId, TransactionStatus,
};
use clap::{Args, Subcommand};
use std::io::Write;
use uuid::Uuid;

/// Nombre d'essais quand un autre poste écrit pendant qu'on fusionne.
const ATTEMPTS: usize = 5;

#[derive(Args)]
pub(crate) struct ResolveArgs {
    /// On conflict, keep the MAIN version (the project as it is now)
    #[arg(long, conflicts_with = "theirs")]
    ours: bool,
    /// On conflict, take the INCOMING side (the transaction, or the undo of the commit)
    #[arg(long)]
    theirs: bool,
}

impl ResolveArgs {
    fn side(&self) -> Option<Resolution> {
        match (self.ours, self.theirs) {
            (true, _) => Some(Resolution::KeepTarget),
            (_, true) => Some(Resolution::TakeIncoming),
            _ => None,
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum TxCommand {
    /// List the transactions (open and submitted ones; --all adds closed ones)
    List(TxListArgs),
    /// Show a transaction: its commits and its net changes
    Show(TxIdArgs),
    /// Merge a transaction into the main version
    Apply(TxApplyArgs),
    /// Abandon a transaction
    Discard(TxIdArgs),
}

impl TxCommand {
    pub fn lang(&self) -> Option<Lang> {
        match self {
            Self::List(a) => a.common.lang,
            Self::Show(a) | Self::Discard(a) => a.common.lang,
            Self::Apply(a) => a.id.common.lang,
        }
    }
}

#[derive(Args)]
pub(crate) struct TxListArgs {
    #[command(flatten)]
    common: Common,
    /// Also list applied and discarded transactions
    #[arg(long)]
    all: bool,
}

#[derive(Args)]
pub(crate) struct TxIdArgs {
    #[command(flatten)]
    common: Common,
    /// Full or abbreviated id, as printed by `transaction list`
    id: String,
}

#[derive(Args)]
pub(crate) struct TxApplyArgs {
    #[command(flatten)]
    id: TxIdArgs,
    #[command(flatten)]
    resolve: ResolveArgs,
    /// Message of the resulting commit (default: the transaction title)
    #[arg(short, long)]
    message: Option<String>,
}

#[derive(Args)]
pub(crate) struct RevertArgs {
    #[command(flatten)]
    pub common: Common,
    /// Full or abbreviated id, as printed by `history`
    commit: String,
    #[command(flatten)]
    resolve: ResolveArgs,
    /// Message of the new commit (default: says which commit is undone)
    #[arg(short, long)]
    message: Option<String>,
}

// --- Identifiants abrégés ---

/// Forme courte affichée : les 8 derniers chiffres, la partie aléatoire d'un UUID v7 (le début
/// ne change que toutes les minutes et ne distinguerait rien).
fn short(id: Uuid) -> String {
    let simple = id.simple().to_string();
    simple[simple.len() - 8..].to_owned()
}

/// Accepte l'identifiant complet, ou un début ou une fin (au moins 4 caractères) non ambigus.
fn resolve_id<T: Copy>(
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
            wanted.len() >= 4 && (simple.starts_with(&wanted) || simple.ends_with(&wanted))
        })
        .collect();
    match matches.as_slice() {
        [(_, one)] => Ok(*one),
        [] => Err(lang.tr_with("export.cli_unknown_id", &[("query", query)])),
        many => {
            let ids: Vec<_> = many.iter().map(|(id, _)| short(*id)).collect();
            Err(lang.tr_with(
                "export.cli_ambiguous_id",
                &[("query", query), ("ids", &ids.join(", "))],
            ))
        }
    }
}

pub(crate) fn resolve_transaction(
    opened: &mut Opened,
    query: &str,
) -> Result<TransactionId, Failure> {
    let all = opened
        .store
        .transactions(true)
        .map_err(|e| opened.fail(e))?;
    resolve_id(opened.lang, query, all.iter().map(|t| (t.id.0, t.id)))
}

// --- Affichage ---

/// `AAAA-MM-JJ HH:MM` en UTC, sans dépendance de calendrier.
fn format_time(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Jours depuis 1970 -> date civile (algorithme de H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// Le signataire. `includes_ai` : une IA a participé, même si c'est un humain qui signe.
fn author(lang: Lang, s: &Signature, includes_ai: bool) -> String {
    let name = one_line(&s.author);
    if s.by_ai {
        format!("{name} {}", lang.tr("export.cli_by_ai"))
    } else if includes_ai {
        format!("{name} {}", lang.tr("export.cli_with_ai"))
    } else {
        name
    }
}

fn status(lang: Lang, s: TransactionStatus) -> &'static str {
    lang.tr(match s {
        TransactionStatus::Open => "export.cli_status_open",
        TransactionStatus::Submitted => "export.cli_status_submitted",
        TransactionStatus::Applied => "export.cli_status_applied",
        TransactionStatus::Discarded => "export.cli_status_discarded",
    })
}

fn write_all(out: &mut dyn Write, text: &str) {
    // Compte rendu d'une écriture déjà faite (ou refusée) : le code de sortie la décrit, pas
    // l'affichage.
    let _ = out.write_all(text.as_bytes());
}

fn change_lines(lang: Lang, lines: &[ChangeLine], indent: &str, out: &mut String) {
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
fn commit_text(lang: Lang, commit: &LoggedCommit, before: &Project, after: &Project) -> String {
    if commit.signature.message.trim().is_empty() {
        one_line(&summarize(before, after, &commit.changes, lang))
    } else {
        one_line(&commit.signature.message)
    }
}

pub(crate) fn history(
    limit: usize,
    common: &Common,
    env: &Env,
    out: &mut dyn Write,
) -> Result<i32, Failure> {
    let mut opened = open(common, env, Access::Read)?;
    let lang = opened.lang;
    let commits = opened
        .store
        .history(None, limit)
        .map_err(|e| opened.fail(e))?;
    if commits.is_empty() {
        emit(
            lang,
            out,
            &format!("{}\n", lang.tr("export.cli_history_empty")),
        )?;
        return Ok(0);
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
            short(commit.id.0),
            format_time(commit.created_at_ms),
            author(lang, &commit.signature, commit.includes_ai),
            commit_text(lang, commit, &before, &after),
        ));
        after = before;
    }
    emit(lang, out, &text)?;
    Ok(0)
}

// --- transaction ---

pub(crate) fn transaction(
    command: &TxCommand,
    env: &Env,
    out: &mut dyn Write,
) -> Result<i32, Failure> {
    match command {
        TxCommand::List(a) => list(a, env, out),
        TxCommand::Show(a) => show(a, env, out),
        TxCommand::Apply(a) => apply(a, env, out),
        TxCommand::Discard(a) => discard(a, env, out),
    }
}

fn title(lang: Lang, t: &Transaction) -> String {
    if t.signature.message.trim().is_empty() {
        lang.tr("export.cli_untitled").to_owned()
    } else {
        one_line(&t.signature.message)
    }
}

fn list(a: &TxListArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let mut opened = open(&a.common, env, Access::Read)?;
    let lang = opened.lang;
    let all = opened
        .store
        .transactions(a.all)
        .map_err(|e| opened.fail(e))?;
    if all.is_empty() {
        emit(lang, out, &format!("{}\n", lang.tr("export.cli_tx_empty")))?;
        return Ok(0);
    }
    let mut text = String::new();
    for t in &all {
        text.push_str(&format!(
            "{}  {:<10} {:>3}  {}  {}  {}\n",
            short(t.id.0),
            status(lang, t.status),
            t.commits,
            format_time(t.updated_at_ms),
            author(lang, &t.signature, t.has_ai_commits),
            title(lang, t)
        ));
    }
    emit(lang, out, &text)?;
    Ok(0)
}

fn show(a: &TxIdArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let mut opened = open(&a.common, env, Access::Read)?;
    let lang = opened.lang;
    let id = resolve_transaction(&mut opened, &a.id)?;
    let snap = opened.store.transaction(id).map_err(|e| opened.fail(e))?;
    let log = opened
        .store
        .transaction_log(id)
        .map_err(|e| opened.fail(e))?;
    let t = &snap.transaction;
    let labeled = |key: &'static str, value: &str| {
        let args = [("label", lang.tr(key)), ("value", value)];
        lang.tr_with("export.labeled", &args).trim_end().to_owned()
    };
    let mut text = format!(
        "{}\n{}\n{}\n{}\n{}\n\n",
        lang.tr_with(
            "export.cli_tx_title",
            &[("id", &short(t.id.0)), ("status", status(lang, t.status))]
        ),
        labeled("export.cli_label_title", &title(lang, t)),
        labeled(
            "export.cli_label_author",
            &author(lang, &t.signature, t.has_ai_commits)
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
            short(commit.id.0),
            author(lang, &commit.signature, commit.includes_ai),
            commit_text(lang, commit, &state, &next)
        ));
        state = next;
    }
    let lines = describe_changes(&snap.base, &snap.project, &snap.changes, lang);
    if !lines.is_empty() {
        text.push_str(&format!("\n{}\n", labeled("export.cli_label_changes", "")));
        change_lines(lang, &lines, "  ", &mut text);
    }
    emit(lang, out, &text)?;
    Ok(0)
}

fn discard(a: &TxIdArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let mut opened = open(&a.common, env, Access::Write)?;
    let lang = opened.lang;
    let id = resolve_transaction(&mut opened, &a.id)?;
    opened.store.discard(id).map_err(|e| opened.fail(e))?;
    write_all(
        out,
        &format!(
            "{}\n",
            lang.tr_with("export.cli_discarded", &[("id", &short(id.0))])
        ),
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

fn conflict_report(
    lang: Lang,
    main: &Project,
    conflicts: &[Conflict],
    resolved_attempt: bool,
    hint: &'static str,
) -> String {
    let mut text = format!(
        "{}\n",
        lang.tr_with(
            "export.cli_conflicts",
            &[(
                "conflicts",
                &count(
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
    let hint = if resolved_attempt {
        lang.tr("export.cli_unresolved")
    } else {
        lang.tr(hint)
    };
    text.push_str(&format!("\n{hint}\n"));
    text
}

fn is_stale(e: &StoreError) -> bool {
    matches!(
        e,
        StoreError::Stale { .. } | StoreError::TransactionStale { .. } | StoreError::Conflict(_)
    )
}

fn apply(a: &TxApplyArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let mut opened = open(&a.id.common, env, Access::Write)?;
    let lang = opened.lang;
    let id = resolve_transaction(&mut opened, &a.id.id)?;
    let by = Signature {
        author: env.author(),
        by_ai: false,
        message: a.message.clone().unwrap_or_default(),
    };
    for _ in 0..ATTEMPTS {
        let snap = opened.store.transaction(id).map_err(|e| opened.fail(e))?;
        if matches!(
            snap.transaction.status,
            TransactionStatus::Applied | TransactionStatus::Discarded
        ) {
            return Err(lang.tr("export.cli_tx_closed").to_owned());
        }
        let main = opened.store.load().map_err(|e| opened.fail(e))?;
        let merged = match merge_resolving(&main.project, &snap.changes, a.resolve.side()) {
            Ok(merged) => merged,
            Err(conflicts) => {
                let attempted = a.resolve.side().is_some();
                write_all(
                    out,
                    &conflict_report(
                        lang,
                        &main.project,
                        &conflicts,
                        attempted,
                        "export.cli_conflict_hint_apply",
                    ),
                );
                return Ok(crate::EXIT_ISSUES);
            }
        };
        match opened
            .store
            .apply(id, snap.transaction.commits, main.revision, &merged, &by)
        {
            Ok(commit) => {
                let text = lang.tr_with(
                    "export.cli_applied",
                    &[
                        ("id", &short(id.0)),
                        ("revision", &commit.after.number.to_string()),
                    ],
                );
                write_all(out, &format!("{text}\n"));
                return Ok(0);
            }
            Err(e) if is_stale(&e) => {}
            Err(e) => return Err(opened.fail(e)),
        }
    }
    Err(lang.tr("export.cli_busy").to_owned())
}

// --- revert ---

fn find_commit(opened: &mut Opened, query: &str) -> Result<LoggedCommit, Failure> {
    let mut all = Vec::new();
    let mut cursor = None;
    loop {
        let page = opened
            .store
            .history(cursor, 500)
            .map_err(|e| opened.fail(e))?;
        let Some(last) = page.last().and_then(|c| c.revision) else {
            all.extend(page);
            break;
        };
        let done = page.len() < 500;
        all.extend(page);
        cursor = Some(last);
        if done {
            break;
        }
    }
    let id: CommitId = resolve_id(opened.lang, query, all.iter().map(|c| (c.id.0, c.id)))?;
    all.into_iter().find(|c| c.id == id).ok_or_else(|| {
        opened
            .lang
            .tr_with("export.cli_unknown_id", &[("query", query)])
    })
}

pub(crate) fn revert(a: &RevertArgs, env: &Env, out: &mut dyn Write) -> Result<i32, Failure> {
    let mut opened = open(&a.common, env, Access::Write)?;
    let lang = opened.lang;
    let commit = find_commit(&mut opened, &a.commit)?;
    // Texte du commit annulé : son message, sinon sa description.
    let mut before = opened.snapshot.project.clone();
    before.apply(&commit.changes.net().inverse());
    let text = commit_text(lang, &commit, &before, &opened.snapshot.project);
    let message = a.message.clone().unwrap_or_else(|| {
        lang.tr_with(
            "export.cli_revert_message",
            &[("id", &short(commit.id.0)), ("text", &text)],
        )
    });
    let by = Signature {
        author: env.author(),
        by_ai: false,
        message,
    };
    let undo = commit.changes.net().inverse();
    for _ in 0..ATTEMPTS {
        let main = opened.store.load().map_err(|e| opened.fail(e))?;
        let merged = match merge_resolving(&main.project, &undo, a.resolve.side()) {
            Ok(merged) => merged,
            Err(conflicts) => {
                write_all(
                    out,
                    &conflict_report(
                        lang,
                        &main.project,
                        &conflicts,
                        a.resolve.side().is_some(),
                        "export.cli_conflict_hint_revert",
                    ),
                );
                return Ok(crate::EXIT_ISSUES);
            }
        };
        match opened
            .store
            .commit_signed(Some(main.revision), &merged, &by)
        {
            Ok(done) => {
                let line = lang.tr_with(
                    "export.cli_reverted",
                    &[
                        ("id", &short(commit.id.0)),
                        ("revision", &done.after.number.to_string()),
                    ],
                );
                write_all(out, &format!("{line}\n"));
                return Ok(0);
            }
            Err(e) if is_stale(&e) => {}
            Err(e) => return Err(opened.fail(e)),
        }
    }
    Err(lang.tr("export.cli_busy").to_owned())
}
