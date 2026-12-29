use crate::fixture::*;
use archibald_core::*;

/// Deux copies d'un même projet : la version principale et une transaction.
struct Branches {
    target: Fixture,
    transaction: Fixture,
    log: ChangeSet,
}

impl Branches {
    fn new(base: &Fixture) -> Self {
        let copy = || Fixture {
            ws: Workspace::new(base.project().clone()),
            root: base.root,
        };
        Self {
            target: copy(),
            transaction: copy(),
            log: ChangeSet::default(),
        }
    }

    fn incoming(&mut self, command: Command) {
        self.log.0.extend(self.transaction.run(command).0);
    }

    fn merge(&self, choices: &[(EntityId, Resolution)]) -> Result<Project, Vec<Conflict>> {
        let choices = choices.iter().copied().collect();
        let changes = merge(self.target.project(), &self.log.net_effect(), &choices)?;
        let mut merged = self.target.project().clone();
        merged.apply(&changes);
        Ok(merged)
    }

    /// Conflits sans résolution : (entité, nature).
    fn conflicts(&self) -> Vec<(EntityId, ConflictKind)> {
        self.conflicts_with(&[])
    }

    fn conflicts_with(&self, choices: &[(EntityId, Resolution)]) -> Vec<(EntityId, ConflictKind)> {
        let conflicts = self.merge(choices).expect_err("des conflits");
        conflicts.into_iter().map(|c| (c.entity, c.kind)).collect()
    }

    fn merged(&self, choices: &[(EntityId, Resolution)]) -> Project {
        self.merge(choices).expect("une fusion sans conflit")
    }
}

const KEEP: Resolution = Resolution::KeepTarget;
const TAKE: Resolution = Resolution::TakeIncoming;

fn delete(id: EntityId) -> Command {
    Command::Delete(vec![id])
}

fn edit_system(f: &Fixture, id: SystemId, edit: impl FnOnce(&mut System)) -> Command {
    let mut system = f.project().system(id).expect("système").clone();
    edit(&mut system);
    Command::Update(system.into())
}

fn edit_attribute(f: &Fixture, id: AttributeId, edit: impl FnOnce(&mut Attribute)) -> Command {
    let mut attribute = f.project().attribute(id).expect("attribut").clone();
    edit(&mut attribute);
    Command::Update(attribute.into())
}

fn edit_options(
    f: &Fixture,
    id: MetadataFieldId,
    edit: impl FnOnce(&mut Vec<MetadataOption>),
) -> Command {
    let mut field = f.project().metadata_field(id).expect("champ").clone();
    if let MetadataKind::Enumeration(options) = &mut field.kind {
        edit(options);
    }
    Command::Update(field.into())
}

fn labels(p: &Project, id: MetadataFieldId) -> Vec<String> {
    match &p.metadata_field(id).expect("champ").kind {
        MetadataKind::Enumeration(options) => options.iter().map(|o| o.label.clone()).collect(),
        MetadataKind::FreeText => Vec::new(),
    }
}

// --- Effet net ---

#[test]
fn net_forgets_round_trips() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let before = f.project().clone();
    let mut log = f.run(edit_system(&f, a, |s| s.name = "B".into()));
    log.0
        .extend(f.create(Class::new(a, "C", Position::default())).0);
    let c = f.project().classes().next().expect("classe").id;
    log.0.extend(f.delete(EntityId::Class(c)).0);
    log.0
        .extend(f.run(edit_system(&f, a, |s| s.name = "A".into())).0);
    assert_eq!(f.project(), &before);
    assert!(log.net_effect().is_empty());
}

