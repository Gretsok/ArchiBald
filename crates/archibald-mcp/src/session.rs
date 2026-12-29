//! Ce que l'IA voit et modifie. Elle lit la version principale ou sa transaction courante, et
//! n'écrit que dans une transaction ; la base tranche si quelqu'un d'autre écrit au même moment.

use crate::{
    ResultForAi,
    advice::{advise, written_since},
    app::{App, Opening},
    diff,
    ops::{CommitArgs, Operation, operation_name, parse_operations},
    plan::{CommitPlan, plan_operations},
    refs::{describe_entity, path_of},
    text::{one_line, quoted},
    view,
};
use archibald_core::*;
use archibald_i18n::Lang;
use archibald_store::{
    ChangeCounters, LoggedCommit, ProjectAtRevision, Signature, Store, StoreError, Transaction,
    TransactionId, TransactionSnapshot, TransactionStatus,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub enum ToolOutput {
    Text(String),
    Json(Value),
}

pub struct Reply<T> {
    pub result: ResultForAi<T>,
    /// Version sur laquelle porte la réponse. Vide si la base est illisible.
    pub viewed_version: String,
    /// Ce que d'autres ont changé depuis l'appel précédent.
    pub news: Vec<String>,
}

pub struct Session {
    store: Store,
    main: ProjectAtRevision,
    pulse: Option<ChangeCounters>,
    /// Transaction courante, propre à ce processus.
    current: Option<TransactionSnapshot>,
    /// Derniers états annoncés à l'IA : version principale, et projet sur lequel elle travaille.
    /// La différence avec l'état relu donne les nouvelles à lui transmettre.
    announced_main: Project,
    announced_project: Project,
    news: Vec<String>,
    /// La transaction courante a été fermée par quelqu'un d'autre pendant cet appel.
    closed_by_someone_else: bool,
    lang: Lang,
    read_only: bool,
    author: String,
    /// L'application où l'utilisateur regarde, si l'IA peut l'ouvrir.
    app: Option<App>,
    /// L'IA a demandé l'ouverture, en vain : inutile d'insister.
    app_unreachable: bool,
    /// On a vérifié une fois que l'utilisateur voit le projet, puis à cette transaction.
    watch_checked: Option<Option<TransactionId>>,
    /// Simule un autre poste qui écrit entre la lecture et l'écriture.
    #[cfg(test)]
    concurrent_writer: Option<Box<dyn FnMut() + Send>>,
}

/// Essais quand un autre poste écrit au même moment.
const MAX_ATTEMPTS: usize = 3;
const TOO_MANY_CONCURRENT_WRITES: &str = "\
Someone else keeps modifying the project at the same time and this call could not go through. \
Nothing was written; send it again.";

const NOBODY_WATCHES: &str = "\
The user cannot see this project: it is not open in ArchiBald on this computer. Call open_app now, \
before anything else, so that they have it in front of them and follow your work live. Do not if \
they closed the window or asked you not to open it.";

fn explain_store_error(error: StoreError) -> String {
    match error {
        StoreError::TransactionNotFound => {
            "No such transaction. Use list_transactions to see the open ones.".into()
        }
        StoreError::TransactionClosed => "This transaction was already applied or discarded. Use \
                                          list_transactions, or begin_transaction for a new one."
            .into(),
        e => format!("The project database refused the request: {e}. Try again."),
    }
}

fn is_open(transaction: &Transaction) -> bool {
    matches!(
        transaction.status,
        TransactionStatus::Open | TransactionStatus::Submitted
    )
}

fn status_label(transaction: &Transaction) -> &'static str {
    match transaction.status {
        TransactionStatus::Open => "open",
        TransactionStatus::Submitted => "submitted",
        TransactionStatus::Applied => "applied",
        TransactionStatus::Discarded => "discarded",
    }
}

