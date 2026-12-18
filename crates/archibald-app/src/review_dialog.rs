//! Fenêtre de relecture : ce qui va changer, les désaccords à trancher, puis la décision.

use crate::{
    action::Action,
    background::Background,
    dialog::{self, JustOpened},
    icons::Icon,
    review::{Group, Review, Subject, can_take_incoming, has_contents},
    session::worker::{ReviewData, Waker},
    time_text,
    widgets::{self, Look},
};
use archibald_canvas::theme::{self, Palette, motion::QUICK};
use archibald_core::{Conflict, EntityId, Resolution};
use archibald_export::{ChangeAction, ChangeLine, describe_conflict};
use archibald_i18n::Lang;
use archibald_store::Signature;
use egui::{Context, FontId, Frame, Label, Margin, RichText, ScrollArea, Stroke, Ui};

/// Au-delà, la liste n'est plus lisible et ralentirait l'affichage.
const MAX_LINES: usize = 400;

pub struct ReviewDialog {
    subject: Subject,
    /// `None` pendant la première lecture.
    review: Option<Review>,
    /// Une lecture est demandée.
    reading: bool,
    /// Le projet a changé pendant la relecture.
    updated: bool,
    confirm_discard: bool,
    /// Décrire et fusionner prend plusieurs images sur un grand projet : c'est fait à part, dans
    /// la langue demandée.
    computing: Background<(Lang, Option<Review>)>,
    /// Langue de la relecture affichée.
    lang: Option<Lang>,
}