#[test]
fn net_orders_moves_creations_and_deletions() {
    let mut f = Fixture::new();
    let old = f.system(f.root, "Ancien");
    let child = f.system(old, "Enfant");
    let class = f.class(old, "C");
    let used = f.attribute(class, "x", TypeRef::Unspecified);
    let other = f.system(f.root, "Autre");
    let link = f.dependency(child, other);
    let base = f.project().clone();

    let new = System::new(Some(f.root), "Nouveau", Position::default());
    let id = new.id;
    let mut log = f.create(new);
    log.0.extend(f.move_system(child, id).0);
    log.0.extend(f.move_class(class, id).0);
    log.0.extend(f.delete(EntityId::System(old)).0);
    // Même couple sous un autre identifiant : l'ancien doit partir d'abord.
    log.0.extend(f.delete(EntityId::Dependency(link)).0);
    let again = dependency(child, other);
    let again_id = again.id;
    log.0.extend(f.create(again).0);

    let net = log.net_effect();
    let ids: Vec<_> = net.0.iter().filter_map(Change::entity_id).collect();
    assert_eq!(
        ids,
        [
            EntityId::Dependency(link),
            EntityId::System(id),
            EntityId::System(child),
            EntityId::Class(class),
            EntityId::Dependency(again_id),
            EntityId::System(old),
        ]
    );
    let mut replayed = base.clone();
    replayed.apply(&net);
    assert_eq!(&replayed, f.project());
    assert!(replayed.attribute(used).is_some());
}

// --- Fusion champ par champ ---

#[test]
fn independent_fields_combine() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let mut b = Branches::new(&f);
    b.target.run(edit_system(&f, a, |s| {
        s.name = "Cible".into();
        s.position = Position::new(1.0, 1.0);
        s.strict_dependencies = true;
    }));
    b.incoming(edit_system(&f, a, |s| {
        s.description = "Transaction".into();
        s.position = Position::new(2.0, 2.0);
        s.strict_dependencies = true;
    }));
    let merged = b.merged(&[]);
    let merged = merged.system(a).expect("système");
    assert_eq!(
        (&*merged.name, &*merged.description),
        ("Cible", "Transaction")
    );
    assert!(merged.strict_dependencies);
    assert_eq!(merged.position, Position::new(2.0, 2.0));
}

#[test]
fn real_disagreement_names_its_fields() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let id = EntityId::System(a);
    let mut b = Branches::new(&f);
    b.target.run(edit_system(&f, a, |s| {
        s.name = "Cible".into();
        s.description = "Cible".into();
    }));
    b.incoming(edit_system(&f, a, |s| {
        s.name = "Transaction".into();
        s.description = "Transaction".into();
        s.strict_dependencies = true;
    }));
    let conflicts = b.merge(&[]).expect_err("conflit");
    let fields = vec![Field::Name, Field::Description];
    assert_eq!(
        conflicts,
        [Conflict {
            entity: id,
            kind: ConflictKind::BothChanged(fields),
            base: f.project().entity(id),
            target: b.target.project().entity(id),
            incoming: b.transaction.project().entity(id),
        }]
    );
    // Ce qui ne se contredit pas est gardé dans les deux cas.
    for (choice, name) in [(KEEP, "Cible"), (TAKE, "Transaction")] {
        let merged = b.merged(&[(id, choice)]);
        let merged = merged.system(a).expect("système");
        assert_eq!((&*merged.name, &*merged.description), (name, name));
        assert!(merged.strict_dependencies);
    }
}

#[test]
fn enumeration_options_merge_by_id() {
    let mut f = Fixture::new();
    let (x, y, z) = (option("X"), option("Y"), option("Z"));
    let id = f.field(
        f.root,
        MetadataKind::Enumeration(vec![x.clone(), y.clone(), z]),
    );
    let mut b = Branches::new(&f);
    b.target.run(edit_options(&f, id, |o| {
        o[0].label = "X2".into();
        o.push(option("Cible"));
    }));
    b.incoming(edit_options(&f, id, |o| {
        o.remove(1);
        o.insert(1, option("Transaction"));
    }));
    assert_eq!(
        labels(&b.merged(&[]), id),
        ["X2", "Transaction", "Z", "Cible"]
    );

    // Même option renommée différemment, ou retirée d'un côté et renommée de l'autre.
    for edit in [
        (|o: &mut Vec<MetadataOption>| o[0].label = "X3".into()) as fn(&mut _),
        |o| drop(o.remove(0)),
    ] {
        let mut b2 = Branches::new(&f);
        b2.target
            .run(edit_options(&f, id, |o| o[0].label = "X2".into()));
        b2.incoming(edit_options(&f, id, edit));
        let field = EntityId::MetadataField(id);
        let kind = ConflictKind::BothChanged(vec![Field::Kind]);
        assert_eq!(b2.conflicts(), [(field, kind)]);
        assert_eq!(labels(&b2.merged(&[(field, KEEP)]), id), ["X2", "Y", "Z"]);
        let taken = b2.merged(&[(field, TAKE)]);
        assert_eq!(labels(&taken, id), labels(b2.transaction.project(), id));
    }
}

