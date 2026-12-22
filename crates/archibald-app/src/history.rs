//! Historique de la version principale, du plus récent au plus ancien.

use crate::{
    action::Action,
    background::Background,
    dialog,
    icons::Icon,
    review::{self, SystemChanges},
    review_dialog::{byline, list_height, show_changes},
    session::worker::{HISTORY_PAGE_SIZE, HistoryPage, InterfaceWaker},
    widgets::{self, ButtonStyle},
};
use archibald_canvas::theme::{self, Palette};
use archibald_core::Project;
use archibald_export::summarize_changes;
use archibald_i18n::Lang;
use archibald_store::LoggedCommit;
use egui::{Align2, Context, Rect, Role, Sense, Stroke, TextStyle, Ui, WidgetInfo, vec2};
use std::sync::Arc;

const ROW: f32 = 54.0;

struct Entry {
    commit: LoggedCommit,
    title: String,
}

impl Entry {
    /// Forme courte de `archibald-cli` : la fin de l'UUID, son début ne distingue rien.
    fn short_id(&self) -> String {
        let id = self.commit.id.0.simple().to_string();
        id[id.len() - 8..].to_owned()
    }

    fn byline(&self, lang: Lang, now_ms: i64) -> String {
        let commit = &self.commit;
        let (by, ai) = (&commit.signature, commit.includes_ai);
        byline(lang, by, ai, now_ms, commit.created_at_ms)
    }
}

/// Une page de l'historique, décrite à part.
struct DescribedPage {
    lang: Lang,
    /// Première page : elle remplace tout ce qui était lu.
    newest: Option<Arc<Project>>,
    oldest: Project,
    entries: Vec<Entry>,
    complete: bool,
    damaged: bool,
}

/// Commit dont on lit le détail ; `groups` manque le temps de le décrire.
struct OpenedCommit {
    index: usize,
    lang: Lang,
    groups: Option<Vec<SystemChanges>>,
}

/// Ce dont la fenêtre a besoin pour s'afficher.
#[derive(Clone, Copy)]
pub struct HistoryEnv<'a> {
    pub lang: Lang,
    pub now_ms: i64,
    pub wake: &'a InterfaceWaker,
}

#[derive(Default)]
pub struct HistoryDialog {
    entries: Vec<Entry>,
    /// Le projet après le commit le plus récent, et avant le plus ancien déjà lu. `oldest` manque
    /// pendant la description d'une page, qui part de lui.
    newest: Option<Arc<Project>>,
    oldest: Option<Project>,
    complete: bool,
    /// Un commit plus ancien ne s'annule pas en un projet cohérent : la lecture s'arrête avant lui.
    damaged: bool,
    reading: bool,
    opened: Option<OpenedCommit>,
    /// Langue des titres affichés.
    lang: Option<Lang>,
    /// Sur un grand projet, annuler et décrire des commits prend plusieurs images : c'est fait à
    /// part.
    pages: Background<DescribedPage>,
    details: Background<(usize, Lang, Vec<SystemChanges>)>,
}

impl HistoryDialog {
    pub fn new() -> Self {
        Self {
            reading: true,
            ..Self::default()
        }
    }

    /// Décrit la page reçue, hors du fil d'interface ; `poll` la reçoit.
    pub fn describe_received_page(&mut self, page: HistoryPage, lang: Lang, wake: InterfaceWaker) {
        let (start, fresh) = match page.main {
            Some(main) => (main.project, true),
            None if page.before != self.last_revision() => return,
            None => match self.oldest.take() {
                Some(oldest) => (oldest, false),
                None => return,
            },
        };
        let commits = page.commits;
        self.pages
            .start(wake, move || describe_page(start, fresh, commits, lang));
    }

