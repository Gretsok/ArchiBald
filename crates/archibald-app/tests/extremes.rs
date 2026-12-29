//! Projets hors norme : vides, aux textes démesurés, très profonds ou très larges. L'application
//! reste debout, à sa taille, et utilisable.

mod common;

use archibald_app::action::{Action, PickerPurpose};
use archibald_canvas::Selection;
use archibald_core::*;
use common::{App, Options};

const AT: Position = Position::new(0.0, 0.0);

/// Un mot sans espace, un texte de droite à gauche, des emojis, des sauts de ligne, rien.
fn wild_texts() -> Vec<String> {
    vec![
        "Démesurément".repeat(800),
        "un mot après l'autre ".repeat(500),
        "نظام الطلبات والمدفوعات".repeat(20),
        "👩‍👩‍👧‍👦🧪".repeat(60),
        "ligne\nsuivante\n\n\tretrait\u{0}\u{7}\u{202e}envers".into(),
        "   ".into(),
        String::new(),
    ]
}

struct Built {
    entities: Vec<Entity>,
    root: SystemId,
}

impl Built {
    fn new(name: &str) -> Self {
        let root = System::new(None, name, AT);
        Self {
            root: root.id,
            entities: vec![root.into()],
        }
    }

    fn add<T: Into<Entity>>(&mut self, entity: T) {
        self.entities.push(entity.into());
    }

    fn project(self) -> Project {
        Project::from_entities(self.entities).unwrap()
    }
}

/// Chaque texte démesuré partout où l'on peut en écrire un.
fn wild() -> (Project, Vec<SystemId>, Vec<ClassId>) {
    let texts = wild_texts();
    let mut b = Built::new(&texts[0]);
    let (mut systems, mut classes) = (Vec::new(), Vec::new());
    for (i, text) in texts.iter().enumerate() {
        let at = Position::new(i as f32 * 320.0, 0.0);
        let mut system = System::new(Some(b.root), text.clone(), at);
        system.description = text.clone();
        system.comment = text.clone();
        let below = Position::new(at.x, 300.0);
        let mut class = Class::new(b.root, text.clone(), below);
        class.description = text.clone();
        b.add(MetadataField {
            id: MetadataFieldId::new(),
            owner: b.root,
            name: text.clone(),
            description: text.clone(),
            kind: MetadataKind::FreeText,
            required: true,
            scope: MetadataScope::Descendants,
            order: i as i32,
        });
        b.add(Attribute {
            id: AttributeId::new(),
            class: class.id,
            name: text.clone(),
            description: text.clone(),
            spec: TypeSpec::default(),
            order: 0,
            comment: text.clone(),
        });
        if let Some(previous) = systems.last() {
            b.add(Dependency {
                id: DependencyId::new(),
                from: *previous,
                to: system.id,
                description: text.clone(),
                linked: Vec::new(),
            });
        }
        systems.push(system.id);
        classes.push(class.id);
        b.add(system);
        b.add(class);
    }
    (b.project(), systems, classes)
}

fn window_is_not_stretched(app: &App, size: [f32; 2]) {
    let seen = app.harness.ctx.content_rect();
    assert_eq!([seen.width(), seen.height()], size);
}

#[test]
fn wild_texts_are_shown_everywhere() {
    let size = [900.0, 640.0];
    let options = Options {
        size,
        foreign_scripts: true,
        ..Options::default()
    };
    let (project, systems, classes) = wild();
    let root = project.root();
    let mut app = App::open(options, project);
    app.perform_and_wait(Action::FitGraph);
    for id in &systems {
        app.perform_and_wait(Action::Reveal(EntityId::System(*id)));
        window_is_not_stretched(&app, size);
    }
    for id in &classes {
        app.perform_and_wait(Action::Reveal(EntityId::Class(*id)));
        window_is_not_stretched(&app, size);
    }
    app.perform_and_wait(Action::Select(root, Selection::default()));
    app.perform_and_wait(Action::OpenGraph(systems[0]));
    for (name, action) in [
        ("recherche", Action::Pick(PickerPurpose::Search)),
        ("export", Action::ShowExport),
        ("historique", Action::ShowHistory),
        ("references", Action::ShowReferences(systems[0])),
    ] {
        app.perform_and_wait(action);
        window_is_not_stretched(&app, size);
        if name == "export" {
            app.wait_until("le texte à copier", |app| !app.is_disabled("Copier"));
        }
        app.key(egui::Key::Escape);
    }
}

#[test]
fn an_empty_project_answers_to_everything() {
    let mut app = App::open(Options::default(), Built::new("").project());
    for action in [
        Action::Undo,
        Action::Redo,
        Action::FitGraph,
        Action::Pick(PickerPurpose::Search),
        Action::ShowExport,
        Action::ShowHistory,
        Action::ShowBoundary,
        Action::ShowModels,
    ] {
        app.perform_and_wait(action);
        app.key(egui::Key::Escape);
    }
    app.perform_and_wait(Action::NewSystem);
    assert_eq!(app.project().systems().count(), 2);
}

#[test]
fn the_deepest_graph_can_be_reached_and_left() {
    let mut b = Built::new("Profond");
    let mut parent = b.root;
    for level in 1..MAX_DEPTH {
        let system = System::new(Some(parent), format!("Niveau numéro {level}"), AT);
        parent = system.id;
        b.add(system);
    }
    let project = b.project();
    assert_eq!(project.ancestors_or_self(parent).count(), MAX_DEPTH);
    let mut app = App::open(Options::default(), project);
    app.perform_and_wait(Action::OpenGraph(parent));
    // Un niveau de plus est refusé, sans rien casser.
    app.perform_and_wait(Action::NewSystem);
    assert_eq!(app.project().systems().count(), MAX_DEPTH);
    app.perform_and_wait(Action::OpenGraph(app.project().root()));
    assert!(app.has("Niveau numéro 1"));
}

#[test]
fn a_class_with_two_thousand_attributes_is_edited() {
    let mut b = Built::new("Large");
    let class = Class::new(b.root, "Table", AT);
    let id = class.id;
    b.add(class);
    for i in 0..2000 {
        b.add(Attribute {
            id: AttributeId::new(),
            class: id,
            name: format!("colonne_{i}"),
            description: String::new(),
            spec: TypeSpec::default(),
            order: i,
            comment: String::new(),
        });
    }
    let mut app = App::open(Options::default(), b.project());
    app.perform_and_wait(Action::Reveal(EntityId::Class(id)));
    assert!(app.has("colonne_0"));
}