impl ReviewDialog {
    pub fn new(subject: Subject) -> Self {
        Self {
            subject,
            review: None,
            reading: true,
            updated: false,
            confirm_discard: false,
            computing: Background::default(),
            lang: None,
        }
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn review(&self) -> Option<&Review> {
        self.review.as_ref()
    }

    /// Vrai s'il faut relire, quand l'un des deux côtés a avancé ; ne le dit qu'une fois.
    pub fn needs_reading(&mut self, outdated: impl FnOnce(&Review) -> bool) -> bool {
        let needed = !self.reading && self.review.as_ref().is_some_and(outdated);
        self.reading |= needed;
        self.updated |= needed;
        needed
    }

    /// Prépare la relecture de ces données, hors du fil d'interface.
    pub fn receive(&mut self, data: ReviewData, lang: Lang, wake: Waker) {
        let subject = self.subject.clone();
        let previous = self.review.as_ref().map(Review::kept_choices);
        self.computing.start(wake, move || {
            let previous = previous.unwrap_or_default();
            (lang, Review::new(&subject, data, &previous, lang))
        });
    }

    /// Reçoit la relecture préparée. Vrai s'il faut relire : la langue a changé entre-temps.
    pub fn poll(&mut self, lang: Lang) -> bool {
        if let Some((at, review)) = self.computing.poll() {
            if at != lang {
                return true;
            }
            self.reading = false;
            self.review = review;
            self.lang = Some(lang);
        }
        let shown = self.lang.is_some_and(|shown| shown != lang);
        if shown && !self.reading {
            self.reading = true;
            return true;
        }
        false
    }

    #[cfg(test)]
    fn is_computing(&self) -> bool {
        self.computing.is_running()
    }

    /// Faux quand la fenêtre doit se fermer.
    pub fn show(&mut self, ctx: &Context, lang: Lang, now_ms: i64, out: &mut Vec<Action>) -> bool {
        let title = match &self.subject {
            Subject::Transaction(_) => "review.title",
            Subject::Revert(_) => "review.revert_title",
        };
        let close = lang.tr("app.close");
        let (done, closed) =
            dialog::show(ctx, "review", lang.tr(title), close, 760.0, |ui, opened| {
                self.content(ui, lang, now_ms, opened, out)
            });
        !(done || closed)
    }

    fn content(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        now_ms: i64,
        JustOpened(_): JustOpened,
        out: &mut Vec<Action>,
    ) -> bool {
        let Some(review) = &mut self.review else {
            widgets::busy(ui, lang.tr("review.reading"));
            return false;
        };
        let (signature, includes_ai, date) = match (&self.subject, review.transaction()) {
            (Subject::Revert(commit), _) => {
                (&commit.signature, commit.includes_ai, commit.created_at_ms)
            }
            (_, Some(transaction)) => (
                &transaction.signature,
                transaction.has_ai_commits,
                transaction.updated_at_ms,
            ),
            (_, None) => return true,
        };
        if !signature.message.is_empty() {
            let text = RichText::new(&signature.message);
            let text = text.font(FontId::new(18.0, theme::display()));
            ui.add(Label::new(text).wrap());
        }
        widgets::hint(ui, &byline(lang, signature, includes_ai, now_ms, date));
        if self.updated {
            ui.add_space(8.0);
            widgets::alert(ui, lang.tr("review.updated"));
        }
        ui.add_space(12.0);

        let height = list_height(ui, 330.0, 460.0);
        let mut chosen = None;
        let transaction = self.subject.transaction();
        ScrollArea::vertical()
            .id_salt("changes")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let revert = transaction.is_none();
                let conflicts: Vec<_> = review.choices().collect();
                if !conflicts.is_empty() {
                    widgets::heading(ui, lang.tr("review.conflicts"));
                    widgets::hint(ui, lang.tr("review.conflicts_help"));
                    ui.add_space(8.0);
                }
                for (conflict, choice) in conflicts {
                    let text = describe_conflict(review.main(), conflict, lang);
                    ui.push_id(conflict.entity, |ui| {
                        let picked = show_conflict(ui, lang, conflict, &text, choice, revert);
                        chosen = picked.map(|r| (conflict.entity, r)).or(chosen);
                    });
                    ui.add_space(10.0);
                }
                let mut go = |entity| out.push(Action::RevealIn(transaction, entity));
                if review.groups.is_empty() {
                    ui.label(lang.tr("review.empty"));
                }
                show_groups(ui, lang, &review.groups, &mut go);
            });
        if let Some((entity, resolution)) = chosen {
            review.choose(entity, resolution);
        }
        ui.add_space(4.0);
        if self.confirm_discard {
            return self.discard_confirmation(ui, lang, out);
        }
        self.decision(ui, lang, out)
    }

    fn decision(&mut self, ui: &mut Ui, lang: Lang, out: &mut Vec<Action>) -> bool {
        let Some(review) = &self.review else {
            return false;
        };
        // Dire ce qui empêche d'appliquer, juste à côté du bouton.
        let blocked = match review.unsettled() {
            0 if review.count() == 0 => Some(lang.tr("review.nothing_to_apply").to_owned()),
            0 if self.reading => Some(lang.tr("review.reading").to_owned()),
            0 => None,
            1 => Some(lang.tr("review.unsettled_one").to_owned()),
            n => Some(lang.tr_with("review.unsettled_many", &[("n", &n.to_string())])),
        };
        if let Some(reason) = &blocked {
            ui.add_space(8.0);
            widgets::caution(ui, reason);
        }
        let dropped = match review.dropped() {
            0 => None,
            1 => Some(lang.tr("review.dropped_one").to_owned()),
            n => Some(lang.tr_with("review.dropped_many", &[("n", &n.to_string())])),
        };
        if let Some(text) = dropped {
            ui.add_space(6.0);
            widgets::alert(ui, &text);
        }
        let is_transaction = self.subject.transaction().is_some();
        let mut done = false;
        dialog::buttons(ui, |ui| {
            let apply = lang.tr(if is_transaction {
                "review.apply"
            } else {
                "review.revert"
            });
            let apply = ui
                .add_enabled_ui(blocked.is_none(), |ui| {
                    widgets::button(ui, Look::Accent, Some(Icon::Check), apply)
                })
                .inner;
            if apply.clicked() {
                out.push(Action::ApplyReview);
            }
            let back = widgets::button(ui, Look::Outline, None, lang.tr("review.back"));
            done = back.clicked();
            if is_transaction {
                let discard = lang.tr("review.discard");
                if widgets::button(ui, Look::Quiet, None, discard).clicked() {
                    self.confirm_discard = true;
                }
            }
        });
        done
    }

    fn discard_confirmation(&mut self, ui: &mut Ui, lang: Lang, out: &mut Vec<Action>) -> bool {
        ui.add(Label::new(lang.tr("review.discard_text")).wrap());
        dialog::buttons(ui, |ui| {
            if widgets::button(ui, Look::Accent, None, lang.tr("review.keep")).clicked() {
                self.confirm_discard = false;
            }
            let discard = lang.tr("review.discard_confirm");
            if widgets::button(ui, Look::Outline, None, discard).clicked()
                && let Some(id) = self.subject.transaction()
            {
                out.push(Action::DiscardTransaction(id));
            }
        });
        false
    }
}

/// « Claude (IA) · il y a 5 min ». `includes_ai` : l'IA a écrit une partie du contenu, quel que soit
/// celui qui signe.
pub fn byline(lang: Lang, by: &Signature, includes_ai: bool, now_ms: i64, date_ms: i64) -> String {
    let author = match by.author.trim() {
        "" => lang.tr("history.unknown_author"),
        author => author,
    };
    let ago = time_text::ago(lang, now_ms, date_ms);
    if by.by_ai {
        format!("{author} ({}) · {ago}", lang.tr("history.ai"))
    } else if includes_ai {
        format!("{author} · {ago} · {}", lang.tr("history.includes_ai"))
    } else {
        format!("{author} · {ago}")
    }
}