// --- Suppressions ---

#[test]
fn deletion_never_hides_what_target_changed() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let gone = f.class(a, "Gone");
    let x = f.attribute(gone, "x", TypeRef::Unspecified);
    let user = f.class(f.root, "User");
    let expected = |id| vec![(id, ConflictKind::DeletedInChanges)];
    let system = EntityId::System(a);

    // Un enfant ajouté, un contenu modifié, un type qui vise la classe.
    type Edit = fn(&mut Fixture, SystemId, ClassId, ClassId, AttributeId);
    let edits: [Edit; 4] = [
        |f, a, _, _, _| {
            f.class(a, "Ajout");
        },
        |f, _, gone, _, _| {
            f.method(gone, "ajout");
        },
        |f, _, _, _, x| drop(f.run(edit_attribute(f, x, |a| a.name = "y".into()))),
        |f, _, gone, user, _| {
            f.attribute(user, "u", TypeRef::Class(gone));
        },
    ];
    for edit in edits {
        let mut b = Branches::new(&f);
        edit(&mut b.target, a, gone, user, x);
        b.incoming(delete(system));
        assert_eq!(b.conflicts(), expected(system));
        // Garder : rien ne bouge, contenu compris. Prendre : tout part, les types survivent.
        assert_eq!(&b.merged(&[(system, KEEP)]), b.target.project());
        let taken = b.merged(&[(system, TAKE)]);
        assert!(taken.system(a).is_none() && taken.class(gone).is_none());
        for u in taken.attributes_of(user) {
            assert_eq!(u.spec.ty, TypeRef::External("Gone".into()));
        }
    }

    // Un nœud simplement déplacé sur le graphe n'empêche rien.
    let mut b = Branches::new(&f);
    let to = Position::new(9.0, 9.0);
    b.target
        .run(Command::MoveNodes(vec![(NodeId::System(a), to)]));
    b.incoming(delete(system));
    assert!(b.merged(&[]).system(a).is_none());
}

#[test]
fn keeping_a_class_keeps_the_types_that_target_it() {
    let mut f = Fixture::new();
    let (kept, user) = (f.class(f.root, "Kept"), f.class(f.root, "User"));
    let x = f.attribute(user, "x", TypeRef::Class(kept));
    let mut b = Branches::new(&f);
    b.target.method(kept, "ajout");
    b.incoming(delete(EntityId::Class(kept)));
    let merged = b.merged(&[(EntityId::Class(kept), KEEP)]);
    let x = merged.attribute(x).expect("attribut");
    assert_eq!(x.spec.ty, TypeRef::Class(kept));
}

#[test]
fn entity_deleted_in_target_can_be_recreated_with_its_parents() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let (sa, sa1) = (EntityId::System(a), EntityId::System(a1));
    let rename = |s: &mut System| s.name = "Renommé".into();
    let mut b = Branches::new(&f);
    b.target.delete(sa);
    b.incoming(edit_system(&f, a1, rename));

    // Parent inconnu des changements : impossible à recréer.
    assert_eq!(b.conflicts(), [(sa1, ConflictKind::DeletedInTarget)]);
    let invalid = ConflictKind::Invalid(CommandError::NotFound(sa));
    assert_eq!(b.conflicts_with(&[(sa1, TAKE)]), [(sa1, invalid)]);
    assert_eq!(&b.merged(&[(sa1, KEEP)]), b.target.project());

    // Parent connu : il revient avec l'enfant, sauf refus explicite.
    b.incoming(edit_system(&f, a, rename));
    assert_eq!(
        b.conflicts(),
        [
            (sa, ConflictKind::DeletedInTarget),
            (sa1, ConflictKind::DeletedInTarget),
        ]
    );
    assert_eq!(&b.merged(&[(sa1, TAKE)]), b.transaction.project());
    for choices in [vec![(sa, KEEP)], vec![(sa, KEEP), (sa1, TAKE)]] {
        assert_eq!(&b.merged(&choices), b.target.project());
    }
}

