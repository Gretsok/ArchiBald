//! Interactions du graphe à la souris, au clavier et par un lecteur d'écran.

mod common;

use archibald_canvas::{CanvasEvent, DraggedNodes, WheelMode};
use archibald_core::*;
use common::{Host, Shop, TestApp, harness};
use egui::{
    DragAndDrop, Event, Key, Modifiers, OutputCommand, PointerButton, Pos2, Theme, pos2, vec2,
};
use egui_kittest::kittest::{NodeT, Queryable};

/// Trois systèmes en ligne et une classe dessous ; A dépend de B.
struct Small {
    h: TestApp,
    root: SystemId,
    a: SystemId,
    b: SystemId,
    c: SystemId,
    class: ClassId,
    link: DependencyId,
}

const SIZE: (f32, f32) = (1000.0, 640.0);

fn small(neighbours: bool) -> Small {
    let mut s = Shop::empty("Racine");
    let root = s.root;
    let a = s.system(root, "A", "", (0.0, 0.0));
    let b = s.system(root, "B", "", (320.0, 0.0));
    let c = s.system(root, "C", "", (640.0, 0.0));
    s.system(a, "Interne", "", (0.0, 0.0));
    let class = s.class(root, "Classe", (0.0, 240.0), false);
    s.attribute(
        class,
        "champ",
        TypeRef::External("u8".into()),
        Passing::Copy,
    );
    let link = s.link(a, b, "");
    let mut host = Host::new(s.project());
    host.neighbours = neighbours;
    let mut h = harness(host, SIZE, Theme::Light);
    h.run();
    Small {
        h,
        root,
        a,
        b,
        c,
        class,
        link,
    }
}

impl Small {
    /// Milieu d'un nœud à l'écran, lu dans l'arbre d'accessibilité.
    fn at(&self, name: &str) -> Pos2 {
        self.h.get_by_label_contains(name).rect().center()
    }

    fn click(&mut self, at: Pos2, modifiers: Modifiers) {
        self.press(at, PointerButton::Primary, modifiers);
        self.h.run();
    }

    fn press(&mut self, at: Pos2, button: PointerButton, modifiers: Modifiers) {
        self.h.hover_at(at);
        self.h.run();
        for pressed in [true, false] {
            self.h.event_modifiers(
                Event::PointerButton {
                    pos: at,
                    button,
                    pressed,
                    modifiers,
                },
                modifiers,
            );
        }
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.h.hover_at(from);
        self.h.run();
        self.h.drag_at(from);
        self.h.run();
        for i in 1..=4 {
            self.h.hover_at(from + (to - from) * (i as f32 / 4.0));
            self.h.run();
        }
    }

    fn key(&mut self, key: Key) {
        self.h.key_press(key);
        self.h.run();
    }

    fn keys(&mut self, modifiers: Modifiers, key: Key) {
        self.h.key_press_modifiers(modifiers, key);
        self.h.run();
    }

    fn nodes(&self) -> Vec<NodeId> {
        let nodes = &self.h.state().canvas.selection.nodes;
        nodes.iter().copied().collect()
    }

    fn select(&mut self, system: SystemId) {
        let selection = &mut self.h.state_mut().canvas.selection;
        selection.dependency = None;
        selection.nodes = [NodeId::System(system)].into();
        self.h.state_mut().canvas.request_focus();
        self.h.run();
    }

    fn events(&mut self) -> Vec<CanvasEvent> {
        self.h.state_mut().take()
    }

    /// Envoie un événement du presse-papiers ; rend le texte copié pendant l'image qui le traite.
    fn clipboard(&mut self, event: Event) -> Option<String> {
        self.h.event(event);
        self.h.step();
        let copied = self.copied();
        self.h.run();
        copied
    }