    /// Reçoit ce qui a été décrit à part. Vrai s'il faut tout relire : la langue a changé.
    pub fn take_described(&mut self, lang: Lang, wake: &InterfaceWaker) -> bool {
        if let Some(read) = self.pages.poll() {
            if read.lang != lang {
                return true;
            }
            if read.newest.is_some() {
                self.entries.clear();
                self.opened = None;
                self.damaged = false;
                self.newest = read.newest;
            }
            self.entries.extend(read.entries);
            self.oldest = Some(read.oldest);
            self.complete = read.complete;
            self.damaged |= read.damaged;
            self.reading = false;
            self.lang = Some(lang);
        }
        if self.lang.is_some_and(|shown| shown != lang) && !self.pages.is_running() {
            return true;
        }
        if let Some((index, at, groups)) = self.details.poll()
            && let Some(opened) = &mut self.opened
            && (opened.index, opened.lang) == (index, at)
        {
            opened.groups = Some(groups);
        }
        if let Some(opened) = &self.opened
            && opened.lang != lang
        {
            self.open_commit(opened.index, lang, wake.clone());
        }
        false
    }

    /// La lecture demandée a échoué. Faux s'il n'y a rien à montrer.
    pub fn stop_reading(&mut self) -> bool {
        self.reading = false;
        !self.entries.is_empty()
    }

    fn last_revision(&self) -> Option<i64> {
        self.entries.last()?.commit.revision
    }

    /// Décrit, à part, les changements du commit avec les noms de son époque.
    fn open_commit(&mut self, index: usize, lang: Lang, wake: InterfaceWaker) {
        let Some(newest) = self.newest.clone() else {
            return;
        };
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        let changes = entry.commit.changes.clone();
        let later: Vec<_> = self.entries[..index]
            .iter()
            .map(|e| e.commit.changes.clone())
            .collect();
        self.opened = Some(OpenedCommit {
            index,
            lang,
            groups: None,
        });
        self.details.start(wake, move || {
            let mut after = Project::clone(&newest);
            for changes in &later {
                after.apply(&changes.inverse());
            }
            let mut before = after.clone();
            before.apply(&changes.inverse());
            (
                index,
                lang,
                review::group_by_system(&before, &after, &changes, lang),
            )
        });
    }

    /// Faux quand la fenêtre doit se fermer.
    pub fn show(&mut self, ctx: &Context, env: HistoryEnv<'_>, out: &mut Vec<Action>) -> bool {
        let lang = env.lang;
        let title = lang.tr("history.title");
        let close = lang.tr("app.close");
        let ((), closed) = dialog::show_dialog(ctx, "history", title, close, 680.0, |ui, _| {
            let height = list_height(ui, 250.0, 500.0);
            match self.opened.take() {
                Some(opened) => {
                    if self.show_commit(ui, lang, env.now_ms, height, &opened, out) {
                        self.opened = Some(opened);
                    }
                }
                None => self.show_commits(ui, env, height, out),
            }
        });
        !closed
    }