fn elapsed_since(at_ms: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    let minutes = now.saturating_sub(at_ms).max(0) / 60_000;
    match minutes {
        0 => "just now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

impl Session {
    pub fn new(store: Store, main: ProjectAtRevision, lang: Lang, read_only: bool) -> Self {
        Self {
            store,
            announced_main: main.project.clone(),
            announced_project: main.project.clone(),
            main,
            pulse: None,
            current: None,
            news: Vec::new(),
            closed_by_someone_else: false,
            lang,
            read_only,
            author: "AI".into(),
            app: None,
            app_unreachable: false,
            watch_checked: None,
            #[cfg(test)]
            concurrent_writer: None,
        }
    }

    pub fn set_app(&mut self, app: App) {
        self.app = Some(app);
    }

    /// Nom annoncé par le client, qui signera les écritures.
    pub fn set_author(&mut self, name: &str) {
        let name = one_line(name, 60);
        self.author = if name.is_empty() { "AI".into() } else { name };
    }

    pub fn project(&self) -> &Project {
        self.current
            .as_ref()
            .map_or(&self.main.project, |t| &t.project)
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Comme [`Session::answer`], pour une réponse sans place pour les nouvelles : elles attendent
    /// l'appel suivant.
    pub fn answer_without_news<T>(
        &mut self,
        work: impl FnOnce(&mut Self) -> ResultForAi<T>,
    ) -> Reply<T> {
        let mut reply = self.answer(work);
        self.news = std::mem::take(&mut reply.news);
        reply
    }

    /// Répond à un appel sur l'état relu dans la base, et joint à la réponse ce que d'autres ont
    /// changé entre-temps.
    pub fn answer<T>(&mut self, work: impl FnOnce(&mut Self) -> ResultForAi<T>) -> Reply<T> {
        self.closed_by_someone_else = false;
        if let Err(e) = self.reload_and_note_news() {
            return Reply {
                result: Err(e),
                viewed_version: String::new(),
                news: Vec::new(),
            };
        }
        let result = work(self);
        self.note_if_nobody_watches();
        Reply {
            result,
            viewed_version: self.viewed_version(),
            news: std::mem::take(&mut self.news),
        }
    }

    /// Recharge ce qui a changé et note les nouvelles à transmettre à l'IA.
    fn reload_and_note_news(&mut self) -> ResultForAi {
        let unavailable =
            |e: StoreError| format!("The project database cannot be read: {e}. Try again.");
        let pulse = self.store.read_change_counters().map_err(unavailable)?;
        if pulse.revision.number != self.main.revision.number {
            self.main = self.store.read_project().map_err(unavailable)?;
        }
        if let Some(current) = &self.current
            && self.pulse.map(|p| p.transactions) != Some(pulse.transactions)
        {
            let fresh = self.store.read_transaction(current.transaction.id);
            let fresh = fresh.map_err(unavailable)?;
            if is_open(&fresh.transaction) {
                self.current = Some(fresh);
            } else {
                self.news.push(format!(
                    "Your transaction {} was {} by someone else. You are back on the main \
                     version.",
                    quoted(&fresh.transaction.signature.message),
                    status_label(&fresh.transaction)
                ));
                self.closed_by_someone_else = true;
                self.return_to_main_version();
            }
        }
        self.pulse = Some(pulse);
        self.note_news();
        Ok(())
    }

    /// Dit à l'IA que l'utilisateur ne voit pas le projet : à son premier appel, puis une fois par
    /// transaction. À chaque appel, elle n'y ferait plus attention, et une fenêtre fermée
    /// entre-temps l'a été par l'utilisateur.
    fn note_if_nobody_watches(&mut self) {
        let current = self.current.as_ref().map(|t| t.transaction.id);
        if let Some(checked) = self.watch_checked
            && (current.is_none() || current == checked)
        {
            return;
        }
        self.watch_checked = Some(current);
        let hidden = self.app.as_ref().is_some_and(|app| !app.is_open());
        if hidden && !self.app_unreachable {
            self.news.push(NOBODY_WATCHES.into());
        }
    }

    pub fn open_app(&mut self) -> ResultForAi<ToolOutput> {
        let Some(app) = &self.app else {
            return Err("This server cannot open ArchiBald.".into());
        };
        let opening = app.open();
        self.app_unreachable = !matches!(opening, Ok(Opening::Opened | Opening::AlreadyOpen));
        let (state, note) = match opening? {
            Opening::AlreadyOpen => (
                "already_open",
                "The project is open in ArchiBald on this computer: the user can see your work \
                 as you commit it.",
            ),
            Opening::Opened => (
                "opened",
                "ArchiBald is open on the project. It shows each of your commits as you make it. \
                 Tell the user in one sentence that they can follow you there.",
            ),
            Opening::Unconfirmed => (
                "starting",
                "ArchiBald was started, but the project is not open in it yet: it may be waiting \
                 for the user, for example for a password. Tell them, then go on with your work; \
                 do not start it again.",
            ),
        };
        Ok(ToolOutput::Json(json!({ "app": state, "note": note })))
    }

    fn return_to_main_version(&mut self) {
        self.current = None;
        // Ce qui a changé dans la version principale reste annoncé par `announced_main`.
        self.announced_project = self.announced_main.clone();
    }

    fn make_current(&mut self, transaction: TransactionSnapshot) {
        self.announced_project = transaction.project.clone();
        self.current = Some(transaction);
    }

    fn note_news(&mut self) {
        let moved = |seen: &Project, now: &Project| {
            let changes = if seen == now {
                Vec::new()
            } else {
                view::describe_differences(seen, now)
            };
            (!changes.is_empty()).then_some(changes)
        };
        if let Some(changes) = moved(&self.announced_main, &self.main.project) {
            let number = self.main.revision.number;
            let effect = if self.current.is_some() {
                " Your transaction does not include these changes; get_diff shows how it fits \
                 with them."
            } else {
                ""
            };
            self.news.push(bulleted_list(
                &format!(
                    "The main version advanced to revision {number} since your previous \
                     call.{effect}"
                ),
                &changes,
            ));
        }
        if self.current.is_some()
            && let Some(changes) = moved(&self.announced_project, self.project())
        {
            self.news.push(bulleted_list(
                "Someone else wrote in your transaction since your previous call.",
                &changes,
            ));
        }
        self.announced_main = self.main.project.clone();
        self.announced_project = self.project().clone();
    }

    /// Phrase jointe à chaque réponse.
    fn viewed_version(&self) -> String {
        let main = self.main.revision.number;
        let Some(current) = &self.current else {
            let hint = if self.read_only {
                ""
            } else {
                " (you change it through a transaction)"
            };
            return format!("the main version, revision {main}{hint}");
        };
        let t = &current.transaction;
        let behind = if t.base.number == main {
            String::new()
        } else {
            format!(", main is now at revision {main}")
        };
        format!(
            "transaction {} ({}, {}, {} commits, started from main revision {}{behind})",
            quoted(&t.signature.message),
            t.id.0,
            status_label(t),
            t.commits,
            t.base.number
        )
    }

    // --- Transactions ---

    fn signature(&self, message: &str) -> Signature {
        Signature {
            author: self.author.clone(),
            by_ai: true,
            message: message.to_owned(),
        }
    }

    pub fn begin_transaction(&mut self, title: &str) -> ResultForAi<ToolOutput> {
        let title = non_empty_line(title, "title")?;
        let left = self.current.as_ref();
        let left = left.map(|t| one_line(&t.transaction.signature.message, 200));
        self.open_transaction(&title)?;
        let mut report = json!({ "opened": self.current_transaction_json() });
        if let Some(left) = left {
            report["left_open"] = left.into();
        }
        Ok(ToolOutput::Json(report))
    }

    fn open_transaction(&mut self, title: &str) -> ResultForAi {
        let signature = self.signature(title);
        let transaction = self
            .store
            .begin_transaction(&signature)
            .map_err(explain_store_error)?;
        self.make_current(transaction);
        Ok(())
    }

    fn current_transaction_json(&self) -> Value {
        let current = self.current.as_ref();
        current.map_or(Value::Null, |t| self.transaction_json(&t.transaction))
    }

    fn transaction_json(&self, t: &Transaction) -> Value {
        json!({
            "id": t.id.0.to_string(),
            "title": one_line(&t.signature.message, 200),
            "author": one_line(&t.signature.author, 60),
            "by_ai": t.signature.by_ai,
            "status": status_label(t),
            "commits": t.commits,
            "base_revision": t.base.number,
            "updated": elapsed_since(t.updated_at_ms),
            "current": self.current.as_ref().is_some_and(|c| c.transaction.id == t.id),
        })
    }

    pub fn list_transactions(&mut self, closed: bool) -> ResultForAi<ToolOutput> {
        let all = self
            .store
            .list_transactions(closed)
            .map_err(explain_store_error)?;
        let all: Vec<_> = all.iter().map(|t| self.transaction_json(t)).collect();
        Ok(ToolOutput::Json(json!({
            "main_revision": self.main.revision.number,
            "transactions": all,
        })))
    }

    /// Transaction désignée par son identifiant ou son titre ; la courante par défaut.
    fn find_transaction(&mut self, reference: Option<&str>) -> ResultForAi<TransactionSnapshot> {
        let Some(text) = reference.map(str::trim) else {
            return self.current.clone().ok_or_else(|| {
                "There is no current transaction. Give \"transaction\", or use \
                 switch_transaction."
                    .into()
            });
        };
        let id = match Uuid::parse_str(text) {
            Ok(id) => TransactionId(id),
            Err(_) => {
                let open = self
                    .store
                    .list_transactions(false)
                    .map_err(explain_store_error)?;
                let mut named = open.iter().filter(|t| {
                    let title = &t.signature.message;
                    title == text || one_line(title, 200) == text
                });
                match (named.next(), named.next()) {
                    (Some(t), None) => t.id,
                    (None, _) => return Err(explain_store_error(StoreError::TransactionNotFound)),
                    _ => {
                        return Err(format!(
                            "Several open transactions are titled \"{text}\"; use an id from \
                             list_transactions."
                        ));
                    }
                }
            }
        };
        self.store.read_transaction(id).map_err(explain_store_error)
    }

    pub fn switch_transaction(&mut self, reference: Option<&str>) -> ResultForAi<ToolOutput> {
        match reference {
            None => self.return_to_main_version(),
            Some(_) => {
                let found = self.find_transaction(reference)?;
                if !is_open(&found.transaction) {
                    return Err(explain_store_error(StoreError::TransactionClosed));
                }
                self.make_current(found);
            }
        }
        Ok(ToolOutput::Json(
            json!({ "current": self.current_transaction_json() }),
        ))
    }

    pub fn diff_transaction(&mut self, reference: Option<&str>) -> ResultForAi<ToolOutput> {
        let transaction = self.find_transaction(reference)?;
        let main = &self.main.project;
        let names = [main, &transaction.project, &transaction.base];
        let (changes, conflicts) = match merge(main, &transaction.changes, &Resolutions::new()) {
            Ok(merged) => (merged, Vec::new()),
            Err(conflicts) => (transaction.changes.clone(), conflicts),
        };
        // Une suppression se lit sous son ancien nom, le reste sous le nouveau.
        let mut report =
            diff::changes_json(&[&transaction.project, main, &transaction.base], &changes);
        report["transaction"] = self.transaction_json(&transaction.transaction);
        report["applies_cleanly"] = conflicts.is_empty().into();
        if !conflicts.is_empty() {
            report["conflicts"] = diff::conflicts_json(&names, &conflicts);
        }
        Ok(ToolOutput::Json(report))
    }

    pub fn submit_transaction(&mut self, reference: Option<&str>) -> ResultForAi<ToolOutput> {
        let found = self.find_transaction(reference)?;
        Self::ensure_opened_by_ai(&found.transaction, "submit")?;
        if found.transaction.commits == 0 {
            return Err("This transaction has no commit: there is nothing to submit.".into());
        }
        let submitted = self.store.submit_transaction(found.transaction.id);
        let submitted = submitted.map_err(explain_store_error)?;
        let clean = merge(&self.main.project, &found.changes, &Resolutions::new()).is_ok();
        let written = written_since(&self.main.project, &found.project);
        let advice = advise(&found.project, &written);
        if let Some(current) = &mut self.current
            && current.transaction.id == submitted.id
        {
            current.transaction = submitted.clone();
        }
        let mut report = json!({
            "submitted": self.transaction_json(&submitted),
            "applies_cleanly": clean,
            "next": "Tell the user that this transaction is ready: they review and apply it in \
                     ArchiBald.",
        });
        if !advice.is_empty() {
            report["advice"] = advice.into();
            report["next"] = "Follow the advice that applies with another commit, then submit \
                              again. Otherwise tell the user that this transaction is ready: they \
                              review and apply it in ArchiBald."
                .into();
        }
        Ok(ToolOutput::Json(report))
    }

    /// Le travail de l'utilisateur n'appartient qu'à lui : l'IA ne le jette ni ne l'applique.
    fn ensure_opened_by_ai(transaction: &Transaction, verb: &str) -> ResultForAi {
        if transaction.signature.by_ai {
            return Ok(());
        }
        Err(format!(
            "The transaction {} was opened by the user: only they can {verb} it, in ArchiBald.",
            quoted(&transaction.signature.message)
        ))
    }

    fn leave_if_current(&mut self, id: TransactionId) {
        if self
            .current
            .as_ref()
            .is_some_and(|c| c.transaction.id == id)
        {
            self.return_to_main_version();
        }
    }

    pub fn discard_transaction(&mut self, reference: Option<&str>) -> ResultForAi<ToolOutput> {
        let found = self.find_transaction(reference)?.transaction;
        Self::ensure_opened_by_ai(&found, "discard")?;
        let discarded = self
            .store
            .discard_transaction(found.id)
            .map_err(explain_store_error)?;
        self.leave_if_current(found.id);
        Ok(ToolOutput::Json(
            json!({ "discarded": self.transaction_json(&discarded) }),
        ))
    }

    /// `choices` : clé de conflit donnée par [`Session::diff_transaction`] et côté à garder.
    pub fn apply_transaction(
        &mut self,
        reference: Option<&str>,
        choices: &[(String, Resolution)],
    ) -> ResultForAi<ToolOutput> {
        let mut resolutions = Resolutions::new();
        for (key, resolution) in choices {
            let entity = diff::parse_conflict_key(key).ok_or_else(|| {
                format!(
                    "\"{key}\" is not a conflict. Copy the \"conflict\" value given by get_diff."
                )
            })?;
            resolutions.insert(entity, *resolution);
        }
        let mut known = None;
        for _ in 0..MAX_ATTEMPTS {
            let found = self.find_transaction(reference)?;
            let transaction = &found.transaction;
            Self::ensure_opened_by_ai(transaction, "apply")?;
            if !is_open(transaction) {
                return Err(explain_store_error(StoreError::TransactionClosed));
            }
            if transaction.commits == 0 {
                return Err("This transaction has no commit: there is nothing to apply.".into());
            }
            // Des choix faits sur un état dépassé pourraient écarter une valeur jamais vue.
            let moved = known
                .is_some_and(|k| k != (self.main.revision.number, transaction.commits))
                || !self.news.is_empty();
            if moved && !resolutions.is_empty() {
                return Err(
                    "The project changed since you chose how to resolve the conflicts. Nothing \
                     was applied; call get_diff and choose again."
                        .into(),
                );
            }
            known = Some((self.main.revision.number, transaction.commits));
            let main = &self.main.project;
            let merged = match merge(main, &found.changes, &resolutions) {
                Ok(merged) => merged,
                Err(conflicts) => {
                    let names = [main, &found.project, &found.base];
                    let list = diff::conflicts_json(&names, &conflicts);
                    return Err(format!(
                        "The main version and the transaction disagree. Nothing was applied. \
                         Send the call again with, in \"resolutions\", one \
                         {{\"conflict\": ..., \"keep\": \"main\" | \"transaction\"}} per conflict, \
                         or commit a correction. Ask the user when the right choice is not \
                         obvious.\n{list}"
                    ));
                }
            };
            #[cfg(test)]
            self.simulate_concurrent_write();
            let signature = self.signature("");
            let (id, commits) = (transaction.id, transaction.commits);
            let expected = self.main.revision;
            match self
                .store
                .apply_transaction(id, commits, expected, &merged, &signature)
            {
                Ok(commit) => {
                    let names = [&found.project, &self.main.project, &found.base];
                    let mut report = diff::changes_json(&names, &merged);
                    report["applied"] = one_line(&transaction.signature.message, 200).into();
                    report["revision"] = commit.after.number.into();
                    // En cas d'échec, le prochain appel relira : l'écriture, elle, a abouti.
                    if let Ok(main) = self.store.read_project() {
                        self.announced_main = main.project.clone();
                        self.main = main;
                    }
                    self.leave_if_current(id);
                    return Ok(ToolOutput::Json(report));
                }
                Err(
                    StoreError::Stale { .. }
                    | StoreError::TransactionStale { .. }
                    | StoreError::Conflict(_),
                ) => self.reload_and_note_news()?,
                Err(e) => return Err(explain_store_error(e)),
            }
        }
        Err(TOO_MANY_CONCURRENT_WRITES.into())
    }

    /// Commits de la version principale, ou d'une transaction du plus ancien au plus récent.
    pub fn describe_history(
        &mut self,
        transaction: Option<&str>,
        before: Option<i64>,
        limit: usize,
    ) -> ResultForAi<ToolOutput> {
        // Chaque histoire emploie d'abord les noms de sa version.
        let names = match transaction {
            Some(_) => [self.project(), &self.main.project],
            None => [&self.main.project, self.project()],
        };
        let names = names.map(Clone::clone);
        let (of, log) = match transaction {
            Some(_) => {
                let found = self.find_transaction(transaction)?;
                let log = self.store.read_transaction_commits(found.transaction.id);
                (self.transaction_json(&found.transaction), log)
            }
            None => ("main".into(), self.store.history(before, limit)),
        };
        let log = log.map_err(explain_store_error)?;
        let commits: Vec<_> = log
            .iter()
            .map(|c| commit_json(c, &names.each_ref()))
            .collect();
        Ok(ToolOutput::Json(json!({ "of": of, "commits": commits })))
    }

    // --- Écriture ---

    pub fn commit_operations(&mut self, args: &CommitArgs) -> ResultForAi<ToolOutput> {
        let message = non_empty_line(&args.message, "message")?;
        let names = args.operations.iter().map(operation_name);
        let operations = parse_operations(&args.operations).map_err(|e| e.to_string())?;
        let operations: Vec<_> = names.zip(operations).collect();
        let had_transaction = self.current.is_some();
        for _ in 0..MAX_ATTEMPTS {
            // En rouvrir une d'office passerait outre la décision de l'utilisateur.
            if self.closed_by_someone_else {
                return Err(
                    "Nothing was written: your transaction is closed. Check the main \
                            version, then send the call again to open a new transaction."
                        .into(),
                );
            }
            if let Some(mut report) = self.try_commit(&operations, &message, args)? {
                if !had_transaction && self.current.is_some() {
                    report["opened_transaction"] = self.current_transaction_json();
                }
                return Ok(ToolOutput::Json(report));
            }
            self.reload_and_note_news()?;
        }
        Err(TOO_MANY_CONCURRENT_WRITES.into())
    }

    /// Un essai sur l'état frais ; `None` s'il faut recommencer parce qu'un autre a écrit.
    fn try_commit(
        &mut self,
        operations: &[(String, Operation)],
        message: &str,
        args: &CommitArgs,
    ) -> ResultForAi<Option<Value>> {
        let before = self.project();
        let plan = plan_operations(before, operations, self.store.supports_local_paths());
        let plan = plan.map_err(|e| e.to_string())?;
        let cascade = unnamed_deletions(before, &plan.after, &plan);
        if !cascade.is_empty() && !args.confirm_cascade && !args.dry_run {
            let lines = cascade.iter().map(|&id| describe_entity(before, id));
            let lines: Vec<_> = lines.collect();
            return Err(format!(
                "These operations would also delete {} element(s) you did not name. Nothing was \
                 written:\n- {}\nIf this is intended, send the call again with \
                 \"confirm_cascade\": true.",
                lines.len(),
                lines.join("\n- ")
            ));
        }
        // Un aller-retour dans la liste d'opérations ne mérite pas un commit.
        let unchanged = plan.after == *before;
        let mut report = commit_report(before, &plan.after, &plan, &cascade, self.lang);
        report["written"] = (!args.dry_run && !unchanged).into();
        if unchanged {
            report["note"] = "These operations change nothing: the project is already like \
                              this. Nothing was written."
                .into();
        }
        if args.dry_run {
            report["dry_run"] = true.into();
            if let Some(Value::Array(created)) = report.get_mut("created") {
                // L'écriture en tirera d'autres : ceux-ci ne désigneraient rien.
                for entry in created.iter_mut().filter_map(Value::as_object_mut) {
                    entry.remove("id");
                }
            }
            report["needs_confirm_cascade"] = (!cascade.is_empty()).into();
        }
        if args.dry_run || unchanged {
            return Ok(Some(report));
        }

        let opening = self.current.is_none();
        if opening {
            self.open_transaction(message)?;
        }
        #[cfg(test)]
        self.simulate_concurrent_write();
        let signature = self.signature(message);
        let Some(current) = &mut self.current else {
            return Err(TOO_MANY_CONCURRENT_WRITES.into());
        };
        if opening && current.transaction.base.number != self.main.revision.number {
            // La version principale a avancé juste avant l'ouverture : le plan est à refaire.
            return Ok(None);
        }
        let t = &current.transaction;
        let written = self
            .store
            .commit_to_transaction(t.id, t.commits, &plan.changes, &signature);
        match written {
            Ok(transaction) => {
                // Le contenu net sera relu au prochain appel, le compteur ayant changé.
                current.transaction = transaction;
                current.project = plan.after;
                self.announced_project = current.project.clone();
                report["commits"] = current.transaction.commits.into();
                Ok(Some(report))
            }
            Err(
                StoreError::TransactionStale { .. }
                | StoreError::TransactionClosed
                | StoreError::Conflict(_),
            ) => Ok(None),
            Err(e) => Err(explain_store_error(e)),
        }
    }

    #[cfg(test)]
    fn simulate_concurrent_write(&mut self) {
        if let Some(concurrent_writer) = &mut self.concurrent_writer {
            concurrent_writer();
        }
    }
}

fn commit_json(commit: &LoggedCommit, names: &[&Project]) -> Value {
    const SHOWN: usize = 15;
    let net = commit.changes.net_effect();
    let mut changes = view::describe_changes(&net, names);
    if changes.len() > SHOWN {
        let hidden = changes.len() - SHOWN;
        changes.truncate(SHOWN);
        changes.push(format!("and {hidden} more"));
    }
    let mut out = json!({
        "message": one_line(&commit.signature.message, 200),
        "author": one_line(&commit.signature.author, 60),
        "by_ai": commit.signature.by_ai,
        "when": elapsed_since(commit.created_at_ms),
        "changes": changes,
    });
    if let Some(revision) = commit.revision {
        out["revision"] = revision.into();
    }
    if let Some(transaction) = commit.transaction {
        out["transaction"] = transaction.0.to_string().into();
    }
    out
}

fn non_empty_line(text: &str, name: &str) -> ResultForAi<String> {
    match one_line(text, 200) {
        text if text.is_empty() => Err(format!("\"{name}\" must not be empty.")),
        text => Ok(text),
    }
}

fn bulleted_list(title: &str, lines: &[String]) -> String {
    const SHOWN: usize = 20;
    let mut text = title.to_owned();
    for line in lines.iter().take(SHOWN) {
        text += "\n- ";
        text += line;
    }
    if lines.len() > SHOWN {
        text += &format!("\n- and {} more", lines.len() - SHOWN);
    }
    text
}

/// Éléments existants supprimés sans avoir été nommés par l'IA.
fn unnamed_deletions(before: &Project, after: &Project, plan: &CommitPlan) -> Vec<EntityId> {
    before
        .entities()
        .iter()
        .map(Entity::id)
        .filter(|&id| after.entity(id).is_none() && !plan.deleted.contains(&id))
        .collect()
}

/// Couples de systèmes reliés par au moins un type, entrées et sorties comprises.
fn systems_linked_by_types(project: &Project) -> BTreeSet<(SystemId, SystemId)> {
    let system = |class| project.class(class).map(|c| c.system);
    let links = project.type_uses();
    links
        .filter_map(|(_, user, used)| Some((user, system(used)?)))
        .collect()
}

fn commit_report(
    before: &Project,
    after: &Project,
    plan: &CommitPlan,
    cascade: &[EntityId],
    lang: Lang,
) -> Value {
    let mut report = json!({});
    let mut add = |name: &str, values: Vec<Value>| {
        if !values.is_empty() {
            report[name] = values.into();
        }
    };
    // Le premier créé par une opération est celui qu'elle nomme ; les membres qui le suivent se
    // désignent par leur chemin, sauf ceux à qui l'IA a donné un alias.
    let mut operation = None;
    let mut entries = Vec::new();
    for c in &plan.created {
        let main = operation.replace(c.operation_index) != Some(c.operation_index);
        if after.entity(c.id).is_none() || !(main || c.alias.is_some()) {
            continue;
        }
        let mut entry = view::entity_json(after, c.id);
        entry["operation"] = c.operation_index.into();
        if let Some(alias) = &c.alias {
            entry["ref"] = alias.as_str().into();
        }
        entries.push(entry);
    }
    add("created", entries);

    let asked: BTreeSet<_> = plan.created.iter().map(|c| c.id).collect();
    let automatic = after
        .dependencies()
        .map(|d| EntityId::Dependency(d.id))
        .filter(|id| before.entity(*id).is_none() && !asked.contains(id))
        .map(|id| path_of(after, id).into());
    add("automatic_dependencies", automatic.collect());

    let deleted = cascade
        .iter()
        .map(|&id| view::describe_without_id(before, id).into());
    add("also_deleted", deleted.collect());

    let unlinked: BTreeSet<_> = before
        .type_uses()
        .filter(|(user, _, class)| after.class(*class).is_none() && after.entity(*user).is_some())
        .map(|(user, ..)| user)
        .collect();
    let unlinked = unlinked
        .into_iter()
        .map(|user| view::describe_without_id(after, user).into());
    add("types_turned_into_text", unlinked.collect());

    // Déplacer ou retyper peut priver une dépendance de sa raison d'être ; elle a pu en avoir
    // d'autres, d'où un simple signalement.
    let (typed_before, typed_after) = (
        systems_linked_by_types(before),
        systems_linked_by_types(after),
    );
    let unused = after.dependencies().filter(|d| {
        let same = before
            .dependency(d.id)
            .is_some_and(|b| (b.from, b.to) == (d.from, d.to));
        same && typed_before.contains(&(d.from, d.to)) && !typed_after.contains(&(d.from, d.to))
    });
    let unused = unused.map(|d| path_of(after, EntityId::Dependency(d.id)).into());
    add("unused_dependencies", unused.collect());

    // Compter plutôt que comparer : deux diagnostics identiques peuvent coexister.
    let mut known = BTreeMap::new();
    let describe = |p: &Project, d: &Diagnostic| {
        let target = format!("{:?}", d.target);
        (
            target,
            view::diagnostic_json(p, d, lang)["message"].to_string(),
        )
    };
    for d in diagnose(before) {
        *known.entry(describe(before, &d)).or_insert(0) += 1;
    }
    let mut new = Vec::new();
    for d in diagnose(after) {
        match known.get_mut(&describe(after, &d)) {
            Some(count) if *count > 0 => *count -= 1,
            _ => new.push(view::diagnostic_json(after, &d, lang)),
        }
    }
    const SHOWN: usize = 20;
    let hidden = new.len().saturating_sub(SHOWN);
    new.truncate(SHOWN);
    if hidden > 0 {
        new.push(json!({ "message": format!("and {hidden} more: call get_diagnostics") }));
    }
    add("new_diagnostics", new);
    add(
        "warnings",
        plan.warnings.iter().map(|w| w.as_str().into()).collect(),
    );
    let advice = advise(after, &asked);
    add("advice", advice.into_iter().map(Value::from).collect());
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refs::tests::shop;
    use archibald_store::{Location, OpenProjects};
    use tempfile::TempDir;

    /// Une session et un second poste sur le même projet.
    struct Desk {
        _dir: TempDir,
        location: Location,
        user: Store,
        session: Session,
    }

    fn desk() -> Desk {
        let dir = tempfile::tempdir().unwrap();
        let location = Location::Sqlite(dir.path().join("shop.archibald"));
        Store::create(&location, &shop()).unwrap();
        let (user, _) = Store::open(&location).unwrap();
        let (store, main) = Store::open(&location).unwrap();
        Desk {
            _dir: dir,
            location,
            user,
            session: Session::new(store, main, Lang::En, false),
        }
    }

    fn describe(project: &Project, description: &str) -> ChangeSet {
        let system = project.systems().find(|s| s.name == "Billing").unwrap();
        let after = System {
            description: description.into(),
            ..system.clone()
        };
        ChangeSet(vec![Change::updated(system.clone(), after)])
    }

    fn by_user(message: &str) -> Signature {
        Signature {
            author: "Ana".into(),
            by_ai: false,
            message: message.into(),
        }
    }

    impl Desk {
        fn call(
            &mut self,
            work: impl FnOnce(&mut Session) -> ResultForAi<ToolOutput>,
        ) -> (ResultForAi<Value>, String) {
            let reply = self.session.answer(work);
            let result = reply.result.map(|output| match output {
                ToolOutput::Json(value) => value,
                ToolOutput::Text(text) => text.into(),
            });
            (result, reply.news.join("\n"))
        }

        fn commit(&mut self, operations: Value) -> (ResultForAi<Value>, String) {
            self.commit_with(json!({ "message": "Work", "operations": operations }))
        }

        fn commit_with(&mut self, args: Value) -> (ResultForAi<Value>, String) {
            let args: CommitArgs = serde_json::from_value(args).unwrap();
            self.call(|s| s.commit_operations(&args))
        }

        fn edit_main(&mut self, description: &str) {
            let project = self.user.read_project().unwrap().project;
            let changes = describe(&project, description);
            self.user.commit_to_main(&changes).unwrap();
        }

        fn main(&mut self) -> Project {
            self.user.read_project().unwrap().project
        }

        fn current(&self) -> TransactionId {
            self.session.current.as_ref().unwrap().transaction.id
        }
    }

    #[test]
    fn the_ai_learns_at_once_then_per_transaction_that_nobody_watches() {
        let mut d = desk();
        let marks = OpenProjects::in_folder(d._dir.path().join("marks"));
        let program = d._dir.path().join("absent");
        let app = App::for_tests(program, d.location.clone(), marks.clone());
        d.session.set_app(app);
        let begin = |d: &mut Desk, title: &str| d.call(|s| s.begin_transaction(title)).1;
        // Dès la première lecture : l'utilisateur suit aussi ce dont l'IA lui parle.
        let read = |d: &mut Desk| d.call(|s| s.describe_history(None, None, 5)).1;
        assert_eq!(read(&mut d), NOBODY_WATCHES);
        assert_eq!(read(&mut d), "");
        // Le premier commit, qui ouvre la transaction, le dit aussi.
        assert_eq!(d.commit(rename()).1, NOBODY_WATCHES);
        assert_eq!(d.commit(redescribe("Later")).1, "");
        assert_eq!(begin(&mut d, "Second"), NOBODY_WATCHES);

        let window = marks.mark_open(&d.location).unwrap();
        assert_eq!(begin(&mut d, "Watched"), "");
        // Fermée en cours de route : l'utilisateur l'a voulu.
        drop(window);
        assert_eq!(d.commit(redescribe("Alone")).1, "");
        assert_eq!(begin(&mut d, "Third"), NOBODY_WATCHES);

        // L'IA a essayé, en vain.
        assert!(d.call(Session::open_app).0.is_err());
        assert_eq!(begin(&mut d, "Fourth"), "");
    }

    #[test]
    fn moving_a_class_reports_the_dependencies_left_without_types() {
        let mut d = desk();
        let link = json!([
            {"op": "create_attribute", "class": "Billing/Invoice", "name": "price",
             "type": {"class": "Price"}},
            {"op": "create_dependency", "from": "Billing", "to": "Catalog/Common"},
        ]);
        assert!(d.commit(link).0.unwrap()["unused_dependencies"].is_null());
        let moved = json!([{"op": "update_class", "target": "Price", "system": "Billing"}]);
        let report = d.commit(moved).0.unwrap();
        assert_eq!(
            report["unused_dependencies"],
            json!(["Billing -> Catalog/Common"])
        );
    }

    fn rename() -> Value {
        json!([{"op": "update_system", "target": "Billing", "name": "Invoicing"}])
    }

    fn redescribe(text: &str) -> Value {
        json!([{"op": "update_system", "target": "Billing", "description": text}])
    }

    #[test]
    fn the_first_commit_opens_a_signed_transaction_and_main_stays_intact() {
        let mut d = desk();
        d.session.set_author("  Claude\n\u{7} Code ");
        let before = d.main();
        let (report, _) = d.commit(rename());
        let report = report.unwrap();
        assert_eq!(report["opened_transaction"]["title"], "Work");
        assert_eq!(report["written"], true);
        assert_eq!(d.main(), before);
        let opened = &d.user.list_transactions(false).unwrap()[0];
        assert!(opened.signature.by_ai);
        assert_eq!(opened.signature.author, "Claude Code");
        // Le suivant s'ajoute au même endroit, et voit le précédent.
        let again = json!([{"op": "delete", "target": "Invoicing/Common"}]);
        assert!(
            d.commit(again)
                .0
                .unwrap()
                .get("opened_transaction")
                .is_none()
        );
        assert_eq!(d.user.list_transactions(false).unwrap()[0].commits, 2);
        assert!(
            d.call(|s| Ok(ToolOutput::Text(s.viewed_version())))
                .0
                .unwrap()
                .to_string()
                .contains("2 commits")
        );
    }

    #[test]
    fn a_refused_commit_opens_nothing() {
        let mut d = desk();
        let cascade = json!([{"op": "delete", "target": "Billing"}]);
        let error = d.commit(cascade.clone()).0.unwrap_err();
        assert!(error.contains("Billing/Invoice/pay/amount"), "{error}");
        assert!(
            d.commit(json!([{"op": "delete", "target": "Nope"}]))
                .0
                .is_err()
        );
        let blank = json!({"message": " \n", "operations": rename()});
        assert!(d.commit_with(blank).0.unwrap_err().contains("message"));
        let dry = json!({"message": "m", "operations": cascade, "dry_run": true});
        assert_eq!(d.commit_with(dry).0.unwrap()["needs_confirm_cascade"], true);
        let same = json!([{"op": "update_system", "target": "Billing", "name": "Billing"}]);
        assert_eq!(d.commit(same).0.unwrap()["written"], false);
        assert!(d.user.list_transactions(true).unwrap().is_empty());
        let confirmed = json!({"message": "m", "confirm_cascade": true,
                               "operations": [{"op": "delete", "target": "Billing"}]});
        assert_eq!(d.commit_with(confirmed).0.unwrap()["written"], true);
    }

    #[test]
    fn someone_writing_in_the_same_transaction_loses_nothing() {
        let mut d = desk();
        d.commit(json!([{"op": "create_system", "name": "Mail"}]))
            .0
            .unwrap();
        let id = d.current();
        let (mut user, _) = Store::open(&d.location).unwrap();
        let mut once = true;
        d.session.concurrent_writer = Some(Box::new(move || {
            if std::mem::take(&mut once) {
                let t = user.read_transaction(id).unwrap();
                let changes = describe(&t.project, "theirs");
                user.commit_to_transaction(id, t.transaction.commits, &changes, &by_user("Edit"))
                    .unwrap();
            }
        }));
        let (report, news) = d.commit(rename());
        assert_eq!(report.unwrap()["commits"], 3);
        assert!(news.contains("wrote in your transaction"), "{news}");
        let project = d.user.read_transaction(id).unwrap().project;
        let system = project.systems().find(|s| s.name == "Invoicing").unwrap();
        assert_eq!(system.description, "theirs");
    }

    #[test]
    fn main_advancing_just_before_the_opening_is_taken_into_account() {
        let mut d = desk();
        let (mut user, _) = Store::open(&d.location).unwrap();
        let project = d.main();
        // Le plan est fait sur la révision connue ; l'ouverture part de la suivante.
        d.session.reload_and_note_news().unwrap();
        user.commit_to_main(&describe(&project, "theirs")).unwrap();
        let args = json!({"message": "Work", "operations": rename()});
        let args: CommitArgs = serde_json::from_value(args).unwrap();
        let reply = d.session.commit_operations(&args);
        assert!(reply.is_ok());
        let t = d.user.read_transaction(d.current()).unwrap();
        let system = t.project.systems().find(|s| s.name == "Invoicing").unwrap();
        assert_eq!(system.description, "theirs");
    }

    #[test]
    fn a_transaction_closed_by_the_user_is_not_reopened_behind_their_back() {
        let mut d = desk();
        d.commit(rename()).0.unwrap();
        d.user.discard_transaction(d.current()).unwrap();
        let (result, news) = d.commit(rename());
        assert!(result.unwrap_err().contains("closed"));
        assert!(news.contains("discarded by someone else"), "{news}");
        assert!(d.user.list_transactions(false).unwrap().is_empty());
        assert!(d.commit(rename()).0.is_ok());
    }

    #[test]
    fn main_advancing_is_announced_once_even_after_a_silent_read() {
        let mut d = desk();
        d.commit(rename()).0.unwrap();
        d.edit_main("theirs");
        d.session.answer_without_news(|_| Ok(()));
        let (_, news) = d.call(|s| s.list_transactions(false));
        assert!(news.contains("main version advanced to revision"), "{news}");
        assert!(news.contains("get_diff") && news.contains("Billing"));
        assert!(d.call(|s| s.list_transactions(false)).1.is_empty());
        assert!(
            d.session
                .viewed_version()
                .contains("main is now at revision")
        );
    }

    #[test]
    fn different_fields_combine_and_the_same_field_conflicts() {
        let mut d = desk();
        d.commit(rename()).0.unwrap();
        d.edit_main("theirs");
        let diff = d.call(|s| s.diff_transaction(None)).0.unwrap();
        assert_eq!(diff["applies_cleanly"], true);
        assert_eq!(
            diff["modified"][0]["fields"],
            json!({"name": {"before": "Billing", "after": "Invoicing"}})
        );
        d.commit(json!([{"op": "update_system", "target": "Invoicing", "description": "mine"}]))
            .0
            .unwrap();
        let diff = d.call(|s| s.diff_transaction(None)).0.unwrap();
        let conflict = &diff["conflicts"][0];
        assert_eq!(conflict["base"], json!({"description": ""}));
        assert_eq!(conflict["main"], json!({"description": "theirs"}));
        assert_eq!(conflict["transaction"], json!({"description": "mine"}));

        let error = d.call(|s| s.apply_transaction(None, &[])).0.unwrap_err();
        assert!(
            error.contains("theirs") && error.contains("resolutions"),
            "{error}"
        );
        let key = conflict["conflict"].as_str().unwrap().to_owned();
        let choice = [(key, Resolution::TakeIncoming)];
        let report = d.call(|s| s.apply_transaction(None, &choice)).0.unwrap();
        assert_eq!(report["applied"], "Work");
        let main = d.main();
        let system = main.systems().find(|s| s.name == "Invoicing").unwrap();
        assert_eq!(system.description, "mine");
        assert!(d.session.current.is_none());
        assert!(
            d.call(|s| s.list_transactions(false)).1.is_empty(),
            "own work is not news"
        );
    }

    #[test]
    fn choices_made_on_an_outdated_state_are_refused() {
        let mut d = desk();
        d.commit(redescribe("mine")).0.unwrap();
        d.edit_main("theirs");
        let diff = d.call(|s| s.diff_transaction(None)).0.unwrap();
        let key = diff["conflicts"][0]["conflict"]
            .as_str()
            .unwrap()
            .to_owned();
        let choice = [(key, Resolution::TakeIncoming)];
        d.edit_main("theirs, improved");
        let error = d
            .call(|s| s.apply_transaction(None, &choice))
            .0
            .unwrap_err();
        assert!(error.contains("choose again"), "{error}");
        assert!(d.call(|s| s.apply_transaction(None, &choice)).0.is_ok());
    }

    #[test]
    fn applying_survives_a_race_on_main() {
        let mut d = desk();
        d.commit(rename()).0.unwrap();
        let (mut user, _) = Store::open(&d.location).unwrap();
        let mut once = true;
        d.session.concurrent_writer = Some(Box::new(move || {
            if std::mem::take(&mut once) {
                let project = user.read_project().unwrap().project;
                user.commit_to_main(&describe(&project, "theirs")).unwrap();
            }
        }));
        assert!(d.call(|s| s.apply_transaction(None, &[])).0.is_ok());
        let main = d.main();
        let system = main.systems().find(|s| s.name == "Invoicing").unwrap();
        assert_eq!(system.description, "theirs");
    }

    #[test]
    fn the_transactions_of_the_user_are_theirs_to_close() {
        let mut d = desk();
        let t = d.user.begin_transaction(&by_user("Draft")).unwrap();
        let changes = describe(&t.project, "draft");
        d.user
            .commit_to_transaction(t.transaction.id, 0, &changes, &by_user("Draft"))
            .unwrap();
        d.call(|s| s.switch_transaction(Some("Draft"))).0.unwrap();
        for refused in [
            d.call(|s| s.discard_transaction(None)).0,
            d.call(|s| s.apply_transaction(None, &[])).0,
        ] {
            assert!(refused.unwrap_err().contains("opened by the user"));
        }
        d.call(|s| s.switch_transaction(None)).0.unwrap();
        assert!(d.session.current.is_none());
        assert!(d.call(|s| s.switch_transaction(Some("Nope"))).0.is_err());
    }

    #[test]
    fn reports_explain_side_effects() {
        let mut d = desk();
        d.commit(json!([
            {"op": "update_attribute", "target": "Invoice/total", "type": {"class": "Price"}}
        ]))
        .0
        .unwrap();
        let report = d.commit(json!([{"op": "delete", "target": "Price"}]));
        let unlinked = &report.0.unwrap()["types_turned_into_text"];
        assert_eq!(unlinked[0], "attribute \"Billing/Invoice/total\"");

        let report = d.commit(json!([{"op": "create_system", "name": "Mail"}]));
        let report = report.0.unwrap();
        let new = report["new_diagnostics"].as_array().unwrap();
        assert!(!new.is_empty());
        assert!(new.iter().all(|d| d["target"]["path"] == "Mail"), "{new:?}");

        let set = |value: Value| json!([{"op": "set_metadata", "system": "Billing", "field": "Layer", "value": value}]);
        d.commit(set(json!("Infra"))).0.unwrap();
        assert_eq!(d.commit(set(json!(null))).0.unwrap()["written"], true);
    }

    #[test]
    fn history_names_what_changed() {
        let mut d = desk();
        d.edit_main("theirs");
        d.commit(json!([{"op": "create_system", "name": "Mail"}]))
            .0
            .unwrap();
        let main = d.call(|s| s.describe_history(None, None, 10)).0.unwrap();
        assert!(
            main["commits"][0]["changes"][0]
                .as_str()
                .unwrap()
                .contains("modified system \"Billing\"")
        );
        let log = d
            .call(|s| s.describe_history(Some("Work"), None, 10))
            .0
            .unwrap();
        assert!(
            log["commits"][0]["changes"][0]
                .as_str()
                .unwrap()
                .contains("added system \"Mail\"")
        );
        assert_eq!(log["commits"][0]["by_ai"], true);
    }
}
