//! Historique de la version principale, du plus récent au plus ancien.

use crate::{
    action::Action,
    dialog,
    icons::Icon,
    review::{self, Group},
    review_dialog::{byline, list_height, show_groups},
    session::worker::{HistoryPage, PAGE},
    widgets::{self, Look},
};
use archibald_canvas::theme::Palette;
use archibald_core::Project;
use archibald_export::summarize;
use archibald_i18n::Lang;
use archibald_store::LoggedCommit;
use egui::{
    Align2, Context, Role, ScrollArea, Sense, Stroke, TextStyle, TextWrapMode, Ui, WidgetInfo,
    WidgetText, vec2,
};

const ROW: f32 = 42.0;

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

#[derive(Default)]
pub struct History {
    entries: Vec<Entry>,
    /// Le projet après le commit le plus récent, et avant le plus ancien déjà lu.
    newest: Option<Project>,
    oldest: Option<Project>,
    complete: bool,
    /// Un commit plus ancien ne s'annule pas en un projet cohérent : la lecture s'arrête avant lui.
    damaged: bool,
    reading: bool,
    /// Commit dont on lit le détail.
    opened: Option<(usize, Vec<Group>)>,
}

impl History {
    pub fn new() -> Self {
        Self {
            reading: true,
            ..Self::default()
        }
    }

    pub fn receive(&mut self, page: HistoryPage, lang: Lang) {
        if let Some(main) = page.main {
            *self = Self {
                newest: Some(main.project.clone()),
                oldest: Some(main.project),
                ..Self::default()
            };
        } else if page.before != self.last_revision() {
            return;
        }
        self.reading = false;
        self.complete = page.commits.len() < PAGE;
        let Some(after) = &mut self.oldest else {
            return;
        };
        // Un commit sépare toujours les deux projets. Une seule copie pour toute la page : sur un
        // grand projet, en faire une par commit figeait l'interface une demi-seconde.
        let mut before = after.clone();
        for commit in page.commits {
            let undo = commit.changes.inverse();
            before.apply(&undo);
            if !before.is_valid() {
                // Base modifiée par un autre outil : ne rien parcourir de ce projet-là.
                self.damaged = true;
                self.complete = true;
                break;
            }
            let title = if commit.signature.message.trim().is_empty() {
                summarize(&before, after, &commit.changes, lang)
            } else {
                commit.signature.message.clone()
            };
            after.apply(&undo);
            self.entries.push(Entry { commit, title });
        }
    }

    /// La lecture demandée a échoué. Faux s'il n'y a rien à montrer.
    pub fn give_up(&mut self) -> bool {
        self.reading = false;
        !self.entries.is_empty()
    }

    fn last_revision(&self) -> Option<i64> {
        self.entries.last()?.commit.revision
    }

    /// Changements du commit, décrits avec les noms de son époque.
    fn open(&mut self, index: usize, lang: Lang) {
        let Some(mut after) = self.newest.clone() else {
            return;
        };
        for entry in &self.entries[..index] {
            after.apply(&entry.commit.changes.inverse());
        }
        let changes = &self.entries[index].commit.changes;
        let mut before = after.clone();
        before.apply(&changes.inverse());
        self.opened = Some((index, review::group(&before, &after, changes, lang)));
    }

    /// Faux quand la fenêtre doit se fermer.
    pub fn show(&mut self, ctx: &Context, lang: Lang, now_ms: i64, out: &mut Vec<Action>) -> bool {
        let title = lang.tr("history.title");
        let close = lang.tr("app.close");
        let ((), closed) = dialog::show(ctx, "history", title, close, 680.0, |ui, _| {
            let height = list_height(ui, 250.0, 500.0);
            match self.opened.take() {
                Some((index, groups)) => {
                    if self.detail(ui, lang, now_ms, height, index, &groups, out) {
                        self.opened = Some((index, groups));
                    }
                }
                None => self.list(ui, lang, now_ms, height, out),
            }
        });
        !closed
    }