/// Place d'une liste dans sa fenêtre, une fois retiré ce qui l'entoure. Dans une fenêtre très basse
/// elle n'a pas de limite : mieux vaut un seul défilement que deux imbriqués.
pub fn list_height(ui: &Ui, around: f32, max: f32) -> f32 {
    let room = ui.ctx().content_rect().height() - around;
    if room < 150.0 {
        f32::INFINITY
    } else {
        room.min(max)
    }
}

fn show_conflict(
    ui: &mut Ui,
    lang: Lang,
    conflict: &Conflict,
    text: &archibald_export::ConflictText,
    choice: Option<Resolution>,
    revert: bool,
) -> Option<Resolution> {
    let palette = Palette::of(ui.ctx());
    let mut chosen = None;
    // À régler : teinté d'avertissement ; réglé : une carte comme les autres.
    let (fill, border) = match choice {
        Some(_) => (palette.sheet, palette.rule),
        None => (
            palette.panel.lerp_to_gamma(palette.warning, 0.05),
            palette.panel.lerp_to_gamma(palette.warning, 0.45),
        ),
    };
    let frame = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(theme::RADIUS_CARD)
        .inner_margin(Margin::symmetric(16, 12));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let title = RichText::new(&text.title).font(FontId::new(14.5, theme::semibold()));
        ui.add(Label::new(title).wrap());
        widgets::hint(ui, &text.reason);
        ui.add_space(10.0);
        let (other, take) = if revert {
            ("review.reverted", "review.take_revert")
        } else {
            ("review.transaction", "review.take_transaction")
        };
        let sides = [
            (
                "review.main",
                &text.main,
                "review.keep_main",
                Resolution::KeepTarget,
            ),
            (other, &text.incoming, take, Resolution::TakeIncoming),
        ];
        ui.columns(2, |columns| {
            for (ui, (side, value, action, resolution)) in columns.iter_mut().zip(sides) {
                // Les colonnes justifient leur texte, ce qui l'étire ; pas `vertical`.
                ui.vertical(|ui| {
                    widgets::field_label(ui, lang.tr(side));
                    ui.add(Label::new(value).wrap());
                    if has_contents(conflict) {
                        let consequence = match resolution {
                            Resolution::KeepTarget => "review.keeps_contents",
                            Resolution::TakeIncoming => "review.takes_contents",
                        };
                        widgets::hint(ui, lang.tr(consequence));
                    }
                    if resolution == Resolution::TakeIncoming && !can_take_incoming(conflict) {
                        return;
                    }
                    let name = format!("{}, {}", lang.tr(action), text.title);
                    ui.add_space(6.0);
                    let selected = choice == Some(resolution);
                    let radio = widgets::radio(ui, selected, lang.tr(action)).accessible_name(name);
                    if radio.clicked() {
                        chosen = Some(resolution);
                    }
                });
            }
        });
    });
    chosen
}

/// Changements par système ; `go` reçoit l'élément choisi.
pub fn show_groups(ui: &mut Ui, lang: Lang, groups: &[Group], go: &mut dyn FnMut(EntityId)) {
    let mut left = MAX_LINES;
    for group in groups {
        if left == 0 {
            break;
        }
        ui.add_space(10.0);
        widgets::heading(ui, &group.title);
        ui.add_space(2.0);
        for line in group.lines.iter().take(left) {
            show_line(ui, lang, line, go);
        }
        left = left.saturating_sub(group.lines.len());
    }
    let total: usize = groups.iter().map(|g| g.lines.len()).sum();
    if total > MAX_LINES {
        let hidden = (total - MAX_LINES).to_string();
        widgets::hint(ui, &lang.tr_with("review.more", &[("n", &hidden)]));
    }
}