    fn show_commits(
        &mut self,
        ui: &mut Ui,
        env: HistoryEnv<'_>,
        height: f32,
        out: &mut Vec<Action>,
    ) {
        let HistoryEnv { lang, now_ms, wake } = env;
        widgets::hint(ui, lang.tr("history.help"));
        ui.add_space(12.0);
        if self.entries.is_empty() {
            if self.reading {
                widgets::busy(ui, lang.tr("review.reading"));
            } else if self.damaged {
                ui.label(lang.tr("history.damaged"));
            } else {
                ui.label(lang.tr("history.empty"));
            }
            return;
        }
        let mut opened = None;
        dialog::scrolled_list("commits", height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let count = self.entries.len();
            for (index, entry) in self.entries.iter().enumerate() {
                let last = index + 1 == count && self.complete;
                if commit_row(ui, lang, now_ms, (entry, index == 0, last)) {
                    opened = Some(index);
                }
            }
            if self.damaged {
                ui.add_space(8.0);
                widgets::alert(ui, lang.tr("history.damaged"));
            }
            if !self.complete {
                ui.add_space(8.0);
                let more = lang.tr("history.older");
                let button = ui.add_enabled_ui(!self.reading, |ui| {
                    widgets::button(ui, ButtonStyle::Outline, None, more)
                });
                if button.inner.clicked() {
                    self.reading = true;
                    out.push(Action::MoreHistory(self.last_revision()));
                }
            }
        });
        if let Some(index) = opened {
            self.open_commit(index, lang, wake.clone());
        }
    }

    /// Faux pour revenir à la liste.
    fn show_commit(
        &self,
        ui: &mut Ui,
        lang: Lang,
        now_ms: i64,
        height: f32,
        opened: &OpenedCommit,
        out: &mut Vec<Action>,
    ) -> bool {
        let Some(entry) = self.entries.get(opened.index) else {
            return false;
        };
        let mut stay = true;
        ui.horizontal(|ui| {
            let back = lang.tr("history.back");
            stay = !widgets::icon_button(ui, Icon::ArrowLeft, back).clicked();
            ui.add_space(2.0);
            widgets::heading(ui, &entry.title);
        });
        let by = entry.byline(lang, now_ms);
        let id = entry.short_id();
        // L'identifiant à droite, en police fixe, comme dans la liste.
        widgets::row_with_trailing_control(
            ui,
            &mut (),
            72.0,
            |_, ui| {
                ui.add_space(widgets::CONTROL_HEIGHT + 10.0);
                widgets::hint(ui, &by);
            },
            |_, ui| {
                let palette = Palette::of(ui.ctx());
                let text = egui::RichText::new(&id)
                    .font(egui::FontId::monospace(11.5))
                    .color(palette.secondary_text);
                ui.label(text);
            },
        );
        ui.add_space(6.0);
        dialog::scrolled_list("changes", height).show(ui, |ui| match &opened.groups {
            Some(groups) => {
                let mut go = |entity| out.push(Action::RevealIn(None, entity));
                show_changes(ui, lang, groups, &mut go);
            }
            None => widgets::busy(ui, lang.tr("review.reading")),
        });
        dialog::button_row(ui, |ui| {
            let revert = lang.tr("history.revert");
            if widgets::button(ui, ButtonStyle::Outline, Some(Icon::Undo), revert).clicked() {
                out.push(Action::Revert(Box::new(entry.commit.clone())));
            }
        });
        stay
    }
}

/// Remonte les commits d'une page à partir du projet qui les suit.
fn describe_page(
    start: Project,
    fresh: bool,
    commits: Vec<LoggedCommit>,
    lang: Lang,
) -> DescribedPage {
    let newest = fresh.then(|| Arc::new(start.clone()));
    let mut after = start;
    let mut complete = commits.len() < HISTORY_PAGE_SIZE;
    let mut damaged = false;
    let mut entries = Vec::new();
    // Un commit sépare toujours les deux projets. Une seule copie pour toute la page : sur un
    // grand projet, en faire une par commit coûtait une demi-seconde.
    let mut before = after.clone();
    for commit in commits {
        let undo = commit.changes.inverse();
        before.apply(&undo);
        if !before.is_valid() {
            // Base modifiée par un autre outil : ne rien parcourir de ce projet-là.
            damaged = true;
            complete = true;
            break;
        }
        let title = if commit.signature.message.trim().is_empty() {
            summarize_changes(&before, &after, &commit.changes, lang)
        } else {
            commit.signature.message.clone()
        };
        after.apply(&undo);
        entries.push(Entry { commit, title });
    }
    DescribedPage {
        lang,
        newest,
        oldest: after,
        entries,
        complete,
        damaged,
    }
}