    fn list(&mut self, ui: &mut Ui, lang: Lang, now_ms: i64, height: f32, out: &mut Vec<Action>) {
        widgets::hint(ui, lang.tr("history.help"));
        ui.add_space(6.0);
        if self.entries.is_empty() {
            let text = if self.reading {
                "review.reading"
            } else if self.damaged {
                "history.damaged"
            } else {
                "history.empty"
            };
            ui.label(lang.tr(text));
            return;
        }
        let mut opened = None;
        ScrollArea::vertical()
            .id_salt("commits")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (index, entry) in self.entries.iter().enumerate() {
                    if commit_row(ui, lang, now_ms, entry) {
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
                        widgets::button(ui, Look::Outline, None, more)
                    });
                    if button.inner.clicked() {
                        self.reading = true;
                        out.push(Action::MoreHistory(self.last_revision()));
                    }
                }
            });
        if let Some(index) = opened {
            self.open(index, lang);
        }
    }

    /// Faux pour revenir à la liste.
    #[expect(clippy::too_many_arguments, reason = "display context, used once")]
    fn detail(
        &self,
        ui: &mut Ui,
        lang: Lang,
        now_ms: i64,
        height: f32,
        index: usize,
        groups: &[Group],
        out: &mut Vec<Action>,
    ) -> bool {
        let Some(entry) = self.entries.get(index) else {
            return false;
        };
        let mut stay = true;
        ui.horizontal(|ui| {
            let back = lang.tr("history.back");
            stay = !widgets::icon_button(ui, Icon::ArrowLeft, back).clicked();
            widgets::heading(ui, &entry.title);
        });
        let by = entry.byline(lang, now_ms);
        widgets::hint(ui, &format!("{by} · {}", entry.short_id()));
        ui.add_space(4.0);
        ScrollArea::vertical()
            .id_salt("changes")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut go = |entity| out.push(Action::RevealIn(None, entity));
                show_groups(ui, lang, groups, &mut go);
            });
        dialog::buttons(ui, |ui| {
            let revert = lang.tr("history.revert");
            if widgets::button(ui, Look::Outline, Some(Icon::Undo), revert).clicked() {
                out.push(Action::Revert(Box::new(entry.commit.clone())));
            }
        });
        stay
    }
}

fn commit_row(ui: &mut Ui, lang: Lang, now_ms: i64, entry: &Entry) -> bool {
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
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, palette.sheet_alt);
    }
    if response.has_focus() {
        widgets::focus_ring(ui, rect.shrink(1.0));
    }
    let line = Stroke::new(1.0, palette.rule);
    ui.painter()
        .hline(rect.x_range(), rect.bottom() - 0.5, line);
    let inner = rect.shrink2(vec2(8.0, 4.0));
    let mut right = inner.right();
    if entry.commit.signature.by_ai || entry.commit.includes_ai {
        // Marque écrite, pas seulement colorée.
        let font = TextStyle::Small.resolve(ui.style());
        let mark = ui.painter().text(
            inner.right_top(),
            Align2::RIGHT_TOP,
            lang.tr("history.ai"),
            font,
            palette.ink_soft,
        );
        let frame = mark.expand2(vec2(4.0, 1.0));
        ui.painter()
            .rect_stroke(frame, 2, line, egui::StrokeKind::Inside);
        right = frame.left() - 8.0;
    }
    ui.painter().text(
        inner.right_bottom(),
        Align2::RIGHT_BOTTOM,
        entry.short_id(),
        egui::FontId::monospace(11.0),
        palette.ink_soft,
    );
    let font = TextStyle::Button.resolve(ui.style());
    let title = WidgetText::from(&entry.title);
    let width = right - inner.left();
    let title = title.into_galley(ui, Some(TextWrapMode::Truncate), width, font);
    ui.painter().galley(inner.min, title, palette.ink);
    ui.painter().text(
        inner.left_bottom(),
        Align2::LEFT_BOTTOM,
        by,
        TextStyle::Small.resolve(ui.style()),
        palette.ink_soft,
    );
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, ChangeSet, Position, System};
    use archibald_store::{CommitId, Revision, Signature, Snapshot};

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

        let mut history = History::new();
        let revision = Revision {
            number: 3,
            updated_at_ms: 0,
        };
        let page = HistoryPage {
            before: None,
            commits: vec![commit(3, rename, "Renommage"), commit(2, create, "")],
            main: Some(Snapshot { project, revision }),
        };
        history.receive(page, Lang::Fr);
        assert_eq!(history.entries[0].title, "Renommage");
        assert!(history.entries[1].title.contains("Ancien"));
        assert!(history.complete);
        history.open(1, Lang::Fr);
        let (_, groups) = history.opened.as_ref().unwrap();
        assert!(groups[0].lines[0].title.contains("Ancien"));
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
        let mut history = History::new();
        let page = HistoryPage {
            before: None,
            commits: vec![
                commit(4, rename, ""),
                commit(3, trapped, ""),
                commit(2, create, ""),
            ],
            main: Some(Snapshot { project, revision }),
        };
        history.receive(page, Lang::Fr);
        assert_eq!(history.entries.len(), 1);
        assert!(history.damaged && history.complete);
        history.open(0, Lang::Fr);
        assert!(history.opened.is_some());
    }

    #[test]
    fn a_page_that_does_not_follow_is_ignored() {
        let mut history = History::new();
        let page = HistoryPage {
            before: Some(9),
            commits: vec![commit(8, ChangeSet::default(), "x")],
            main: None,
        };
        history.receive(page, Lang::Fr);
        assert!(history.entries.is_empty());
    }
}
