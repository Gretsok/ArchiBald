use crate::fixture::*;
use crate::generator::{Ids, check_integrity, resolve, step};
use archibald_core::*;
use proptest::prelude::*;

/// P contient A, B et C ; C dépend de A.
///
/// A contient A1 et A2 ; A1 dépend de A2 (« interne ») et de B. La classe K (dans A1) a un
/// attribut, un paramètre et un retour du type L (dans A2). A définit F (transmis, énumération,
/// renseigné sur A1) et G (propre, renseigné sur A) ; P définit H (transmis, renseigné sur A).
struct World {
    f: Fixture,
    a: SystemId,
    a1: SystemId,
    a2: SystemId,
    b: SystemId,
    c: SystemId,
    k: ClassId,
    l: ClassId,
    h: MetadataFieldId,
}

fn world() -> World {
    let mut f = Fixture::new();
    let root = f.root;
    let a = f.system(root, "A");
    let b = f.system(root, "B");
    let c = f.system(root, "C");
    let a1 = f.system(a, "A1");
    let a2 = f.system(a, "A2");
    let l = f.class(a2, "L");
    let k = f.class(a1, "K");
    let mut internal = dependency(a1, a2);
    internal.description = "interne".into();
    f.create(internal);
    f.dependency(a1, b);
    f.dependency(c, a);
    f.attribute(k, "l", TypeRef::Class(l));
    let run = f.method(k, "run");
    f.parameter(run, "x", TypeRef::Class(l));
    f.returns(run, TypeRef::Class(l));
    let options = vec![option("Un"), option("Deux")];
    let second = options[1].id;
    let field = f.field(a, MetadataKind::Enumeration(options));
    f.run(Command::SetMetadata {
        system: a1,
        field,
        content: Some(MetadataContent::Option(second)),
    });
    let own = f.own_field(a, MetadataKind::FreeText);
    f.set(a, own, "propre");
    let h = f.field(root, MetadataKind::FreeText);
    f.set(a, h, "racine");
    World {
        f,
        a,
        a1,
        a2,
        b,
        c,
        k,
        l,
        h,
    }
}

impl World {
    fn project(&self) -> &Project {
        self.f.project()
    }

    /// Colle et exécute ; rend les nœuds collés.
    fn paste(&mut self, fragment: &Fragment, graph: SystemId, at: Position) -> PasteOutcome {
        let pasted = fragment
            .paste(self.project(), graph, at)
            .expect("quelque chose à coller");
        self.f.run(pasted.command.clone());
        pasted
    }

    fn system_named(&self, parent: SystemId, name: &str) -> &System {
        let mut found = self
            .project()
            .child_systems(parent)
            .filter(|s| s.name == name);
        let system = found.next().expect("système collé");
        assert!(found.next().is_none(), "un seul {name}");
        system
    }

    fn class_in(&self, system: SystemId) -> &Class {
        let mut classes = self.project().classes_of(system);
        let class = classes.next().expect("classe collée");
        assert!(classes.next().is_none());
        class
    }

    fn links_from(&self, from: SystemId) -> Vec<(SystemId, String)> {
        let mut links: Vec<_> = (self.project().dependencies())
            .filter(|d| d.from == from)
            .map(|d| (d.to, d.description.clone()))
            .collect();
        links.sort();
        links
    }
}

fn node(id: SystemId) -> NodeId {
    NodeId::System(id)
}