#[test]
fn creation_under_a_vanished_parent() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let mut b = Branches::new(&f);
    b.target.delete(EntityId::System(a));
    let class = Class::new(a, "C", Position::default());
    let id = EntityId::Class(class.id);
    b.incoming(Command::Create(class.into()));
    let invalid = ConflictKind::Invalid(CommandError::NotFound(EntityId::System(a)));
    assert_eq!(b.conflicts(), [(id, invalid)]);
    assert_eq!(&b.merged(&[(id, KEEP)]), b.target.project());

    // Si les changements connaissent le parent, c'est lui la question ; l'enfant suit.
    let to = Position::new(5.0, 5.0);
    b.incoming(Command::MoveNodes(vec![(NodeId::System(a), to)]));
    let parent = EntityId::System(a);
    assert_eq!(b.conflicts(), [(parent, ConflictKind::DeletedInTarget)]);
    assert_eq!(&b.merged(&[(parent, KEEP)]), b.target.project());
    assert_eq!(&b.merged(&[(parent, TAKE)]), b.transaction.project());
}

// --- Règles du modèle ---

#[test]
fn opposite_moves_would_make_a_cycle() {
    let mut f = Fixture::new();
    let (a, c) = (f.system(f.root, "A"), f.system(f.root, "C"));
    let mut b = Branches::new(&f);
    b.target.move_system(a, c);
    b.incoming(edit_system(&f, c, |s| s.parent = Some(a)));
    let id = EntityId::System(c);
    let invalid = ConflictKind::Invalid(CommandError::CyclicHierarchy);
    assert_eq!(b.conflicts(), [(id, invalid.clone())]);
    assert_eq!(b.conflicts_with(&[(id, TAKE)]), [(id, invalid)]);
    assert_eq!(&b.merged(&[(id, KEEP)]), b.target.project());
}

#[test]
fn dependency_across_hierarchy_blames_the_incoming_side() {
    let mut f = Fixture::new();
    let (a, c) = (f.system(f.root, "A"), f.system(f.root, "C"));
    let invalid = ConflictKind::Invalid(CommandError::DependencyAcrossHierarchy);

    let mut b = Branches::new(&f);
    b.target.dependency(a, c);
    b.incoming(edit_system(&f, a, |s| s.parent = Some(c)));
    assert_eq!(b.conflicts(), [(EntityId::System(a), invalid.clone())]);
    assert_eq!(
        &b.merged(&[(EntityId::System(a), KEEP)]),
        b.target.project()
    );

    let mut b = Branches::new(&f);
    b.target.move_system(a, c);
    let d = dependency(a, c);
    let id = EntityId::Dependency(d.id);
    b.incoming(Command::Create(d.into()));
    assert_eq!(b.conflicts(), [(id, invalid)]);
}

#[test]
fn same_dependency_on_both_sides_is_one() {
    let mut f = Fixture::new();
    let (a, c) = (f.system(f.root, "A"), f.system(f.root, "C"));
    let mut b = Branches::new(&f);
    let mut blank = dependency(a, c);
    blank.description = String::new();
    let mine = blank.id;
    b.target.create(blank);
    b.incoming(Command::Create(dependency(a, c).into()));
    let merged = b.merged(&[]);
    let all: Vec<_> = merged.dependencies().collect();
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].id, &*all[0].description), (mine, "Pour une raison"));

    // Une description déjà écrite n'est pas remplacée.
    let mut d = all[0].clone();
    d.description = "La mienne".into();
    b.target.update(d);
    assert_eq!(&b.merged(&[]), b.target.project());
}

