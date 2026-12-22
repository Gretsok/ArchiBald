//! Menus contextuels, à la souris comme au clavier, et invitation d'un graphe vide.

use crate::{
    CanvasEvent, CanvasInput, CanvasState,
    create::{NewNode, add_attribute, add_method, corner_under, creatable, link_problem, reversed},
    scene::Scene,
    theme,
};
use archibald_core::{ClassId, Command, DependencyId, EntityId, NodeId, SystemId, SystemKind};
use egui::{
    Align, Button, Layout, Popup, PopupKind, Pos2, Rect, RichText, ScrollArea, SetOpenCommand,
    UiBuilder, containers::menu::menu_style, os::OperatingSystem, vec2,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Target {
    /// Le fond, à ce point du graphe.
    Background(Pos2),
    /// Tous les nœuds qu'on peut créer ici (touche N), posés à ce point du graphe.
    Create(Pos2),
    Node(NodeId),
    Dependency(DependencyId),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OpenMenu {
    target: Target,
    at: Pos2,
    /// Vrai jusqu'à la première image affichée.
    opening: bool,
    by_key: bool,
}

/// Choix fait dans un menu, appliqué une fois le menu dessiné.
enum Choice {
    Events(Vec<CanvasEvent>),
    Link(SystemId),
    LinkTo(SystemId, SystemId),
    New(NewNode, Pos2),
    Fit,
    Delete,
    Copy,
    Cut,
    Paste(Pos2),
}

/// Raccourci affiché : la touche Commande remplace Ctrl sur Mac.
///
/// Le système vient du contexte egui (`ctx.os()`), pas de la cible de compilation : l'application
/// réelle y trouve celui de la machine, et les tests un système fixe, pour que les noms AccessKit
/// et les captures soient les mêmes partout.
pub fn command_key(os: OperatingSystem, text: impl Into<String>) -> String {
    let text = text.into();
    match os == OperatingSystem::Mac {
        true => text.replace("Ctrl", "Cmd"),
        false => text,
    }
}

impl CanvasState {
    pub(crate) fn open_menu(&mut self, target: Target, at: Option<Pos2>) {
        let center = self.view.map_or(Pos2::ZERO, |v| v.center());
        self.menu = Some(OpenMenu {
            target,
            at: at.unwrap_or(center),
            opening: true,
            by_key: self.by_key,
        });
        self.tip = None;
    }

    pub(crate) fn show_menu(
        &mut self,
        ui: &egui::Ui,
        input: &CanvasInput<'_>,
        scene: &Scene,
        events: &mut Vec<CanvasEvent>,
    ) {
        let Some(mut menu) = self.menu else { return };
        let exists = match menu.target {
            Target::Background(_) | Target::Create(_) => true,
            Target::Node(id) => scene.rank(id).is_some(),
            Target::Dependency(id) => scene.direct_edge(id).is_some(),
        };
        let Some(graph) = self.focus.filter(|_| exists) else {
            self.menu = None;
            return;
        };
        let id = graph.with("menu");
        let set = menu.opening.then_some(SetOpenCommand::Bool(true));
        let mut choice = None;
        let shown = Popup::new(id, ui.ctx().clone(), menu.at, ui.layer_id())
            .kind(PopupKind::Menu)
            .open_memory(set)
            .layout(Layout::top_down_justified(Align::Min))
            .style(menu_style)
            .anchor_widget(graph)
            .accessible_name(input.lang.tr("canvas.menu"))
            .show(|ui| {
                ui.set_min_width(200.0);
                choice = self.menu_entries(ui, input, scene, menu.target);
                // Au clavier, la première entrée prend le focus dès que le menu a sa taille.
                if menu.by_key && !menu.opening && !ui.is_sizing_pass() {
                    menu.by_key = false;
                    let first = ui.ctx().viewport(|v| {
                        let mut all = v.this_pass.widgets.get_layer(ui.layer_id());
                        all.find(|w| w.enabled && w.sense.is_focusable())
                            .map(|w| w.id)
                    });
                    if let Some(first) = first {
                        ui.memory_mut(|m| m.request_focus(first));
                    }
                }
            });
        if menu.opening || menu.by_key {
            ui.ctx().request_repaint();
        }
        menu.opening = false;
        let open = shown.is_some() && Popup::is_id_open(ui.ctx(), id);
        self.menu = (open && choice.is_none()).then_some(menu);
        if self.menu.is_some() {
            return;
        }
        Popup::close_id(ui.ctx(), id);
        // Le focus revient au graphe, sauf si une action l'envoie ailleurs.
        self.wants_focus = true;
        ui.ctx().request_repaint();
        if let Some(choice) = choice {
            self.apply(ui.ctx(), choice, input, scene, events);
        }
    }

    fn apply(
        &mut self,
        ctx: &egui::Context,
        choice: Choice,
        input: &CanvasInput<'_>,
        scene: &Scene,
        events: &mut Vec<CanvasEvent>,
    ) {
        let found = match choice {
            Choice::Events(found) => found,
            Choice::Link(from) => {
                self.start_link(input, scene, from);
                Vec::new()
            }
            Choice::LinkTo(from, to) => self.create_dependency(input, from, to),
            Choice::New(new, at) => self.create_node_at(input, new, corner_under(at, new)),
            Choice::Fit => {
                self.fit(input.graph);
                Vec::new()
            }
            Choice::Delete => {
                let mut found = Vec::new();
                self.delete(&mut found);
                found
            }
            Choice::Copy | Choice::Cut => {
                self.copy_nodes(ctx, input.project, matches!(choice, Choice::Cut));
                Vec::new()
            }
            Choice::Paste(at) => self.paste_from_menu(input, at),
        };
        if found.iter().any(|e| matches!(e, CanvasEvent::Rename(_))) {
            self.wants_focus = false;
        }
        events.extend(found);
    }

    fn menu_entries(
        &self,
        ui: &mut egui::Ui,
        input: &CanvasInput<'_>,
        scene: &Scene,
        target: Target,
    ) -> Option<Choice> {
        let mut menu = Entries {
            ui,
            input,
            choice: None,
        };
        match target {
            Target::Create(at) => {
                let all = creatable(input.project, input.graph);
                let new = new_node_buttons(menu.ui, input, &all);
                menu.choice = new.map(|new| Choice::New(new, at));
            }
            Target::Background(at) => {
                // Le plus courant d'abord ; le reste dans un sous-menu.
                let all = creatable(input.project, input.graph);
                let first = |new: &NewNode| {
                    matches!(new, NewNode::System(SystemKind::Standard))
                        || *new == NewNode::Class(archibald_core::ClassKind::Class)
                };
                let (main, other): (Vec<NewNode>, Vec<NewNode>) = match all.iter().any(first) {
                    true => all.iter().partition(|n| first(n)),
                    // Dans un système externe, l'action est le seul choix : en tête.
                    false => (all.clone(), Vec::new()),
                };
                for new in main {
                    let key = match new {
                        NewNode::System(SystemKind::Standard) => "canvas.menu_new_system",
                        NewNode::Class(archibald_core::ClassKind::Class) => "canvas.menu_new_class",
                        other => other.name_key(),
                    };
                    menu.entry(key, new.shortcut(), || Choice::New(new, at));
                }
                if !other.is_empty() {
                    let mut chosen = None;
                    menu.ui.menu_button(input.lang.tr("node.menu_other"), |ui| {
                        ui.set_min_width(200.0);
                        chosen = new_node_buttons(ui, input, &other);
                    });
                    if let Some(new) = chosen {
                        menu.choice = Some(Choice::New(new, at));
                    }
                }
                let paste = command_key(menu.ui.ctx().os(), input.lang.tr("canvas.key_paste"));
                menu.ui.add_enabled_ui(self.can_paste(), |ui| {
                    let text = input.lang.tr("canvas.menu_paste");
                    if ui.add(Button::new(text).shortcut_text(paste)).clicked() {
                        menu.choice = Some(Choice::Paste(at));
                    }
                });
                menu.ui.separator();
                if !scene.rects.is_empty() {
                    menu.entry("canvas.menu_fit", "F", || Choice::Fit);
                }
                if input.graph != input.project.root() {
                    let parent = || Choice::Events(vec![CanvasEvent::OpenParent]);
                    menu.entry("canvas.menu_parent", "⌫", parent);
                }
            }
            Target::Node(id) => {
                let several = self.selection.nodes.len() > 1 && self.selection.nodes.contains(&id);
                if !several {
                    match id {
                        NodeId::System(id) => menu.system(id, scene),
                        NodeId::Class(id) => menu.class(id),
                    }
                    menu.ui.separator();
                }
                let copy = command_key(menu.ui.ctx().os(), input.lang.tr("canvas.key_copy"));
                menu.entry("canvas.menu_copy", &copy, || Choice::Copy);
                let cut = command_key(menu.ui.ctx().os(), input.lang.tr("canvas.key_cut"));
                menu.entry("canvas.menu_cut", &cut, || Choice::Cut);
                menu.ui.separator();
                let text = if several {
                    let n = self.selection.nodes.len().to_string();
                    input.lang.tr_with("canvas.menu_delete_many", &[("n", &n)])
                } else {
                    input.lang.tr("canvas.menu_delete").to_owned()
                };
                menu.button(text, input.lang.tr("canvas.key_delete"), || Choice::Delete);
            }
            Target::Dependency(id) => {
                let reversed = reversed(input.project, id);
                menu.ui.add_enabled_ui(reversed.is_some(), |ui| {
                    if ui.button(input.lang.tr("canvas.menu_reverse")).clicked() {
                        let event = reversed.map(CanvasEvent::Execute);
                        menu.choice = Some(Choice::Events(event.into_iter().collect()));
                    }
                });
                menu.ui.separator();
                let text = input.lang.tr("canvas.menu_delete").to_owned();
                menu.button(text, input.lang.tr("canvas.key_delete"), || {
                    Choice::Events(vec![CanvasEvent::Execute(Command::Delete(vec![
                        EntityId::Dependency(id),
                    ]))])
                });
            }
        }
        menu.choice
    }

    /// Graphe vide : quoi faire ensuite, avec les deux actions possibles.
    pub(crate) fn show_empty_invitation(
        &mut self,
        ui: &mut egui::Ui,
        input: &CanvasInput<'_>,
        scene: &Scene,
        events: &mut Vec<CanvasEvent>,
    ) {
        if !scene.rects.is_empty() || self.pending.is_some() {
            return;
        }
        let Some(view) = self.view else { return };
        let name = input.project.system(input.graph).map_or("", |s| &s.name);
        let area = Rect::from_center_size(view.center(), vec2(view.width().min(460.0), 230.0));
        let layout = Layout::top_down(Align::Center);
        let builder = UiBuilder::new()
            .id_salt("empty")
            .max_rect(area)
            .layout(layout);
        let p = input.palette;
        // Une carte posée sur la table, comme celles qui viendront la remplir.
        let card = egui::Frame::new()
            .fill(p.sheet)
            .stroke(egui::Stroke::new(1.0, p.rule))
            .corner_radius(theme::RADIUS_WINDOW)
            .shadow(p.soft_shadow(1.0))
            .inner_margin(egui::Margin::symmetric(28, 22));
        ui.scope_builder(builder, |ui| {
            card.show(ui, |ui| self.empty_card(ui, input, name, events));
        });
    }

    fn empty_card(
        &mut self,
        ui: &mut egui::Ui,
        input: &CanvasInput<'_>,
        name: &str,
        events: &mut Vec<CanvasEvent>,
    ) {
        let lang = input.lang;
        let allowed = creatable(input.project, input.graph);
        let classic = allowed.contains(&NewNode::System(SystemKind::Standard));
        ui.vertical_centered(|ui| {
            let title = lang.tr_with("canvas.empty_title", &[("name", name)]);
            let font = egui::FontId::new(18.0, theme::display());
            ui.label(RichText::new(title).font(font).color(input.palette.ink));
            if !classic {
                // Un système externe ne contient que des actions.
                let hint = lang.tr("node.empty_hint_external");
                ui.label(RichText::new(hint).color(input.palette.ink_soft));
                ui.add_space(10.0);
                let action = NewNode::System(SystemKind::Action);
                if allowed.contains(&action) {
                    let text =
                        RichText::new(lang.tr("node.empty_action")).color(input.palette.on_accent);
                    let primary = Button::new(text)
                        .fill(input.palette.accent)
                        .shortcut_text(RichText::new("A").color(input.palette.on_accent));
                    if ui.add(primary.min_size(vec2(190.0, 32.0))).clicked() {
                        events.extend(self.create_node(input, action));
                    }
                }
                return;
            }
            let hint = RichText::new(lang.tr("canvas.empty_hint")).color(input.palette.ink_soft);
            ui.label(hint);
            ui.add_space(10.0);
            let primary = Button::new(
                RichText::new(lang.tr("canvas.empty_system")).color(input.palette.on_accent),
            )
            .fill(input.palette.accent)
            .shortcut_text(RichText::new("S").color(input.palette.on_accent));
            let secondary = Button::new(lang.tr("canvas.empty_class")).shortcut_text("C");
            let width = 190.0;
            if ui.add(primary.min_size(vec2(width, 32.0))).clicked() {
                events.extend(self.create_system(input));
            }
            if ui.add(secondary.min_size(vec2(width, 32.0))).clicked() {
                events.extend(self.create_class(input));
            }
        });
    }
}

/// Un bouton par nœud à créer, rangés par familles. Défile si la fenêtre est trop basse pour
/// tous les montrer.
fn new_node_buttons(
    ui: &mut egui::Ui,
    input: &CanvasInput<'_>,
    nodes: &[NewNode],
) -> Option<NewNode> {
    let mut chosen = None;
    let height = (ui.ctx().content_rect().height() - 48.0).max(120.0);
    // Barre fine toujours visible : sans elle, rien ne dirait qu'il reste des entrées plus bas.
    ui.spacing_mut().scroll = egui::style::ScrollStyle::thin();
    // Sans hauteur minimale, le menu s'arrêterait à la taille par défaut d'une fenêtre egui.
    let area = ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height);
    area.show(ui, |ui| {
        // Quatorze entrées : plus serrées que dans un petit menu.
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut group = None;
        for new in nodes {
            if group != Some(new.group()) {
                if group.is_some() {
                    ui.separator();
                }
                group = Some(new.group());
                if let Some(title) = new.group().title_key() {
                    let title = RichText::new(input.lang.tr(title)).small();
                    ui.label(title.color(input.palette.ink_soft));
                }
            }
            let mut button = Button::new(input.lang.tr(new.name_key()));
            if !new.shortcut().is_empty() {
                button = button.shortcut_text(new.shortcut());
            }
            let response = ui.add(button);
            // Au clavier, l'entrée atteinte vient sous les yeux.
            if response.gained_focus() {
                response.scroll_to_me(None);
            }
            if response.clicked() {
                chosen = Some(*new);
            }
        }
    });
    chosen
}

struct Entries<'a, 'b> {
    ui: &'a mut egui::Ui,
    input: &'a CanvasInput<'b>,
    choice: Option<Choice>,
}

impl Entries<'_, '_> {
    fn entry(&mut self, key: &'static str, shortcut: &str, choice: impl FnOnce() -> Choice) {
        self.button(self.input.lang.tr(key).to_owned(), shortcut, choice);
    }

    fn button(&mut self, text: String, shortcut: &str, choice: impl FnOnce() -> Choice) {
        let mut button = Button::new(text);
        if !shortcut.is_empty() {
            button = button.shortcut_text(shortcut);
        }
        if self.ui.add(button).clicked() {
            self.choice = Some(choice());
        }
    }

    fn system(&mut self, id: SystemId, scene: &Scene) {
        let project = self.input.project;
        let kind = project.system(id).map_or(SystemKind::Standard, |s| s.kind);
        let enter = self.input.lang.tr("canvas.key_enter");
        if kind == SystemKind::Reference {
            let go = || Choice::Events(vec![CanvasEvent::OpenReferenceTarget(id)]);
            self.entry("node.menu_go_to_target", enter, go);
        } else if !kind.is_leaf() {
            let open = || Choice::Events(vec![CanvasEvent::OpenSystem(id)]);
            self.entry("canvas.menu_open", enter, open);
        }
        let rename = || Choice::Events(vec![CanvasEvent::Rename(EntityId::System(id))]);
        self.entry("canvas.menu_rename", "F2", rename);
        let references = project.references_to(id).len();
        if references > 0 {
            let n = references.to_string();
            let text = self
                .input
                .lang
                .tr_with("node.menu_references", &[("n", &n)]);
            let show = || Choice::Events(vec![CanvasEvent::ShowReferences(id)]);
            self.button(text, "", show);
        }
        self.ui.separator();
        let mut targets: Vec<(&str, SystemId)> = scene
            .content
            .nodes
            .iter()
            .filter(|n| link_problem(project, id, n.id).is_none())
            .filter_map(|n| match n.id {
                NodeId::System(target) => Some((n.name.as_str(), target)),
                NodeId::Class(_) => None,
            })
            .collect();
        targets.sort_by_key(|(name, _)| name.to_lowercase());
        if targets.is_empty() {
            let text = self.input.lang.tr("canvas.menu_link_none");
            self.ui.add_enabled(false, Button::new(text));
            return;
        }
        self.entry("canvas.menu_link_pick", "D", || Choice::Link(id));
        let mut chosen = None;
        self.ui
            .menu_button(self.input.lang.tr("canvas.menu_link"), |ui| {
                ui.set_min_width(160.0);
                ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for (i, (name, target)) in targets.iter().enumerate() {
                        // Deux systèmes peuvent porter le même nom.
                        ui.push_id(i, |ui| {
                            if ui.button(*name).clicked() {
                                chosen = Some(*target);
                            }
                        });
                    }
                });
            });
        if let Some(target) = chosen {
            self.choice = Some(Choice::LinkTo(id, target));
        }
    }

    fn class(&mut self, id: ClassId) {
        let rename = || Choice::Events(vec![CanvasEvent::Rename(EntityId::Class(id))]);
        self.entry("canvas.menu_rename", "F2", rename);
        self.ui.separator();
        let input = self.input;
        let attribute = || Choice::Events(add_attribute(input, id));
        self.entry("canvas.menu_add_attribute", "", attribute);
        // Une structure ou une énumération n'a pas de méthodes.
        let kind = input.project.class(id).map(|c| c.kind);
        if kind == Some(archibald_core::ClassKind::Class) {
            let method = || Choice::Events(add_method(input, id));
            self.entry("canvas.menu_add_method", "", method);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_key_replaces_ctrl_on_mac_only() {
        assert_eq!(command_key(OperatingSystem::Mac, "Ctrl+Maj+Z"), "Cmd+Maj+Z");
        for os in [OperatingSystem::Windows, OperatingSystem::Nix] {
            assert_eq!(command_key(os, "Ctrl+Maj+Z"), "Ctrl+Maj+Z");
        }
    }
}
