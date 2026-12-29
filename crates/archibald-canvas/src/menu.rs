//! Menus contextuels, à la souris comme au clavier, et invitation d'un graphe vide.

use crate::{
    CanvasEvent, CanvasInput, CanvasState,
    create::{
        NewNode, add_attribute, add_method, corner_under, creatable_nodes, link_problem, reversed,
    },
    scene::Scene,
    theme,
};
use archibald_core::{
    ClassId, ClassKind, Command, DependencyId, EntityId, NodeId, SystemId, SystemKind,
};
use egui::{
    Align, Button, Layout, Popup, PopupKind, Pos2, Rect, RichText, ScrollArea, SetOpenCommand,
    UiBuilder, containers::menu::menu_style, os::OperatingSystem, text::LayoutJob, vec2,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MenuTarget {
    /// Le fond, à ce point du graphe.
    Background(Pos2),
    /// Tous les nœuds qu'on peut créer ici (touche N), posés à ce point du graphe.
    Create(Pos2),
    Node(NodeId),
    Dependency(DependencyId),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OpenMenu {
    target: MenuTarget,
    at: Pos2,
    /// Vrai jusqu'à la première image affichée.
    opening: bool,
    by_keyboard: bool,
}

/// Choix fait dans un menu, appliqué une fois le menu dessiné.
enum MenuChoice {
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
pub fn shortcut_text_for_os(os: OperatingSystem, text: impl Into<String>) -> String {
    let text = text.into();
    match os == OperatingSystem::Mac {
        true => text.replace("Ctrl", "Cmd"),
        false => text,
    }
}

impl CanvasState {
    pub(crate) fn open_menu(&mut self, target: MenuTarget, at: Option<Pos2>) {
        let center = self.view.map_or(Pos2::ZERO, |v| v.center());
        self.menu = Some(OpenMenu {
            target,
            at: at.unwrap_or(center),
            opening: true,
            by_keyboard: self.uses_keyboard,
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
            MenuTarget::Background(_) | MenuTarget::Create(_) => true,
            MenuTarget::Node(id) => scene.rank(id).is_some(),
            MenuTarget::Dependency(id) => scene.direct_edge(id).is_some(),
        };
        let Some(graph) = self.surface_id.filter(|_| exists) else {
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
                if menu.by_keyboard && !menu.opening && !ui.is_sizing_pass() {
                    menu.by_keyboard = false;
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
        if menu.opening || menu.by_keyboard {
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
            self.apply_menu_choice(ui.ctx(), choice, input, scene, events);
        }
    }

    fn apply_menu_choice(
        &mut self,
        ctx: &egui::Context,
        choice: MenuChoice,
        input: &CanvasInput<'_>,
        scene: &Scene,
        events: &mut Vec<CanvasEvent>,
    ) {
        let found = match choice {
            MenuChoice::Events(found) => found,
            MenuChoice::Link(from) => {
                self.start_link(input, scene, from);
                Vec::new()
            }
            MenuChoice::LinkTo(from, to) => self.create_dependency(input, from, to),
            MenuChoice::New(new, at) => self.create_node_at(input, new, corner_under(at, new)),
            MenuChoice::Fit => {
                self.fit_graph_to_view(input.graph);
                Vec::new()
            }
            MenuChoice::Delete => {
                let mut found = Vec::new();
                self.delete_targets(&mut found);
                found
            }
            MenuChoice::Copy | MenuChoice::Cut => {
                self.copy_nodes(ctx, input.project, matches!(choice, MenuChoice::Cut));
                Vec::new()
            }
            MenuChoice::Paste(at) => self.paste_from_menu(input, at),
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
        target: MenuTarget,
    ) -> Option<MenuChoice> {
        let os = ui.ctx().os();
        let mut menu = MenuEntries {
            ui,
            input,
            choice: None,
        };
        match target {
            MenuTarget::Create(at) => {
                let all = creatable_nodes(input.project, input.graph);
                let new = new_node_buttons(menu.ui, input, &all);
                menu.choice = new.map(|new| MenuChoice::New(new, at));
            }
            MenuTarget::Background(at) => {
                // Le plus courant d'abord ; le reste dans un sous-menu.
                let all = creatable_nodes(input.project, input.graph);
                let first = |new: &NewNode| {
                    matches!(new, NewNode::System(SystemKind::Standard))
                        || *new == NewNode::Class(ClassKind::Class)
                };
                let (main, other): (Vec<NewNode>, Vec<NewNode>) = match all.iter().any(first) {
                    true => all.iter().partition(|n| first(n)),
                    // Dans un système externe, l'action est le seul choix : en tête.
                    false => (all.clone(), Vec::new()),
                };
                for new in main {
                    let key = match new {
                        NewNode::System(SystemKind::Standard) => "canvas.menu_new_system",
                        NewNode::Class(ClassKind::Class) => "canvas.menu_new_class",
                        other => other.name_key(),
                    };
                    menu.entry(key, new.shortcut(), || MenuChoice::New(new, at));
                }
                if !other.is_empty() {
                    let mut chosen = None;
                    menu.ui.menu_button(input.lang.tr("node.menu_other"), |ui| {
                        ui.set_min_width(200.0);
                        chosen = new_node_buttons(ui, input, &other);
                    });
                    if let Some(new) = chosen {
                        menu.choice = Some(MenuChoice::New(new, at));
                    }
                }
                let paste = shortcut_text_for_os(os, input.lang.tr("canvas.key_paste"));
                menu.ui.add_enabled_ui(self.can_paste(), |ui| {
                    let text = input.lang.tr("canvas.menu_paste");
                    if ui.add(Button::new(text).shortcut_text(paste)).clicked() {
                        menu.choice = Some(MenuChoice::Paste(at));
                    }
                });
                menu.ui.separator();
                if !scene.rects.is_empty() {
                    menu.entry("canvas.menu_fit", "F", || MenuChoice::Fit);
                }
                if input.graph != input.project.root() {
                    let parent = || MenuChoice::Events(vec![CanvasEvent::OpenParent]);
                    menu.entry("canvas.menu_parent", "⌫", parent);
                }
            }
            MenuTarget::Node(id) => {
                let several = self.selection.nodes.len() > 1 && self.selection.nodes.contains(&id);
                if !several {
                    match id {
                        NodeId::System(id) => menu.system(id, scene),
                        NodeId::Class(id) => menu.class(id),
                    }
                    menu.ui.separator();
                }
                let shortcut = |key| shortcut_text_for_os(os, input.lang.tr(key));
                let (copy, cut) = (shortcut("canvas.key_copy"), shortcut("canvas.key_cut"));
                menu.entry("canvas.menu_copy", &copy, || MenuChoice::Copy);
                menu.entry("canvas.menu_cut", &cut, || MenuChoice::Cut);
                menu.ui.separator();
                let text = if several {
                    let n = self.selection.nodes.len().to_string();
                    input.lang.tr_with("canvas.menu_delete_many", &[("n", &n)])
                } else {
                    input.lang.tr("canvas.menu_delete").to_owned()
                };
                menu.button(text, input.lang.tr("canvas.key_delete"), || {
                    MenuChoice::Delete
                });
            }
            MenuTarget::Dependency(id) => {
                let reversed = reversed(input.project, id);
                menu.ui.add_enabled_ui(reversed.is_some(), |ui| {
                    if ui.button(input.lang.tr("canvas.menu_reverse")).clicked() {
                        let event = reversed.map(CanvasEvent::Execute);
                        menu.choice = Some(MenuChoice::Events(event.into_iter().collect()));
                    }
                });
                menu.ui.separator();
                let text = input.lang.tr("canvas.menu_delete").to_owned();
                menu.button(text, input.lang.tr("canvas.key_delete"), || {
                    MenuChoice::Events(vec![CanvasEvent::Execute(Command::Delete(vec![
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
        if !scene.rects.is_empty() || self.pending_selection.is_some() {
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
            .fill(p.card_background)
            .stroke(egui::Stroke::new(1.0, p.separator))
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
        let (lang, p) = (input.lang, input.palette);
        let allowed = creatable_nodes(input.project, input.graph);
        let action = NewNode::System(SystemKind::Action);
        // Un système externe ne contient que des actions.
        let (hint, choices): (_, &[_]) = if allowed.contains(&NewNode::System(SystemKind::Standard))
        {
            let system = ("canvas.empty_system", NewNode::System(SystemKind::Standard));
            let class = ("canvas.empty_class", NewNode::Class(ClassKind::Class));
            ("canvas.empty_hint", &[system, class])
        } else if allowed.contains(&action) {
            ("node.empty_hint_external", &[("node.empty_action", action)])
        } else {
            ("node.empty_hint_external", &[])
        };
        ui.vertical_centered(|ui| {
            let title = lang.tr_with("canvas.empty_title", &[("name", name)]);
            let font = egui::FontId::new(18.0, theme::title_font());
            let mut title = LayoutJob::simple(title, font, p.text, ui.available_width());
            // Un nom démesuré ne repousse pas les boutons hors de la carte.
            title.wrap.max_rows = 2;
            ui.label(title);
            ui.label(RichText::new(lang.tr(hint)).color(p.secondary_text));
            ui.add_space(10.0);
            for (i, (key, new)) in choices.iter().enumerate() {
                let (text, shortcut) = (lang.tr(key), new.shortcut());
                // Le premier choix est le plus probable : lui seul est en couleur.
                let button = if i == 0 {
                    let on_accent = |text| RichText::new(text).color(p.on_accent);
                    Button::new(on_accent(text))
                        .fill(p.accent)
                        .shortcut_text(on_accent(shortcut))
                } else {
                    Button::new(text).shortcut_text(shortcut)
                };
                if ui.add(button.min_size(vec2(190.0, 32.0))).clicked() {
                    events.extend(self.create_node(input, *new));
                }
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
                    ui.label(title.color(input.palette.secondary_text));
                }
            }
            let response = ui.add(button(input.lang.tr(new.name_key()), new.shortcut()));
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

/// Bouton d'un menu, avec sa touche s'il en a une.
fn button<'a>(text: &'a str, shortcut: &'a str) -> Button<'a> {
    let button = Button::new(text);
    if shortcut.is_empty() {
        button
    } else {
        button.shortcut_text(shortcut)
    }
}

/// Menu en cours d'affichage, et le choix qu'on y a fait.
struct MenuEntries<'a, 'b> {
    ui: &'a mut egui::Ui,
    input: &'a CanvasInput<'b>,
    choice: Option<MenuChoice>,
}

impl MenuEntries<'_, '_> {
    fn entry(&mut self, key: &'static str, shortcut: &str, choice: impl FnOnce() -> MenuChoice) {
        self.button(self.input.lang.tr(key).to_owned(), shortcut, choice);
    }

    fn button(&mut self, text: String, shortcut: &str, choice: impl FnOnce() -> MenuChoice) {
        if self.ui.add(button(&text, shortcut)).clicked() {
            self.choice = Some(choice());
        }
    }

    fn system(&mut self, id: SystemId, scene: &Scene) {
        let project = self.input.project;
        let kind = project.system(id).map_or(SystemKind::Standard, |s| s.kind);
        let enter = self.input.lang.tr("canvas.key_enter");
        if kind == SystemKind::Reference {
            let go = || MenuChoice::Events(vec![CanvasEvent::OpenReferenceTarget(id)]);
            self.entry("node.menu_go_to_target", enter, go);
        } else if !kind.is_leaf() {
            let open = || MenuChoice::Events(vec![CanvasEvent::OpenSystem(id)]);
            self.entry("canvas.menu_open", enter, open);
        }
        let rename = || MenuChoice::Events(vec![CanvasEvent::Rename(EntityId::System(id))]);
        self.entry("canvas.menu_rename", "F2", rename);
        let references = project.references_to(id).len();
        if references > 0 {
            let n = references.to_string();
            let text = self
                .input
                .lang
                .tr_with("node.menu_references", &[("n", &n)]);
            let show = || MenuChoice::Events(vec![CanvasEvent::ShowReferences(id)]);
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
        self.entry("canvas.menu_link_pick", "D", || MenuChoice::Link(id));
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
            self.choice = Some(MenuChoice::LinkTo(id, target));
        }
    }

    fn class(&mut self, id: ClassId) {
        let rename = || MenuChoice::Events(vec![CanvasEvent::Rename(EntityId::Class(id))]);
        self.entry("canvas.menu_rename", "F2", rename);
        self.ui.separator();
        let input = self.input;
        let attribute = || MenuChoice::Events(add_attribute(input, id));
        self.entry("canvas.menu_add_attribute", "", attribute);
        // Une structure ou une énumération n'a pas de méthodes.
        let kind = input.project.class(id).map(|c| c.kind);
        if kind.is_some_and(|kind| kind == ClassKind::Class || kind.is_contract()) {
            let method = || MenuChoice::Events(add_method(input, id));
            self.entry("canvas.menu_add_method", "", method);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_key_replaces_ctrl_on_mac_only() {
        assert_eq!(
            shortcut_text_for_os(OperatingSystem::Mac, "Ctrl+Maj+Z"),
            "Cmd+Maj+Z"
        );
        for os in [OperatingSystem::Windows, OperatingSystem::Nix] {
            assert_eq!(shortcut_text_for_os(os, "Ctrl+Maj+Z"), "Ctrl+Maj+Z");
        }
    }
}