#[test]
fn a_copied_system_brings_everything_it_holds() {
    let mut w = world();
    let root = w.f.root;
    let before = w.project().clone();
    let fragment = Fragment::copy(w.project(), &[node(w.a)]);
    let pasted = w.paste(&fragment, root, Position::new(400.0, 0.0));
    assert!(!pasted.moved);

    let copy = w.system_named(root, "A 2").clone();
    assert_eq!(pasted.nodes, [node(copy.id)]);
    assert_ne!(copy.id, w.a);
    assert_eq!(copy.description, "Fait son travail");
    assert_eq!(copy.position, Position::new(400.0, 0.0));
    let a1 = w.system_named(copy.id, "A1").id;
    let a2 = w.system_named(copy.id, "A2").id;
    let (k, l) = (w.class_in(a1).id, w.class_in(a2).id);
    assert!(k != w.k && l != w.l);

    // Les types visent la copie de L, pas l'original.
    let p = w.project();
    let attribute = p.attributes_of(k)[0];
    assert_eq!(attribute.spec.ty, TypeRef::Class(l));
    let run = p.methods_of(k)[0];
    assert_eq!(p.parameters_of(run.id)[0].spec.ty, TypeRef::Class(l));
    let returned = p.return_value(run.id).expect("retour");
    assert_eq!(returned.spec.ty, TypeRef::Class(l));

    // Les dépendances qui partent du contenu suivent ; celles qui y arrivent restent à l'original.
    let mut expected = vec![(a2, "interne".to_owned()), (w.b, "Pour une raison".into())];
    expected.sort();
    assert_eq!(w.links_from(a1), expected);
    assert!(
        !(w.project().dependencies()).any(|d| d.from == w.c && d.to == copy.id),
        "C dépend de A, pas de sa copie"
    );

    // Les champs définis dans la copie sont copiés, options comprises.
    let p = w.project();
    let fields = p.fields_transmitted_by(copy.id);
    let [field] = &fields[..] else {
        panic!("{fields:?}")
    };
    let MetadataKind::Enumeration(options) = &field.kind else {
        panic!("énumération")
    };
    let value = p.metadata_value(a1, field.id).expect("valeur");
    assert_eq!(value.content, MetadataContent::Option(options[1].id));
    let originals = before.fields_transmitted_by(w.a);
    let MetadataKind::Enumeration(old) = &originals[0].kind else {
        panic!("énumération")
    };
    assert_ne!(
        options[1].id, old[1].id,
        "une option n'appartient qu'à un champ"
    );
    let own = p.own_fields(copy.id);
    let text = |s, f| p.metadata_value(s, f).map(|v| v.content.clone());
    assert_eq!(
        text(copy.id, own[0].id),
        Some(MetadataContent::Text("propre".into()))
    );
    // Un champ venu d'au-dessus garde sa valeur : il s'applique encore.
    assert_eq!(
        text(copy.id, w.h),
        Some(MetadataContent::Text("racine".into()))
    );

    // Une seule étape d'annulation, qui rend le projet d'avant.
    assert!(w.f.ws.undo().is_some());
    assert_eq!(w.project(), &before);
}

#[test]
fn what_no_longer_applies_where_it_lands_is_left_out() {
    let mut w = world();
    let fragment = Fragment::copy(w.project(), &[node(w.a1)]);
    let b = w.b;
    let pasted = w.paste(&fragment, b, Position::default());
    let NodeId::System(copy) = pasted.nodes[0] else {
        panic!("système")
    };
    let copy = w.project().system(copy).expect("copie").clone();
    assert_eq!(copy.name, "A1", "aucun homonyme dans B");
    assert_eq!(copy.parent, Some(b));
    // A1 dépendait de B, qui le contient désormais : la dépendance n'a plus lieu d'être.
    assert_eq!(w.links_from(copy.id), [(w.a2, "interne".to_owned())]);
    // F est défini par A, qui ne contient pas B.
    let values: Vec<_> = (w.project().metadata_values())
        .filter(|v| v.system == copy.id)
        .collect();
    assert!(values.is_empty(), "{values:?}");
}

#[test]
fn a_class_copied_alone_keeps_its_types_and_their_dependency() {
    let mut w = world();
    let fragment = Fragment::copy(w.project(), &[NodeId::Class(w.k)]);
    let b = w.b;
    let pasted = w.paste(&fragment, b, Position::default());
    let [NodeId::Class(k)] = pasted.nodes[..] else {
        panic!("{:?}", pasted.nodes)
    };
    let p = w.project();
    assert_eq!(p.class(k).map(|c| c.system), Some(b));
    assert_eq!(p.attributes_of(k)[0].spec.ty, TypeRef::Class(w.l));
    // Comme pour toute classe typée par un autre système, la dépendance est créée.
    assert!(p.can_use_types_of(b, w.a2));

    // Dans un autre projet, L n'existe pas : le type garde son nom.
    let mut other = Workspace::new(Project::new("Ailleurs"));
    let root = other.project().root();
    let pasted = fragment
        .paste(other.project(), root, Position::default())
        .expect("à coller");
    other.execute(pasted.command).expect("collage valide");
    let p = other.project();
    let class = p.classes().next().expect("classe");
    assert_eq!(
        p.attributes_of(class.id)[0].spec.ty,
        TypeRef::External("L".into())
    );
}