#[test]
fn metadata_rules_hold_after_merge() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let (x, y) = (option("X"), option("Y"));
    let kind = MetadataKind::Enumeration(vec![x.clone(), y]);
    let field = f.field(a, kind);
    let set = Command::SetMetadata {
        system: a1,
        field,
        content: Some(MetadataContent::Option(x.id)),
    };
    let root = f.root;
    let leave = edit_system(&f, a1, |s| s.parent = Some(root));
    let retire = edit_options(&f, field, |o| drop(o.remove(0)));
    let value = EntityId::MetadataValue(a1, field);
    let (inapplicable, mismatch) = (
        CommandError::MetadataNotApplicable,
        CommandError::MetadataTypeMismatch,
    );
    for (target, incoming, entity, error) in [
        (&set, &leave, EntityId::System(a1), &inapplicable),
        (&leave, &set, value, &inapplicable),
        (&set, &retire, EntityId::MetadataField(field), &mismatch),
        (&retire, &set, value, &mismatch),
    ] {
        let mut b = Branches::new(&f);
        b.target.run(target.clone());
        b.incoming(incoming.clone());
        let invalid = ConflictKind::Invalid(error.clone());
        assert_eq!(b.conflicts(), [(entity, invalid)]);
        assert_eq!(&b.merged(&[(entity, KEEP)]), b.target.project());
    }
}

#[test]
fn scope_change_and_new_value_conflict() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let field = f.field(a, MetadataKind::FreeText);
    let set = set_text(a1, field, "x");
    let mut own = f.project().metadata_field(field).expect("champ").clone();
    own.scope = MetadataScope::Own;
    let restrict = Command::Update(own.into());
    let value = EntityId::MetadataValue(a1, field);
    let inapplicable = ConflictKind::Invalid(CommandError::MetadataNotApplicable);
    for (target, incoming, entity) in [
        (&set, &restrict, EntityId::MetadataField(field)),
        (&restrict, &set, value),
    ] {
        let mut b = Branches::new(&f);
        b.target.run(target.clone());
        b.incoming(incoming.clone());
        assert_eq!(b.conflicts(), [(entity, inapplicable.clone())]);
        let merged = b.merged(&[(entity, KEEP)]);
        assert_eq!(&merged, b.target.project());
        assert!(merged.is_valid());
    }
}

#[test]
fn keeping_target_drops_what_depends_on_the_entity() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let class = f.class(f.root, "C");
    let mut b = Branches::new(&f);
    b.target.delete(EntityId::System(a));
    // Le sous-système créé est refusé : son contenu et les types qui le visent aussi.
    let system = System::new(Some(a), "Sub", Position::default());
    let inner = Class::new(system.id, "Inner", Position::default());
    let id = EntityId::System(system.id);
    let typed = attribute(class, "x", TypeRef::Class(inner.id));
    b.incoming(Command::Create(system.into()));
    b.incoming(Command::Create(inner.into()));
    b.incoming(Command::Create(typed.into()));
    let conflicts = b.conflicts();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].0, id);
    assert_eq!(&b.merged(&[(id, KEEP)]), b.target.project());
}

#[test]
fn foreign_changes_are_refused_without_panic() {
    let f = Fixture::new();
    let other = Fixture::new();
    let root = other.project().entity(EntityId::System(other.root));
    let root = root.expect("racine");
    let own = f
        .project()
        .entity(EntityId::System(f.root))
        .expect("racine");
    for change in [Change::created(root), Change::deleted(own)] {
        let id = change.entity_id().expect("entité");
        let changes = ChangeSet(vec![change]);
        let conflicts = merge(f.project(), &changes, &Resolutions::new());
        let conflicts = conflicts.expect_err("refus");
        let invalid = ConflictKind::Invalid(CommandError::RootIsFixed);
        assert_eq!((conflicts[0].entity, &conflicts[0].kind), (id, &invalid));
        let keep = Resolutions::from([(id, KEEP)]);
        assert_eq!(
            merge(f.project(), &changes, &keep),
            Ok(ChangeSet::default())
        );
    }
}