    fn copied(&self) -> Option<String> {
        let commands = &self.h.output().platform_output.commands;
        commands.iter().find_map(|c| match c {
            OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
    }

    fn project(&self) -> &Project {
        &self.h.state().project
    }

    fn label(&self, name: &str) -> String {
        let node = self.h.get_by_label_contains(name).accesskit_node();
        node.label().unwrap_or_default()
    }
}

const A: &str = "Système A";
const B: &str = "Système B";
const C: &str = "Système C";

#[test]
fn clicking_selects_and_modifiers_add_or_remove() {
    let mut t = small(false);
    t.click(t.at(A), Modifiers::NONE);
    assert_eq!(t.nodes(), [NodeId::System(t.a)]);
    t.click(t.at(B), Modifiers::SHIFT);
    assert_eq!(t.nodes().len(), 2);
    t.click(t.at(A), Modifiers::COMMAND);
    assert_eq!(t.nodes(), [NodeId::System(t.b)]);
    t.click(pos2(950.0, 600.0), Modifiers::NONE);
    assert!(t.nodes().is_empty());
    assert!(t.events().is_empty());
}

#[test]
fn double_click_opens_a_system_and_creates_on_the_background() {
    let mut t = small(false);
    let at = t.at(A);
    t.press(at, PointerButton::Primary, Modifiers::NONE);
    t.press(at, PointerButton::Primary, Modifiers::NONE);
    t.h.run();
    assert_eq!(t.events(), [CanvasEvent::OpenSystem(t.a)]);

    let mut t = small(false);
    let at = pos2(700.0, 500.0);
    t.press(at, PointerButton::Primary, Modifiers::NONE);
    t.press(at, PointerButton::Primary, Modifiers::NONE);
    t.h.run();
    let events = t.events();
    let [
        CanvasEvent::Execute(Command::Create(Entity::System(new))),
        CanvasEvent::Rename(_),
    ] = &events[..]
    else {
        panic!("{events:?}");
    };
    assert_eq!(new.name, "Nouveau système");
    assert_eq!(t.nodes(), [NodeId::System(new.id)]);
    let shown = t.at("Nouveau système");
    assert!(shown.distance(at) < 30.0, "{shown:?}");
}

#[test]
fn dragging_moves_the_whole_selection_in_one_command() {
    let mut t = small(false);
    t.click(t.at(A), Modifiers::NONE);
    t.click(t.at(B), Modifiers::SHIFT);
    let from = t.at(B);
    t.drag(from, from + vec2(0.0, 101.0));
    assert!(t.events().is_empty(), "rien avant le relâchement");
    let previewed = t.at(A);
    t.h.drop_at(from + vec2(0.0, 101.0));
    t.h.run();
    let events = t.events();
    let [CanvasEvent::Execute(Command::MoveNodes(moves))] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(moves.len(), 2);
    for (id, position) in moves {
        assert!(
            position.y > 90.0 && position.y % 8.0 == 0.0,
            "{id:?} {position:?}"
        );
    }
    assert_eq!(t.at(A), previewed, "pas de saut au relâchement");
}

#[test]
fn escape_cancels_a_drag() {
    let mut t = small(false);
    let from = t.at(A);
    t.drag(from, from + vec2(0.0, 80.0));
    t.key(Key::Escape);
    assert_eq!(t.at(A), from);
    t.h.drop_at(from + vec2(0.0, 80.0));
    t.h.run();
    assert!(t.events().is_empty());
}

#[test]
fn dragging_the_background_selects_what_it_touches() {
    let mut t = small(false);
    let (a, b) = (t.at(A), t.at(B));
    let to = pos2(b.x, a.y);
    t.drag(a - vec2(130.0, 70.0), to);
    t.h.drop_at(to);
    t.h.run();
    assert_eq!(t.nodes().len(), 2);
}

#[test]
fn middle_button_pans() {
    let mut t = small(false);
    let before = t.at(A);
    let from = pos2(800.0, 500.0);
    t.h.hover_at(from);
    t.h.run();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Middle,
        pressed,
        modifiers: Modifiers::NONE,
    };
    t.h.event(button(from, true));
    t.h.run();
    t.h.hover_at(from + vec2(40.0, -30.0));
    t.h.run();
    t.h.event(button(from + vec2(40.0, -30.0), false));
    t.h.run();
    assert!((t.at(A) - before - vec2(40.0, -30.0)).length() < 1.0);
    assert!(t.events().is_empty() && t.nodes().is_empty());
}

#[test]
fn the_wheel_zooms_around_the_pointer() {
    let mut t = small(false);
    let at = t.at(A);
    t.h.hover_at(at);
    t.h.run();
    t.h.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, -2.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    // Le défilement est adouci sur quelques images.
    t.h.run_steps(30);
    assert!(t.h.state().canvas.zoom(t.root) < 0.9);
    assert!(t.at(A).distance(at) < 1.5);
}

/// Un défilement de la molette (ou d'un pavé tactile) au-dessus du nœud A.
fn scroll(t: &mut Small, unit: egui::MouseWheelUnit, source: egui::MouseWheelSource) {
    let at = t.at(A);
    t.h.hover_at(at);
    t.h.run();
    let delta = match unit {
        egui::MouseWheelUnit::Line => vec2(0.0, -2.0),
        _ => vec2(0.0, -60.0),
    };
    t.h.event(Event::MouseWheel {
        unit,
        delta,
        phase: egui::TouchPhase::Move,
        source,
        modifiers: Modifiers::NONE,
    });
    t.h.run_steps(30);
}

/// Sur macOS, une souris à défilement fluide (Magic Mouse, souris Logitech) est vue comme un pavé
/// tactile : en automatique elle déplace le graphe. Réglée sur « zoomer », elle zoome.
#[test]
fn a_smooth_mouse_zooms_when_the_wheel_is_set_to_zoom() {
    let mut t = small(false);
    let (at, zoom) = (t.at(A), t.h.state().canvas.zoom(t.root));
    scroll(
        &mut t,
        egui::MouseWheelUnit::Point,
        egui::MouseWheelSource::Trackpad,
    );
    assert_eq!(t.h.state().canvas.zoom(t.root), zoom, "automatic: it pans");
    assert!(t.at(A).distance(at) > 10.0, "automatic: it pans");

    let mut t = small(false);
    t.h.state_mut().wheel = WheelMode::Zoom;
    t.h.run();
    let (at, zoom) = (t.at(A), t.h.state().canvas.zoom(t.root));
    scroll(
        &mut t,
        egui::MouseWheelUnit::Point,
        egui::MouseWheelSource::Trackpad,
    );
    assert!(t.h.state().canvas.zoom(t.root) < zoom * 0.99);
    assert!(t.at(A).distance(at) < 1.5, "zooms around the pointer");
}

/// Réglée sur « déplacer », même une vraie molette déplace le graphe.
#[test]
fn the_wheel_can_be_set_to_pan() {
    let mut t = small(false);
    t.h.state_mut().wheel = WheelMode::Pan;
    t.h.run();
    let (at, zoom) = (t.at(A), t.h.state().canvas.zoom(t.root));
    scroll(
        &mut t,
        egui::MouseWheelUnit::Line,
        egui::MouseWheelSource::Wheel,
    );
    assert_eq!(t.h.state().canvas.zoom(t.root), zoom);
    assert!(t.at(A).distance(at) > 10.0);
}

#[test]
fn dragging_a_handle_creates_a_dependency() {
    let mut t = small(false);
    let b = t.h.get_by_label_contains(B).rect();
    t.h.hover_at(b.center());
    t.h.run();
    let handle = b.right_center() + vec2(14.0, 0.0);
    t.drag(handle, t.at(C));
    assert!(t.h.query_by_label_contains("Relâchez").is_some());
    t.h.drop_at(t.at(C));
    t.h.run();
    let events = t.events();
    let [CanvasEvent::Execute(Command::Create(Entity::Dependency(d)))] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!((d.from, d.to), (t.b, t.c));
    assert_eq!(t.h.state().canvas.selection.dependency, Some(d.id));

    // Vers une cible refusée, puis annulé.
    t.h.hover_at(b.center());
    t.h.run();
    t.drag(b.center_bottom() + vec2(0.0, 14.0), t.at("Classe"));
    assert!(t.h.query_by_label_contains("Seuls les systèmes").is_some());
    t.h.drop_at(t.at("Classe"));
    t.h.run();
    assert!(t.events().is_empty());
}

#[test]
fn clicking_an_arrow_selects_it_and_delete_removes_it() {
    let mut t = small(false);
    let at = t.at("Dépendance de A vers B");
    t.click(at, Modifiers::NONE);
    assert_eq!(t.h.state().canvas.selection.dependency, Some(t.link));
    t.key(Key::Delete);
    let delete = Command::Delete(vec![EntityId::Dependency(t.link)]);
    assert_eq!(t.events(), [CanvasEvent::Execute(delete)]);
    assert_eq!(t.h.state().canvas.selection.dependency, None);
    assert!(t.h.query_by_label_contains("Dépendance de A").is_none());
}

#[test]
fn arrows_walk_between_nodes_and_enter_opens() {
    let mut t = small(false);
    t.select(t.a);
    t.key(Key::ArrowRight);
    assert_eq!(t.nodes(), [NodeId::System(t.b)]);
    t.key(Key::ArrowRight);
    assert_eq!(t.nodes(), [NodeId::System(t.c)]);
    t.key(Key::ArrowRight);
    assert_eq!(t.nodes(), [NodeId::System(t.c)], "personne plus à droite");
    t.keys(Modifiers::SHIFT, Key::ArrowLeft);
    assert_eq!(t.nodes().len(), 2);
    t.select(t.a);
    t.key(Key::ArrowDown);
    assert_eq!(t.nodes(), [NodeId::Class(t.class)]);
    t.key(Key::ArrowUp);
    t.key(Key::Enter);
    assert_eq!(t.events(), [CanvasEvent::OpenSystem(t.a)]);
    assert!(t.nodes().is_empty(), "rien de l'ancien graphe");
    t.key(Key::Backspace);
    assert_eq!(t.events(), [CanvasEvent::OpenParent]);
    // On retrouve le système d'où l'on vient.
    t.key(Key::ArrowRight);
    assert_eq!(t.nodes(), [NodeId::System(t.b)]);
}

#[test]
fn editing_keys() {
    let mut t = small(false);
    t.select(t.a);
    t.keys(Modifiers::COMMAND, Key::ArrowDown);
    let moved = Command::MoveNodes(vec![(NodeId::System(t.a), Position::new(0.0, 8.0))]);
    assert_eq!(t.events(), [CanvasEvent::Execute(moved)]);
    t.key(Key::F2);
    assert_eq!(t.events(), [CanvasEvent::Rename(EntityId::System(t.a))]);
    t.keys(Modifiers::COMMAND, Key::A);
    assert_eq!(t.nodes().len(), 4);
    t.key(Key::Escape);
    assert!(t.nodes().is_empty());
    t.key(Key::S);
    t.key(Key::C);
    let created = t.events();
    assert_eq!(created.len(), 4, "{created:?}");
    t.key(Key::Delete);
    assert_eq!(t.events().len(), 1);
    assert!(
        t.nodes().is_empty(),
        "la sélection oublie l'élément supprimé"
    );
}

#[test]
fn zoom_keys() {
    let mut t = small(false);
    t.select(t.a);
    let fitted = t.h.state().canvas.zoom(t.root);
    t.key(Key::Minus);
    assert!(t.h.state().canvas.zoom(t.root) < fitted);
    for _ in 0..20 {
        t.key(Key::Plus);
    }
    assert_eq!(t.h.state().canvas.zoom(t.root), 3.0);
    t.key(Key::Num0);
    assert_eq!(t.h.state().canvas.zoom(t.root), 1.0);
    t.key(Key::F);
    assert_eq!(t.h.state().canvas.zoom(t.root), fitted);
}

#[test]
fn linking_with_the_keyboard() {
    let mut t = small(false);
    t.select(t.b);
    t.key(Key::D);
    // A et C sont à la même distance : on va jusqu'à C dans tous les cas.
    t.key(Key::ArrowRight);
    t.key(Key::ArrowRight);
    t.key(Key::Enter);
    let events = t.events();
    let [CanvasEvent::Execute(Command::Create(Entity::Dependency(d)))] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!((d.from, d.to), (t.b, t.c));

    t.select(t.a);
    t.key(Key::D);
    t.key(Key::ArrowLeft);
    // B est déjà relié : la raison est donnée et rien n'est créé.
    assert!(t.h.query_by_label_contains("existe déjà").is_some());
    t.key(Key::Enter);
    t.key(Key::Escape);
    assert!(t.events().is_empty());
    assert_eq!(t.nodes(), [NodeId::System(t.a)]);
}

#[test]
fn dependencies_are_reachable_with_the_keyboard() {
    let mut t = small(false);
    t.select(t.a);
    t.key(Key::L);
    assert_eq!(t.h.state().canvas.selection.dependency, Some(t.link));
    t.key(Key::ArrowRight);
    assert_eq!(t.nodes(), [NodeId::System(t.b)]);
}

/// Ordre de tabulation de l'hôte : champ, bouton, graphe.
#[test]
fn tab_enters_and_leaves_the_graph() {
    let mut t = small(true);
    t.h.get_by_label("Après").focus();
    t.h.run();
    t.key(Key::Tab);
    assert_eq!(
        t.nodes(),
        [NodeId::System(t.a)],
        "le premier nœud est annoncé"
    );
    assert!(t.h.get_by_label_contains(A).accesskit_node().is_focused());
    t.key(Key::ArrowRight);
    assert!(t.h.get_by_label_contains(B).accesskit_node().is_focused());
    t.key(Key::Tab);
    assert!(t.h.get_by_label("Champ").accesskit_node().is_focused());
    t.keys(Modifiers::SHIFT, Key::Tab);
    assert!(t.h.get_by_label_contains(B).accesskit_node().is_focused());
    t.keys(Modifiers::SHIFT, Key::Tab);
    assert!(t.h.get_by_label("Après").accesskit_node().is_focused());
}

#[test]
fn typing_elsewhere_never_reaches_the_graph() {
    let mut t = small(true);
    t.click(t.at(A), Modifiers::NONE);
    t.h.get_by_label("Champ").click();
    t.h.run();
    t.h.get_by_label("Champ").type_text("sc");
    t.key(Key::S);
    t.key(Key::Delete);
    assert!(t.events().is_empty());
    assert_eq!(t.h.state().typed, "sc");
}

#[test]
fn a_shortcut_letter_is_not_typed_in_the_next_field() {
    let mut t = small(true);
    t.select(t.a);
    t.h.event(Event::Key {
        key: Key::S,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    t.h.event(Event::Text("s".into()));
    t.h.run();
    assert_eq!(t.events().len(), 2);
    assert_eq!(t.h.state().typed, "");
}

#[test]
fn context_menus_by_mouse() {
    let mut t = small(false);
    t.press(t.at(A), PointerButton::Secondary, Modifiers::NONE);
    t.h.run();
    assert_eq!(t.nodes(), [NodeId::System(t.a)]);
    t.h.get_by_label_contains("Renommer").click();
    t.h.run();
    assert_eq!(t.events(), [CanvasEvent::Rename(EntityId::System(t.a))]);
    assert!(t.h.query_by_label_contains("Renommer").is_none());

    t.press(t.at("Classe"), PointerButton::Secondary, Modifiers::NONE);
    t.h.run();
    t.h.get_by_label_contains("Ajouter un attribut").click();
    t.h.run();
    let events = t.events();
    assert!(
        matches!(&events[..], [
            CanvasEvent::Execute(Command::Create(Entity::Attribute(a))),
            CanvasEvent::Rename(_)
        ] if a.class == t.class),
        "{events:?}"
    );

    t.press(
        t.at("Dépendance de A"),
        PointerButton::Secondary,
        Modifiers::NONE,
    );
    t.h.run();
    t.h.get_by_label_contains("Inverser").click();
    t.h.run();
    let events = t.events();
    assert!(
        matches!(&events[..], [CanvasEvent::Execute(Command::Update(Entity::Dependency(d)))]
            if d.from == t.b && d.to == t.a),
        "{events:?}"
    );

    t.press(
        pos2(950.0, 600.0),
        PointerButton::Secondary,
        Modifiers::NONE,
    );
    t.h.run();
    t.h.get_by_label_contains("Nouvelle classe ici").click();
    t.h.run();
    assert_eq!(t.events().len(), 2);
}

#[test]
fn linking_from_the_menu_list() {
    let mut t = small(false);
    t.press(t.at(A), PointerButton::Secondary, Modifiers::NONE);
    t.h.run();
    t.h.get_by_label_contains("Relier à").click();
    t.h.run();
    t.h.get_by_label("C").click();
    t.h.run();
    let events = t.events();
    let [CanvasEvent::Execute(Command::Create(Entity::Dependency(d)))] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!((d.from, d.to), (t.a, t.c));
}

#[test]
fn context_menu_by_keyboard() {
    let mut t = small(false);
    t.select(t.a);
    t.keys(Modifiers::SHIFT, Key::F10);
    assert!(
        t.h.get_by_label_contains("Ouvrir")
            .accesskit_node()
            .is_focused()
    );
    t.key(Key::ArrowDown);
    t.key(Key::Enter);
    assert_eq!(t.events(), [CanvasEvent::Rename(EntityId::System(t.a))]);

    t.select(t.a);
    t.keys(Modifiers::SHIFT, Key::F10);
    assert!(t.h.query_by_label_contains("Ouvrir").is_some());
    t.key(Key::Escape);
    assert!(t.h.query_by_label_contains("Ouvrir").is_none());
    assert_eq!(t.nodes(), [NodeId::System(t.a)]);
    t.key(Key::ArrowRight);
    assert_eq!(
        t.nodes(),
        [NodeId::System(t.b)],
        "le graphe reprend le focus"
    );
}

#[test]
fn a_screen_reader_can_name_select_and_focus() {
    let mut t = small(false);
    let label = t.h.get_by_label_contains(A).accesskit_node().label();
    assert_eq!(
        label.as_deref(),
        Some("Système A, 1 sous-système, dépend de B")
    );
    let label = t.h.get_by_label_contains("Classe").accesskit_node().label();
    let expected = "Classe Classe, 1 attribut (liste non exhaustive), \
                    0 méthode (liste non exhaustive)";
    assert_eq!(label.as_deref(), Some(expected));

    t.h.get_by_label_contains(B).click_accesskit();
    t.h.run();
    assert_eq!(t.nodes(), [NodeId::System(t.b)]);
    let node = t.h.get_by_label_contains(B);
    assert_eq!(node.accesskit_node().is_selected(), Some(true));
    assert!(node.accesskit_node().is_focused());
    t.h.get_by_label_contains(C).focus();
    t.h.run();
    assert!(t.h.get_by_label_contains(C).accesskit_node().is_focused());
    t.h.get_by_label_contains("Dépendance de A")
        .click_accesskit();
    t.h.run();
    assert_eq!(t.h.state().canvas.selection.dependency, Some(t.link));
}

#[test]
fn the_selection_forgets_what_disappears() {
    let mut t = small(false);
    t.keys(Modifiers::NONE, Key::Tab);
    t.keys(Modifiers::COMMAND, Key::A);
    assert_eq!(t.nodes().len(), 4);
    let b = t.h.state().project.system(t.b).cloned().expect("exists");
    let gone = ChangeSet(vec![Change::deleted(b)]);
    t.h.state_mut().project.apply(&gone);
    t.h.run();
    assert_eq!(t.nodes().len(), 3);
    t.h.state_mut().graph = t.c;
    t.h.run();
    assert!(t.nodes().is_empty());
}

#[test]
fn an_empty_graph_offers_to_start() {
    let host = Host::new(Shop::empty("Racine").project());
    let mut h = harness(host, SIZE, Theme::Light);
    h.run();
    h.get_by_label_contains("Nouveau système").click();
    h.run();
    assert_eq!(h.state_mut().take().len(), 2);
    assert!(h.query_by_label_contains("encore vide").is_none());
}

#[test]
fn nothing_is_repainted_while_nothing_moves() {
    let mut t = small(false);
    t.click(t.at(A), Modifiers::NONE);
    t.h.run();
    // Le délai de l'infobulle est déjà passé ou ne demande qu'une image, pas un redessin continu.
    for _ in 0..40 {
        t.h.step();
    }
    let output = t.h.output().viewport_output.values().next();
    let delay = output.map(|v| v.repaint_delay).unwrap_or_default();
    assert!(delay > std::time::Duration::from_secs(60), "{delay:?}");
}

/// Créer, relier, parcourir, inverser, supprimer : toute une séance sans souris.
#[test]
fn a_whole_session_with_the_keyboard_only() {
    let mut host = Host::new(Shop::empty("Racine").project());
    host.canvas.request_focus();
    let mut h = harness(host, SIZE, Theme::Light);
    h.run();
    let press = |h: &mut TestApp, key| {
        h.key_press(key);
        h.run();
    };
    press(&mut h, Key::S);
    press(&mut h, Key::S);
    let root = h.state().graph;
    assert_eq!(h.state().project.child_systems(root).count(), 2);
    // Relier le second au premier, seule cible possible.
    press(&mut h, Key::D);
    press(&mut h, Key::Enter);
    let link = |h: &TestApp| {
        let all: Vec<_> = h.state().project.dependencies().cloned().collect();
        assert!(all.len() <= 1, "{all:?}");
        all.first().map(|d| (d.from, d.to))
    };
    let (from, to) = link(&h).expect("la dépendance est créée");
    // Inverser, depuis le menu, par le vrai `Workspace`.
    press(&mut h, Key::L);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    h.run();
    h.get_by_label_contains("Inverser").focus();
    h.run();
    press(&mut h, Key::Enter);
    assert_eq!(link(&h), Some((to, from)));
    press(&mut h, Key::Escape);
    h.state_mut().canvas.request_focus();
    h.run();
    press(&mut h, Key::L);
    press(&mut h, Key::Delete);
    assert_eq!(link(&h), None);
}

#[test]
fn the_opposite_arrow_comes_back() {
    let mut t = small(false);
    t.select(t.c);
    t.key(Key::ArrowDown);
    let below = t.nodes();
    t.key(Key::ArrowUp);
    assert_eq!(t.nodes(), [NodeId::System(t.c)], "depuis {below:?}");
}

#[test]
fn stacked_nodes_are_all_reachable() {
    let mut s = Shop::empty("Pile");
    let ids = ["X", "Y", "Z"].map(|name| s.system(s.root, name, "", (0.0, 0.0)));
    let mut host = Host::new(s.project());
    host.canvas.request_focus();
    let mut h = harness(host, SIZE, Theme::Light);
    h.run();
    let mut seen = std::collections::BTreeSet::new();
    for key in [
        Key::ArrowRight,
        Key::ArrowRight,
        Key::ArrowLeft,
        Key::ArrowLeft,
    ] {
        seen.extend(h.state().canvas.selection.nodes.iter().copied());
        h.key_press(key);
        h.run();
    }
    seen.extend(h.state().canvas.selection.nodes.iter().copied());
    assert_eq!(seen.len(), ids.len());
}

/// La place laissée au graphe change avant qu'on y touche (un bandeau apparaît une image plus
/// tard, un résultat de fond arrive) : il est recadré comme s'il avait été ouvert à cette taille.
#[test]
fn an_untouched_graph_is_reframed_when_its_room_changes() {
    // Vue étroite : le graphe doit être réduit pour tenir, l'échelle dépend donc de la place.
    let narrow = |neighbours: bool| {
        let mut host = Host::new(small(false).h.state().project.clone());
        host.neighbours = neighbours;
        let mut h = harness(host, (420.0, 300.0), Theme::Light);
        h.run();
        h
    };
    let mut late = narrow(false);
    late.state_mut().neighbours = true;
    late.run();
    let fresh = narrow(true);
    let at = |h: &TestApp| h.get_by_label_contains(B).rect();
    let (moved, expected) = (at(&late), at(&fresh));
    assert!(
        moved.min.distance(expected.min) < 0.5 && moved.max.distance(expected.max) < 0.5,
        "{moved:?} au lieu de {expected:?}"
    );
}

/// Une vue que l'utilisateur a réglée ne bouge plus d'elle-même quand la place change.
#[test]
fn a_view_set_by_the_user_stays_put_when_its_room_changes() {
    let mut t = small(false);
    let root = t.root;
    t.h.state_mut().canvas.set_zoom(root, 0.37);
    t.h.run();
    t.h.state_mut().neighbours = true;
    t.h.run();
    let zoom = t.h.state().canvas.zoom(root);
    assert!((zoom - 0.37).abs() < 1e-3, "{zoom}");
}

// --- Copier, couper, coller, déposer dans un autre système ---

#[test]
fn copy_and_paste_a_system_with_everything_inside() {
    let mut t = small(false);
    t.select(t.a);
    let text = t.clipboard(Event::Copy).expect("texte copié");
    let fragment = Fragment::from_text(&text).expect("fragment");
    assert_eq!(fragment.nodes, [NodeId::System(t.a)]);
    assert!(t.events().is_empty(), "copier ne change rien");

    let pointer = pos2(520.0, 420.0);
    t.h.hover_at(pointer);
    t.h.run();
    t.clipboard(Event::Paste(text));
    let events = t.events();
    assert!(
        matches!(&events[..], [CanvasEvent::Execute(Command::Batch(_))]),
        "{events:?}"
    );
    let root = t.root;
    let copy = (t.project().child_systems(root))
        .find(|s| s.name == "A 2")
        .expect("copie de A")
        .clone();
    assert_eq!(
        t.project().child_systems(copy.id).count(),
        1,
        "avec Interne"
    );
    assert_eq!(t.nodes(), [NodeId::System(copy.id)], "la copie est choisie");
    let shown = t.at("Système A 2");
    assert!(
        shown.x > pointer.x && shown.distance(pointer) < 200.0,
        "{shown:?}"
    );
}

#[test]
fn a_foreign_text_pastes_nothing() {
    let mut t = small(false);
    t.select(t.a);
    t.clipboard(Event::Paste("Bonjour".into()));
    assert!(t.events().is_empty());
}

#[test]
fn cut_nodes_wait_then_move_where_they_are_pasted() {
    let mut t = small(false);
    t.click(t.at("Classe"), Modifiers::NONE);
    let text = t.clipboard(Event::Cut).expect("texte copié");
    assert!(Fragment::from_text(&text).is_some_and(|f| f.cut));
    assert!(t.events().is_empty(), "couper ne supprime rien");
    assert!(t.label("Classe Classe").ends_with(", coupé"));
    let paste = archibald_canvas::shortcut_text_for_os(t.h.ctx.os(), "Ctrl+V");
    assert!(t.h.query_by_label_contains(&paste).is_some(), "l'invite");

    // Dans B, la classe arrive en personne : son identifiant ne change pas.
    t.select(t.b);
    t.key(Key::Enter);
    assert_eq!(t.h.state().graph, t.b);
    t.h.event(Event::Paste(text));
    t.h.step();
    t.h.step();
    let class = t.project().class(t.class).expect("toujours là").clone();
    assert_eq!(class.system, t.b);
    assert_eq!(t.nodes(), [NodeId::Class(t.class)]);
    // Le presse-papiers garde désormais une copie : un second collage duplique.
    let again = t.copied().and_then(|text| Fragment::from_text(&text));
    assert!(again.is_some_and(|f| !f.cut && f.nodes == [NodeId::Class(t.class)]));
    t.h.run();
    assert!(!t.label("Classe Classe").contains("coupé"));
}

#[test]
fn escape_cancels_a_cut() {
    let mut t = small(false);
    t.select(t.a);
    t.clipboard(Event::Cut);
    assert!(t.label(A).ends_with(", coupé"));
    // L'appui seul : le texte copié se lit à l'image qui le traite.
    t.h.event(Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    t.h.step();
    let kept = t.copied().and_then(|text| Fragment::from_text(&text));
    assert!(kept.is_some_and(|f| !f.cut));
    t.h.run();
    assert!(!t.label(A).contains("coupé"));
    assert_eq!(t.nodes(), [NodeId::System(t.a)], "la sélection reste");
}

#[test]
fn copy_cut_and_paste_from_the_menus() {
    let mut t = small(false);
    t.press(t.at(B), PointerButton::Secondary, Modifiers::NONE);
    t.h.run();
    t.h.get_by_label_contains("Copier").click();
    t.h.step();
    assert!(t.copied().is_some());
    t.h.run();
    let spot = pos2(900.0, 560.0);
    t.press(spot, PointerButton::Secondary, Modifiers::NONE);
    t.h.run();
    t.h.get_by_label_contains("Coller ici").click();
    t.h.run();
    let root = t.root;
    let copy = (t.project().child_systems(root)).find(|s| s.name == "B 2");
    assert!(copy.is_some(), "collé là où le menu s'est ouvert");
    assert!(t.at("Système B 2").distance(spot) < 200.0);

    t.press(t.at(C), PointerButton::Secondary, Modifiers::NONE);
    t.h.run();
    t.h.get_by_label_contains("Couper").click();
    t.h.run();
    assert!(t.label(C).ends_with(", coupé"));
}

#[test]
fn dropping_nodes_on_a_system_moves_them_inside() {
    let mut t = small(false);
    t.click(t.at("Classe"), Modifiers::NONE);
    t.click(t.at(C), Modifiers::SHIFT);
    let (from, to) = (t.at("Classe"), t.at(B));
    t.drag(from, to);
    assert!(
        t.h.query_by_label_contains("Déplacer 2 éléments dans « B »")
            .is_some(),
        "le système visé le dit"
    );
    t.h.drop_at(to);
    t.h.run();
    let events = t.events();
    assert!(
        matches!(&events[..], [CanvasEvent::Execute(Command::Batch(_))]),
        "{events:?}"
    );
    let p = t.project();
    assert_eq!(p.class(t.class).map(|c| c.system), Some(t.b));
    assert_eq!(p.system(t.c).and_then(|s| s.parent), Some(t.b));
    assert!(t.nodes().is_empty(), "partis du graphe");
}

#[test]
fn a_drag_offers_its_nodes_to_other_targets() {
    let mut t = small(false);
    let from = t.at(A);
    t.drag(from, from + vec2(0.0, -400.0));
    let offered = DragAndDrop::payload::<DraggedNodes>(&t.h.ctx);
    assert_eq!(
        offered.map(|d| d.0.clone()),
        Some(vec![NodeId::System(t.a)])
    );
    // Une autre cible (le fil d'Ariane) l'accepte : le graphe ne bouge pas le nœud.
    DragAndDrop::take_payload::<DraggedNodes>(&t.h.ctx);
    t.h.drop_at(from + vec2(0.0, -400.0));
    t.h.run();
    assert!(t.events().is_empty());
    assert_eq!(t.at(A), from);
}

#[test]
fn moving_into_a_system_places_nodes_beside_its_content() {
    let mut s = Shop::empty("Racine");
    let root = s.root;
    let target = s.system(root, "Cible", "", (0.0, 0.0));
    s.system(target, "Déjà là", "", (0.0, 0.0));
    s.class(target, "Aussi", (320.0, 64.0), false);
    let x = s.system(root, "X", "", (1000.0, 1000.0));
    let y = s.class(root, "Y", (1104.0, 1040.0), false);
    let empty = s.system(root, "Vide", "", (0.0, 400.0));
    let project = s.project();
    let nodes = [NodeId::System(x), NodeId::Class(y)];
    let mut ws = Workspace::new(project.clone());
    ws.execute(archibald_canvas::move_into_system_command(
        &project, &nodes, target,
    ))
    .expect("déplacement");
    let p = ws.project();
    let (px, py) = (
        p.system(x).expect("X").position,
        p.class(y).expect("Y").position,
    );
    assert!(px.x >= 320.0 + 200.0, "à droite du contenu : {px:?}");
    assert_eq!(px.y, 0.0, "à hauteur du contenu");
    assert_eq!((py.x - px.x, py.y - px.y), (104.0, 40.0), "écarts gardés");
    let mut ws = Workspace::new(project.clone());
    ws.execute(archibald_canvas::move_into_system_command(
        &project, &nodes, empty,
    ))
    .expect("déplacement");
    assert_eq!(
        ws.project().system(x).map(|s| s.position),
        Some(Position::new(0.0, 0.0))
    );
}