#[test]
fn a_whole_system_lands_in_another_project() {
    let w = world();
    let fragment = Fragment::copy(w.project(), &[node(w.a)]);
    let text = fragment.to_text();
    let mut other = Workspace::new(Project::new("Ailleurs"));
    let root = other.project().root();
    let fragment = Fragment::from_text(&text).expect("relu");
    let pasted = fragment
        .paste(other.project(), root, Position::default())
        .expect("à coller");
    other.execute(pasted.command).expect("collage valide");
    let p = other.project();
    assert!(p.is_valid());
    assert_eq!(p.systems().count(), 4, "racine, A, A1, A2");
    assert_eq!(p.classes().count(), 2);
    // Seule la dépendance interne a un sens ici ; H et B n'existent pas.
    assert_eq!(p.dependencies().count(), 1);
    assert_eq!(p.metadata_fields().count(), 2);
    assert_eq!(p.metadata_values().count(), 2);
}

#[test]
fn names_taken_in_the_graph_are_numbered() {
    let mut w = world();
    let root = w.f.root;
    let fragment = Fragment::copy(w.project(), &[node(w.a)]);
    w.paste(&fragment, root, Position::default());
    w.paste(&fragment, root, Position::default());
    w.system_named(root, "A 2");
    let third = w.system_named(root, "A 3").id;
    let again = Fragment::copy(w.project(), &[node(third)]);
    w.paste(&again, root, Position::default());
    w.system_named(root, "A 4");
    // Deux nœuds collés ensemble ne prennent pas le même nom.
    let both = Fragment::copy(w.project(), &[node(w.b), node(w.c)]);
    let a = w.a;
    w.paste(&both, a, Position::default());
    w.paste(&both, a, Position::default());
    w.system_named(a, "B");
    w.system_named(a, "B 2");
    w.system_named(a, "C 2");
}

#[test]
fn the_group_keeps_its_shape_around_its_corner() {
    let mut w = world();
    let mut a = w.project().system(w.a).expect("A").clone();
    a.position = Position::new(64.0, 32.0);
    w.f.update(a);
    let mut b = w.project().system(w.b).expect("B").clone();
    b.position = Position::new(384.0, 112.0);
    w.f.update(b);
    let fragment = Fragment::copy(w.project(), &[node(w.b), node(w.a)]);
    let c = w.c;
    let pasted = w.paste(&fragment, c, Position::new(1000.0, 500.0));
    let p = w.project();
    let at = |n: NodeId| match n {
        NodeId::System(id) => p.system(id).map(|s| (s.name.clone(), s.position)),
        NodeId::Class(id) => p.class(id).map(|c| (c.name.clone(), c.position)),
    };
    let mut found: Vec<_> = pasted.nodes.iter().filter_map(|n| at(*n)).collect();
    found.sort_by(|x, y| x.0.cmp(&y.0));
    assert_eq!(
        found,
        [
            ("A".to_owned(), Position::new(1000.0, 500.0)),
            ("B".to_owned(), Position::new(1320.0, 580.0)),
        ]
    );
}

#[test]
fn what_a_copied_system_holds_is_not_copied_twice() {
    let w = world();
    let nodes = [node(w.a), NodeId::Class(w.k), node(w.a1)];
    let fragment = Fragment::copy(w.project(), &nodes);
    assert_eq!(fragment.nodes, [node(w.a)]);
    let classes = fragment.entities.iter();
    let classes = classes.filter(|e| matches!(e, Entity::Class(_))).count();
    assert_eq!(classes, 2);
}

#[test]
fn cut_nodes_move_on_the_first_paste() {
    let mut w = world();
    let b = w.b;
    let k = NodeId::Class(w.k);
    let fragment = Fragment::cut(w.project(), &[k, node(w.a2)]);
    let pasted = w.paste(&fragment, b, Position::new(80.0, 40.0));
    assert!(pasted.moved);
    let mut nodes = pasted.nodes.clone();
    nodes.sort();
    let mut expected = vec![k, node(w.a2)];
    expected.sort();
    assert_eq!(nodes, expected, "les originaux, pas des copies");
    let p = w.project();
    assert_eq!(p.class(w.k).map(|c| c.system), Some(b));
    assert_eq!(p.system(w.a2).and_then(|s| s.parent), Some(b));
    // Leurs liens tiennent : K vise toujours L.
    assert_eq!(p.attributes_of(w.k)[0].spec.ty, TypeRef::Class(w.l));
    let corner = [k, node(w.a2)].map(|n| match n {
        NodeId::System(id) => p.system(id).map(|s| s.position),
        NodeId::Class(id) => p.class(id).map(|c| c.position),
    });
    assert!(corner.contains(&Some(Position::new(80.0, 40.0))));

    // Coupés puis supprimés : le collage recrée ce qui a été coupé.
    let gone = Fragment::cut(w.project(), &[node(w.c)]);
    w.f.delete(EntityId::System(w.c));
    let root = w.f.root;
    let pasted = w.paste(&gone, root, Position::default());
    assert!(!pasted.moved);
    w.system_named(root, "C");
}