#[test]
fn swapped_dependencies_stay_storable() {
    let mut f = Fixture::new();
    let (a, c, e) = (
        f.system(f.root, "A"),
        f.system(f.root, "C"),
        f.system(f.root, "E"),
    );
    let (first, second) = (f.dependency(a, c), f.dependency(a, e));
    let mut b = Branches::new(&f);
    for (id, to) in [(first, a), (second, c), (first, e)] {
        let mut d = b.transaction.project().dependency(id).expect("d").clone();
        (d.from, d.to) = if to == a { (c, e) } else { (a, to) };
        b.incoming(Command::Update(d.into()));
    }
    let changes = merge(f.project(), &b.log.net_effect(), &Resolutions::new()).expect("fusion");
    let mut merged = f.project().clone();
    for change in changes.0 {
        merged.apply(&ChangeSet(vec![change]));
        let pairs: Vec<_> = merged.dependencies().map(|d| (d.from, d.to)).collect();
        assert!(pairs.len() < 2 || pairs[0] != pairs[1]);
    }
    assert_eq!(&merged, b.transaction.project());
}

#[test]
fn keeping_a_field_also_keeps_the_system_where_it_applies() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let field = f.field(a, MetadataKind::FreeText);
    let mut b = Branches::new(&f);
    b.target.set(a1, field, "valeur");
    let root = f.root;
    b.incoming(edit_system(&f, a1, |s| s.parent = Some(root)));
    b.incoming(delete(EntityId::MetadataField(field)));
    let id = EntityId::MetadataField(field);
    assert_eq!(b.conflicts(), [(id, ConflictKind::DeletedInChanges)]);
    // Le déplacement n'est devenu impossible que par ce choix : il est écarté sans autre question.
    assert_eq!(&b.merged(&[(id, KEEP)]), b.target.project());
}

// --- Genres de nœuds, références, entrées et sorties ---

fn kind_of(f: &Fixture, id: SystemId, kind: SystemKind) -> Command {
    edit_system(f, id, |s| s.kind = kind)
}

#[test]
fn new_fields_combine_one_by_one() {
    let mut f = Fixture::new();
    let task = f.kind(f.root, "Tâche", SystemKind::Task);
    let mut b = Branches::new(&f);
    b.target.update({
        let mut s = f.project().system(task).expect("tâche").clone();
        s.comment = "Relance les paiements".into();
        s
    });
    b.incoming(edit_system(&f, task, |s| s.schedule = "chaque nuit".into()));
    let merged = b.merged(&[]);
    let system = merged.system(task).expect("tâche");
    assert_eq!(system.comment, "Relance les paiements");
    assert_eq!(system.schedule, "chaque nuit");
}

#[test]
fn links_merge_as_a_whole() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let link = |target: &str| ContextLink {
        id: ContextLinkId::new(),
        kind: LinkKind::Url,
        target: target.into(),
        label: String::new(),
    };
    let mut b = Branches::new(&f);
    let (mine, theirs) = (link("https://a"), link("https://b"));
    b.target.update({
        let mut s = f.project().system(a).expect("A").clone();
        s.links = vec![mine];
        s
    });
    b.incoming(edit_system(&f, a, |s| s.links = vec![theirs]));
    let id = EntityId::System(a);
    assert_eq!(
        b.conflicts(),
        [(id, ConflictKind::BothChanged(vec![Field::Links]))]
    );
}

#[test]
fn a_kind_that_no_longer_fits_its_content_is_a_conflict() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let mut b = Branches::new(&f);
    b.target.system(a, "Enfant");
    b.incoming(kind_of(&f, a, SystemKind::Action));
    let id = EntityId::System(a);
    let invalid = ConflictKind::Invalid(CommandError::KindNotAllowedHere);
    assert_eq!(b.conflicts(), [(id, invalid)]);
    assert_eq!(&b.merged(&[(id, KEEP)]), b.target.project());

    // Une classe arrivée dans un système devenu externe.
    let mut b = Branches::new(&f);
    b.target.set_kind(a, SystemKind::External);
    let class = Class::new(a, "C", Position::default());
    let class_id = EntityId::Class(class.id);
    b.incoming(Command::Create(class.into()));
    let invalid = ConflictKind::Invalid(CommandError::KindNotAllowedHere);
    assert_eq!(b.conflicts(), [(class_id, invalid)]);
    assert_eq!(&b.merged(&[(class_id, KEEP)]), b.target.project());
}