fn show_line(ui: &mut Ui, lang: Lang, line: &ChangeLine, go: &mut dyn FnMut(EntityId)) {
    let palette = Palette::of(ui.ctx());
    // Le signe et le mot portent l'information ; la couleur ne fait que la renforcer.
    let (sign, word, color) = match line.action {
        ChangeAction::Added => ("+", "review.added", palette.added),
        ChangeAction::Modified => ("~", "review.modified", palette.modified),
        ChangeAction::Removed => ("−", "review.removed", palette.removed),
    };
    let name = format!("{}, {}", line.title, lang.tr(word));
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    if ui.is_rect_visible(rect) {
        let hover = crate::motion::toggle(
            ui.ctx(),
            response.id.with("hover"),
            response.hovered(),
            QUICK,
        );
        if hover > 0.0 {
            let fill = palette.sheet_alt.gamma_multiply(hover);
            ui.painter().rect_filled(rect, 8, fill);
        }
        if response.has_focus() {
            widgets::focus_ring_inside(ui, rect, 8);
        }
        // Pastille du signe, teintée de la couleur du changement.
        let badge = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 14.0, rect.center().y),
            egui::vec2(20.0, 20.0),
        );
        let tint = palette.panel.lerp_to_gamma(color, 0.16);
        ui.painter().rect_filled(badge, 6, tint);
        ui.painter().text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            sign,
            FontId::new(14.0, theme::semibold()),
            color,
        );
        let small = egui::TextStyle::Small.resolve(ui.style());
        let word_rect = ui.painter().text(
            egui::pos2(rect.right() - 8.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            lang.tr(word),
            small,
            palette.ink_soft,
        );
        let title = RichText::new(&line.title).color(palette.ink);
        let title = if line.action == ChangeAction::Removed {
            title.strikethrough()
        } else {
            title
        };
        let room = (word_rect.left() - badge.right() - 22.0).max(20.0);
        let galley = egui::WidgetText::from(title).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            room,
            egui::TextStyle::Body.resolve(ui.style()),
        );
        let at = egui::pos2(
            badge.right() + 10.0,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(at, galley, palette.ink);
    }
    if response.clicked() {
        go(line.entity);
    }
    for detail in &line.details {
        widgets::small_row(ui, |ui| {
            ui.add_space(34.0);
            let none = lang.tr("review.none");
            let before = detail.before.as_deref().unwrap_or(none);
            let after = detail.after.as_deref().unwrap_or(none);
            let value = if line.action == ChangeAction::Modified {
                format!("{before} → {after}")
            } else {
                let value = detail.after.as_deref().or(detail.before.as_deref());
                value.unwrap_or(none).to_owned()
            };
            let text = [("label", detail.label.as_str()), ("value", &value)];
            let text = lang.tr_with("review.detail", &text);
            widgets::hint(ui, &text);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, ChangeSet, Position, Project, System};
    use archibald_store::{CommitId, LoggedCommit, Revision, Snapshot};
    use std::{sync::Arc, time::Duration};

    fn revert() -> (Subject, ReviewData) {
        let mut project = Project::new("P");
        let system = System::new(Some(project.root()), "A", Position::default());
        let changes = ChangeSet(vec![Change::created(system)]);
        project.apply(&changes);
        let commit = LoggedCommit {
            id: CommitId(Default::default()),
            signature: Signature::default(),
            created_at_ms: 0,
            revision: Some(1),
            transaction: None,
            includes_ai: false,
            changes,
        };
        let main = Snapshot {
            project,
            revision: Revision {
                number: 1,
                updated_at_ms: 0,
            },
        };
        let data = ReviewData {
            main,
            transaction: None,
        };
        (Subject::Revert(Box::new(commit)), data)
    }

    /// Fait vivre la fenêtre jusqu'à la fin du calcul ; vrai s'il a fallu relire.
    fn wait(dialog: &mut ReviewDialog, lang: Lang) -> bool {
        let mut again = false;
        for _ in 0..5000 {
            again |= dialog.poll(lang);
            if !dialog.is_computing() {
                return again;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("timeout");
    }

    #[test]
    fn a_review_prepared_in_another_language_is_not_shown() {
        let (subject, data) = revert();
        let mut dialog = ReviewDialog::new(subject);
        dialog.receive(data.clone(), Lang::Fr, Arc::new(|| {}));
        // La langue change pendant le calcul.
        assert!(wait(&mut dialog, Lang::En), "read again");
        assert!(dialog.review().is_none());

        dialog.receive(data, Lang::En, Arc::new(|| {}));
        assert!(!wait(&mut dialog, Lang::En));
        let review = dialog.review().unwrap();
        assert!(review.groups[0].lines[0].title.contains('A'));
        // Une langue changée ensuite fait relire aussi ce qui est affiché.
        assert!(dialog.poll(Lang::Fr));
        assert!(!dialog.poll(Lang::Fr), "said once");
    }

    #[test]
    fn what_the_ai_wrote_is_said_even_when_the_user_signs() {
        let by = |by_ai| Signature {
            author: "Camille".into(),
            by_ai,
            message: String::new(),
        };
        let text = |by_ai, includes| byline(Lang::Fr, &by(by_ai), includes, 0, 0);
        assert!(text(false, true).ends_with("contient des changements de l'IA"));
        assert!(!text(false, false).contains("IA"));
        assert_eq!(text(true, true).matches("IA").count(), 1, "said once");
    }
}