#[test]
fn cut_nodes_are_copied_into_another_project() {
    let w = world();
    let fragment = Fragment::cut(w.project(), &[node(w.b)]);
    let other = Project::new("Ailleurs");
    let pasted = fragment
        .paste(&other, other.root(), Position::default())
        .expect("à coller");
    assert!(!pasted.moved);
    assert_ne!(pasted.nodes, [node(w.b)]);
}

#[test]
fn relocating_moves_nodes_in_one_step() {
    let mut w = world();
    let before = w.project().clone();
    let command = move_nodes_command(
        w.project(),
        &[node(w.a2), NodeId::Class(w.k)],
        w.b,
        Position::new(16.0, 8.0),
    );
    w.f.run(command);
    let p = w.project();
    assert_eq!(p.system(w.a2).and_then(|s| s.parent), Some(w.b));
    assert_eq!(p.class(w.k).map(|c| c.system), Some(w.b));
    assert_eq!(
        p.system(w.a2).map(|s| s.position),
        Some(Position::new(16.0, 8.0))
    );
    w.f.ws.undo();
    assert_eq!(w.project(), &before);
}

#[test]
fn only_fragments_are_read_back_from_text() {
    let w = world();
    let fragment = Fragment::copy(w.project(), &[node(w.a)]);
    assert_eq!(Fragment::from_text(&fragment.to_text()), Some(fragment));
    for text in ["", "bonjour", "{}", "[1, 2]", "{\"archibald\": 1}"] {
        assert_eq!(Fragment::from_text(text), None, "{text}");
    }
}

#[test]
fn a_damaged_fragment_never_breaks_the_project() {
    let mut w = world();
    let root = w.f.root;
    // Un système qui se contient lui-même, et des membres dont la classe manque.
    let mut looping = System::new(None, "Boucle", Position::default());
    looping.parent = Some(looping.id);
    let lost = Class::new(SystemId::new(), "Perdue", Position::default());
    let fragment = Fragment {
        origin: SystemId::new(),
        cut: false,
        nodes: vec![node(looping.id), NodeId::Class(ClassId::new())],
        entities: vec![
            looping.clone().into(),
            attribute(ClassId::new(), "seul", TypeRef::Unspecified).into(),
            lost.into(),
        ],
        outside: Vec::new(),
    };
    let pasted = w.paste(&fragment, root, Position::default());
    assert_eq!(pasted.nodes.len(), 1);
    assert!(w.project().is_valid());
    w.system_named(root, "Boucle");

    let empty = Fragment {
        nodes: vec![NodeId::Class(ClassId::new())],
        ..fragment
    };
    assert!(
        empty
            .paste(w.project(), root, Position::default())
            .is_none()
    );
    let missing = Fragment::copy(w.project(), &[node(w.a)]);
    assert!(
        missing
            .paste(w.project(), SystemId::new(), Position::default())
            .is_none()
    );
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, failure_persistence: None, ..Default::default() })]

    /// Ce qu'on copie dans un graphe se colle dans n'importe quel système, en passant par le
    /// texte du presse-papiers. Seul un déplacement peut être refusé : dans ce qu'il déplace.
    #[test]
    fn anything_copied_pastes_anywhere(
        steps in prop::collection::vec(step(), 1..80),
        from in 0usize..64,
        to in 0usize..64,
        chosen in prop::collection::vec(0usize..64, 1..4),
        cut in any::<bool>(),
    ) {
        let mut ids = Ids(100);
        let mut ws = Workspace::new(Project::new("Projet"));
        for step in &steps {
            if let Some(command) = resolve(step, ws.project(), &mut ids) {
                let _ = ws.execute(command);
            }
        }
        let p = ws.project().clone();
        let systems: Vec<_> = p.systems().map(|s| s.id).collect();
        let graph = systems[from % systems.len()];
        let nodes: Vec<_> = (p.child_systems(graph).map(|s| NodeId::System(s.id)))
            .chain(p.classes_of(graph).map(|c| NodeId::Class(c.id)))
            .collect();
        prop_assume!(!nodes.is_empty());
        let chosen: Vec<_> = chosen.iter().map(|i| nodes[i % nodes.len()]).collect();
        let fragment = match cut {
            true => Fragment::cut(&p, &chosen),
            false => Fragment::copy(&p, &chosen),
        };
        let fragment = Fragment::from_text(&fragment.to_text()).expect("relu");
        let target = systems[to % systems.len()];
        let pasted = fragment.paste(&p, target, Position::new(8.0, 8.0)).expect("à coller");
        prop_assert_eq!(pasted.moved, cut);
        match ws.execute(pasted.command) {
            Ok(_) => {
                check_integrity(ws.project());
                prop_assert!(ws.project().is_valid());
                for node in &pasted.nodes {
                    prop_assert!(ws.project().entity((*node).into()).is_some());
                }
            }
            Err(error) => {
                prop_assert!(cut, "{:?}", error);
                prop_assert_eq!(error, CommandError::CyclicHierarchy);
            }
        }
    }
}