#[test]
fn inputs_of_a_system_that_lost_them_are_a_conflict() {
    let mut f = Fixture::new();
    let action = f.kind(f.root, "Action", SystemKind::Action);
    let mut b = Branches::new(&f);
    b.target
        .io(action, IoDirection::Input, "x", TypeRef::Unspecified);
    b.incoming(kind_of(&f, action, SystemKind::Standard));
    let id = EntityId::System(action);
    let invalid = ConflictKind::Invalid(CommandError::KindNotAllowedHere);
    assert_eq!(b.conflicts(), [(id, invalid)]);
    assert_eq!(&b.merged(&[(id, KEEP)]), b.target.project());
}

#[test]
fn a_reference_follows_its_target() {
    let mut f = Fixture::new();
    let target = f.system(f.root, "Cible");
    let place = f.system(f.root, "Ailleurs");

    // Les changements suppriment la cible ; le projet y a ajouté une référence.
    let mut b = Branches::new(&f);
    let r = b.target.reference(place, target);
    b.incoming(delete(EntityId::System(target)));
    let id = EntityId::System(target);
    assert_eq!(b.conflicts(), [(id, ConflictKind::DeletedInChanges)]);
    let merged = b.merged(&[(id, TAKE)]);
    assert!(merged.system(r).is_none() && merged.system(target).is_none());
    assert!(merged.is_valid());
    assert_eq!(&b.merged(&[(id, KEEP)]), b.target.project());

    // Le projet a supprimé la cible d'une référence créée par les changements.
    let mut b = Branches::new(&f);
    b.target.delete(EntityId::System(target));
    let r = reference(place, target);
    let r_id = EntityId::System(r.id);
    b.incoming(Command::Create(r.into()));
    let conflicts = b.conflicts();
    assert_eq!(conflicts.len(), 1);
    let (entity, _) = &conflicts[0];
    assert_eq!(&b.merged(&[(*entity, KEEP)]), b.target.project());
    assert!(*entity == r_id || *entity == id);
}

#[test]
fn a_move_that_puts_a_reference_above_its_target_is_a_conflict() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let target = f.system(a, "Cible");
    let c = f.system(f.root, "C");
    let mut b = Branches::new(&f);
    b.target.reference(c, target);
    b.incoming(edit_system(&f, target, |s| s.parent = Some(c)));
    let id = EntityId::System(target);
    let invalid = ConflictKind::Invalid(CommandError::ReferenceAboveTarget);
    assert_eq!(b.conflicts(), [(id, invalid)]);
    assert_eq!(&b.merged(&[(id, KEEP)]), b.target.project());
}

#[test]
fn a_system_turned_into_a_reference_cannot_keep_a_dependency() {
    let mut f = Fixture::new();
    let target = f.system(f.root, "Cible");
    let place = f.system(f.root, "Ailleurs");
    let x = f.system(place, "X");
    let other = f.system(f.root, "Autre");
    let mut b = Branches::new(&f);
    b.target.dependency(other, x);
    b.incoming(edit_system(&f, x, |s| {
        s.kind = SystemKind::Reference;
        s.target = Some(target);
    }));
    let id = EntityId::System(x);
    let invalid = ConflictKind::Invalid(CommandError::ReferenceNotAnEndpoint);
    assert_eq!(b.conflicts(), [(id, invalid)]);
    assert_eq!(&b.merged(&[(id, KEEP)]), b.target.project());

    // Un système devenu référence d'un côté, référencé de l'autre.
    let mut b = Branches::new(&f);
    b.target.reference(other, x);
    b.incoming(edit_system(&f, x, |s| {
        s.kind = SystemKind::Reference;
        s.target = Some(target);
    }));
    let invalid = ConflictKind::Invalid(CommandError::InvalidReference);
    assert_eq!(b.conflicts(), [(id, invalid)]);
    assert_eq!(&b.merged(&[(id, KEEP)]), b.target.project());
}