/// Un commit sur la frise : un point sur le fil du temps, son titre, qui et quand.
fn commit_row(
    ui: &mut Ui,
    lang: Lang,
    now_ms: i64,
    (entry, first, last): (&Entry, bool, bool),
) -> bool {
    let palette = Palette::of(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let by = entry.byline(lang, now_ms);
    response.widget_info(|| {
        WidgetInfo::labeled(
            Role::Button,
            true,
            format!("{}, {by}, {}", entry.title, entry.short_id()),
        )
    });
    if !ui.is_rect_visible(rect) {
        return response.clicked();
    }
    let hover = widgets::row_background(ui, &response, rect, theme::RADIUS_CONTROL, 0.0);
    // Le fil relie les commits ; il s'arrête au dernier lu.
    let x = rect.left() + 18.0;
    let dot = egui::pos2(x, rect.top() + 17.0);
    let thread = Stroke::new(2.0, palette.separator);
    let top = if first { dot.y } else { rect.top() };
    let bottom = if last { dot.y } else { rect.bottom() };
    if bottom > top {
        ui.painter().vline(x, top..=bottom, thread);
    }
    ui.painter().circle(
        dot,
        5.0,
        palette.card_background,
        Stroke::new(2.0, palette.control_outline),
    );
    if hover > 0.0 {
        ui.painter().circle_filled(dot, 2.5 * hover, palette.accent);
    }

    let inner = Rect::from_min_max(
        egui::pos2(rect.left() + 36.0, rect.top() + 8.0),
        egui::pos2(rect.right() - 12.0, rect.bottom() - 8.0),
    );
    let mut right = inner.right();
    if entry.commit.signature.by_ai || entry.commit.includes_ai {
        // Marque écrite, pas seulement colorée.
        let font = egui::FontId::new(11.5, theme::semibold_font());
        let text =
            ui.painter()
                .layout_no_wrap(lang.tr("history.ai").to_owned(), font, palette.text);
        let pill = Rect::from_min_size(
            egui::pos2(inner.right() - text.size().x - 14.0, inner.top()),
            text.size() + vec2(14.0, 4.0),
        );
        ui.painter()
            .rect_filled(pill, pill.height() / 2.0, palette.selection_halo());
        ui.painter()
            .galley(pill.center() - text.size() / 2.0, text, palette.text);
        right = pill.left() - 10.0;
    }
    ui.painter().text(
        inner.right_bottom(),
        Align2::RIGHT_BOTTOM,
        entry.short_id(),
        egui::FontId::monospace(11.5),
        palette.secondary_text,
    );
    let font = egui::FontId::new(14.0, theme::medium_font());
    let title = widgets::elided_line(ui, &entry.title, right - inner.left(), font);
    ui.painter().galley(inner.min, title, palette.text);
    ui.painter().text(
        inner.left_bottom(),
        Align2::LEFT_BOTTOM,
        by,
        TextStyle::Small.resolve(ui.style()),
        palette.secondary_text,
    );
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, ChangeSet, Position, System};
    use archibald_store::{CommitId, ProjectAtRevision, Revision, Signature};
    use std::time::Duration;

    fn wake() -> InterfaceWaker {
        Arc::new(|| {})
    }

    /// Fait vivre la fenêtre jusqu'à la fin des calculs ; vrai s'il a fallu tout relire.
    fn wait(history: &mut HistoryDialog, lang: Lang) -> bool {
        let mut again = false;
        for _ in 0..5000 {
            again |= history.take_described(lang, &wake());
            if !history.pages.is_running() && !history.details.is_running() {
                return again;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("timeout");
    }

    fn groups(history: &HistoryDialog) -> &[SystemChanges] {
        let opened = history.opened.as_ref().unwrap();
        opened.groups.as_deref().unwrap()
    }

    /// Un système créé puis renommé.
    fn renamed() -> HistoryPage {
        let mut project = Project::new("P");
        let system = System::new(Some(project.root()), "Ancien", Position::default());
        let create = ChangeSet(vec![Change::created(system.clone())]);
        let renamed = System {
            name: "Nouveau".into(),
            ..system.clone()
        };
        let rename = ChangeSet(vec![Change::updated(system, renamed)]);
        project.apply(&create);
        project.apply(&rename);
        let revision = Revision {
            number: 3,
            updated_at_ms: 0,
        };
        HistoryPage {
            before: None,
            commits: vec![commit(3, rename, "Renommage"), commit(2, create, "")],
            main: Some(ProjectAtRevision { project, revision }),
        }
    }

    fn commit(revision: i64, changes: ChangeSet, message: &str) -> LoggedCommit {
        LoggedCommit {
            id: CommitId(Default::default()),
            signature: Signature {
                message: message.into(),
                ..Signature::default()
            },
            created_at_ms: 0,
            revision: Some(revision),
            transaction: None,
            includes_ai: false,
            changes,
        }
    }

    #[test]
    fn commits_are_described_as_they_were_at_the_time() {
        let mut history = HistoryDialog::new();
        history.describe_received_page(renamed(), Lang::Fr, wake());
        assert!(
            history.entries.is_empty() && history.reading,
            "described apart"
        );
        assert!(!wait(&mut history, Lang::Fr));
        assert_eq!(history.entries[0].title, "Renommage");
        assert!(history.entries[1].title.contains("Ancien"));
        assert!(history.complete && !history.reading);
        history.open_commit(1, Lang::Fr, wake());
        wait(&mut history, Lang::Fr);
        assert!(groups(&history)[0].lines[0].title.contains("Ancien"));
    }

    #[test]
    fn what_was_described_in_another_language_is_not_shown() {
        let mut history = HistoryDialog::new();
        history.describe_received_page(renamed(), Lang::Fr, wake());
        // La langue change pendant le calcul : tout est à relire.
        assert!(wait(&mut history, Lang::En));
        assert!(history.entries.is_empty());

        let mut history = HistoryDialog::new();
        history.describe_received_page(renamed(), Lang::En, wake());
        assert!(!wait(&mut history, Lang::En));
        history.open_commit(1, Lang::En, wake());
        assert!(!wait(&mut history, Lang::En));
        let english = groups(&history)[0].lines[0].title.clone();
        // Ce qui est affiché aussi : la liste est à relire, le détail se décrit à nouveau.
        assert!(history.take_described(Lang::Fr, &wake()));
        history.lang = Some(Lang::Fr);
        wait(&mut history, Lang::Fr);
        assert_ne!(groups(&history)[0].lines[0].title, english);
    }

    /// Une base modifiée à la main peut décrire un passé impossible.
    #[test]
    fn a_past_that_makes_no_sense_is_not_shown() {
        let mut project = Project::new("P");
        let system = System::new(Some(project.root()), "A", Position::default());
        let child = System::new(Some(system.id), "B", Position::default());
        let create = ChangeSet(vec![Change::created(system.clone())]);
        project.apply(&create);
        project.apply(&ChangeSet(vec![Change::created(child.clone())]));
        // Avant ce commit, A aurait été dans son propre contenu.
        let looped = System {
            parent: Some(child.id),
            ..system.clone()
        };
        let trapped = ChangeSet(vec![Change::updated(looped, system.clone())]);
        let renamed = System {
            name: "A2".into(),
            ..system.clone()
        };
        let rename = ChangeSet(vec![Change::updated(system, renamed)]);
        project.apply(&rename);
        let revision = Revision {
            number: 4,
            updated_at_ms: 0,
        };
        let mut history = HistoryDialog::new();
        let page = HistoryPage {
            before: None,
            commits: vec![
                commit(4, rename, ""),
                commit(3, trapped, ""),
                commit(2, create, ""),
            ],
            main: Some(ProjectAtRevision { project, revision }),
        };
        history.describe_received_page(page, Lang::Fr, wake());
        wait(&mut history, Lang::Fr);
        assert_eq!(history.entries.len(), 1);
        assert!(history.damaged && history.complete);
        history.open_commit(0, Lang::Fr, wake());
        wait(&mut history, Lang::Fr);
        assert!(!groups(&history).is_empty());
    }

    #[test]
    fn a_page_that_does_not_follow_is_ignored() {
        let mut history = HistoryDialog::new();
        let page = HistoryPage {
            before: Some(9),
            commits: vec![commit(8, ChangeSet::default(), "x")],
            main: None,
        };
        history.describe_received_page(page, Lang::Fr, wake());
        wait(&mut history, Lang::Fr);
        assert!(history.entries.is_empty() && history.reading);
    }
}