// --- Genres de nœuds et références ---

#[test]
fn a_copied_reference_keeps_its_target() {
    let mut f = Fixture::new();
    let target = f.system(f.root, "Cible");
    let a = f.system(f.root, "A");
    let r = f.reference(a, target);
    let action = f.kind(a, "Action", SystemKind::Action);
    let model = f.system(f.root, "Modèle");
    let class = f.class(model, "Commande");
    f.io(action, IoDirection::Input, "c", TypeRef::Class(class));
    let link = ContextLink {
        id: ContextLinkId::new(),
        kind: LinkKind::Url,
        target: "https://exemple".into(),
        label: "Doc".into(),
    };
    let mut system = f.project().system(a).expect("A").clone();
    system.comment = "Note".into();
    system.links = vec![link.clone()];
    f.update(system);
    let fragment = Fragment::copy(f.project(), &[node(a)]);
    let other = f.system(f.root, "Autre");
    let pasted = fragment
        .paste(f.project(), other, Position::default())
        .expect("collage");
    f.run(pasted.command);

    let copy = f
        .project()
        .child_systems(other)
        .next()
        .expect("copie")
        .clone();
    assert_eq!(copy.comment, "Note");
    assert_eq!(copy.links.len(), 1);
    assert_ne!(
        copy.links[0].id, link.id,
        "un lien copié a son propre identifiant"
    );
    assert_eq!(copy.links[0].target, link.target);
    let refs = f.project().references_to(target);
    assert_eq!(refs.len(), 2);
    assert!(refs.contains(&r));
    let copied_action = f
        .project()
        .child_systems(copy.id)
        .find(|s| s.kind == SystemKind::Action)
        .expect("action copiée")
        .id;
    let inputs = f.project().io_values(copied_action, IoDirection::Input);
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].spec.ty, TypeRef::Class(class));
    assert!(f.project().can_use_types_of(copied_action, model));
}

#[test]
fn a_paste_that_breaks_the_rules_is_refused() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let target = f.system(a, "Cible");
    let place = f.system(f.root, "Ailleurs");
    let r = f.reference(place, target);
    let plain = f.system(f.root, "Simple");
    let external = f.kind(f.root, "Externe", SystemKind::External);

    let fragment = Fragment::copy(f.project(), &[node(plain)]);
    let pasted = fragment.paste(f.project(), external, Position::default());
    let command = pasted.expect("collage").command;
    f.fails(command, CommandError::KindNotAllowedHere);

    let fragment = Fragment::copy(f.project(), &[node(r)]);
    let pasted = fragment.paste(f.project(), a, Position::default());
    let command = pasted.expect("collage").command;
    f.fails(command, CommandError::ReferenceAboveTarget);

    // Une référence coupée qui irait au-dessus de sa cible ne bouge pas.
    let fragment = Fragment::cut(f.project(), &[node(r)]);
    let pasted = fragment.paste(f.project(), a, Position::default());
    let command = pasted.expect("collage").command;
    f.fails(command, CommandError::ReferenceAboveTarget);
}

#[test]
fn a_reference_without_its_target_is_left_out() {
    let mut f = Fixture::new();
    let target = f.system(f.root, "Cible");
    let a = f.system(f.root, "A");
    f.reference(a, target);
    let fragment = Fragment::copy(f.project(), &[node(a)]);

    let mut elsewhere = Fixture::new();
    let pasted = fragment
        .paste(elsewhere.project(), elsewhere.root, Position::default())
        .expect("collage");
    elsewhere.run(pasted.command);
    let systems = elsewhere.project().systems().count();
    assert_eq!(systems, 2, "le projet et A, sans la référence");
}