#[test]
fn inputs_merge_like_parameters() {
    let mut f = Fixture::new();
    let action = f.kind(f.root, "Action", SystemKind::Action);
    let value = f.io(action, IoDirection::Input, "x", TypeRef::Unspecified);
    let mut b = Branches::new(&f);
    let edit = |f: &Fixture, edit: &dyn Fn(&mut IoValue)| {
        let mut v = f.project().io_value(value).expect("entrée").clone();
        edit(&mut v);
        Command::Update(v.into())
    };
    let mine = edit(&b.target, &|v| v.description = "identifiant".into());
    b.target.run(mine);
    b.incoming(edit(&f, &|v| v.spec.ty = TypeRef::External("u64".into())));
    let merged = b.merged(&[]);
    let v = merged.io_value(value).expect("entrée");
    assert_eq!(v.description, "identifiant");
    assert_eq!(v.spec.ty, TypeRef::External("u64".into()));

    let mut b = Branches::new(&f);
    b.incoming(delete(EntityId::System(action)));
    let merged = b.merged(&[]);
    assert_eq!(merged.all_io_values().count(), 0);
}

// --- Listes réunies ---

fn implement(f: &Fixture, id: ClassId, types: &[TypeRef]) -> Command {
    let mut class = f.project().class(id).expect("classe").clone();
    class.implements = types.to_vec();
    Command::Update(class.into())
}

#[test]
fn interfaces_added_on_both_sides_are_all_kept() {
    let mut f = Fixture::new();
    let class = f.class(f.root, "Panier");
    let [a, b, c] = ["A", "B", "C"].map(|name| TypeRef::Class(f.class(f.root, name)));
    f.run(implement(&f, class, std::slice::from_ref(&a)));
    let mut w = Branches::new(&f);
    let ours = implement(&f, class, &[a.clone(), b.clone()]);
    w.target.run(ours);
    w.incoming(implement(&f, class, std::slice::from_ref(&c)));
    // Chaque ajout reste, et le retrait aussi.
    let merged = w.merged(&[]);
    assert_eq!(merged.class(class).unwrap().implements, [b, c]);
}

#[test]
fn an_interface_deleted_on_one_side_leaves_its_name_on_the_other() {
    let mut f = Fixture::new();
    let class = f.class(f.root, "Panier");
    let payable = f.class(f.root, "Payable");
    let mut w = Branches::new(&f);
    let ours = implement(&f, class, &[TypeRef::Class(payable)]);
    w.target.run(ours);
    w.incoming(delete(EntityId::Class(payable)));
    let merged = w.merged(&[(EntityId::Class(payable), TAKE)]);
    let name = TypeRef::External("Payable".into());
    assert_eq!(merged.class(class).unwrap().implements, [name]);
    let kept = w.merged(&[(EntityId::Class(payable), KEEP)]);
    assert!(kept.is_valid() && kept.class(payable).is_some());
}

#[test]
fn elements_linked_on_both_sides_are_kept_unless_deleted() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let b = f.system(f.root, "B");
    let [one, two, three] = ["1", "2", "3"].map(|name| EntityId::System(f.system(b, name)));
    let id = f.dependency(a, b);
    let mut w = Branches::new(&f);
    let link = |elements: &[EntityId]| {
        let mut dependency = f.project().dependency(id).unwrap().clone();
        dependency.linked = elements.to_vec();
        Command::Update(dependency.into())
    };
    w.target.run(link(&[one, two]));
    w.incoming(link(&[three]));
    w.incoming(delete(two));
    let merged = w.merged(&[]);
    assert!(merged.is_valid());
    assert_eq!(merged.dependency(id).unwrap().linked, [one, three]);
}

#[test]
fn a_loop_of_interfaces_made_by_both_sides_is_a_conflict() {
    let mut f = Fixture::new();
    let a = f.class(f.root, "A");
    let b = f.class(f.root, "B");
    let mut w = Branches::new(&f);
    let ours = implement(&f, a, &[TypeRef::Class(b)]);
    w.target.run(ours);
    w.incoming(implement(&f, b, &[TypeRef::Class(a)]));
    let id = EntityId::Class(b);
    let invalid = ConflictKind::Invalid(CommandError::SelfImplementation);
    assert_eq!(w.conflicts(), [(id, invalid)]);
    assert_eq!(w.merged(&[(id, KEEP)]), *w.target.project());
}
