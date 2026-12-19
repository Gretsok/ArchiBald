use crate::fixture::*;
use archibald_core::*;
use std::time::{Duration, Instant};

fn found(f: &Fixture, wanted: DiagnosticKind) -> Vec<(Severity, EntityId)> {
    let all = diagnose(f.project()).into_iter();
    all.filter(|d| d.kind == wanted)
        .map(|d| (d.severity, d.target))
        .collect()
}

#[test]
fn healthy_project_is_silent() {
    let mut f = Fixture::new();
    let (a, b) = (f.system(f.root, "A"), f.system(f.root, "B"));
    f.class(a, "Même nom, autre graphe");
    f.class(b, "Même nom, autre graphe");
    f.dependency(a, b);
    assert_eq!(diagnose(f.project()), []);
}

#[test]
fn missing_names() {
    let mut f = Fixture::new();
    let s = f.system(f.root, " ");
    let c = f.class(s, "");
    let a = f.attribute(c, "\t", TypeRef::Unspecified);
    let m = f.method(c, "");
    let p = f.parameter(m, "", TypeRef::Unspecified);
    f.returns(m, TypeRef::Unspecified);
    let field = f.field(f.root, MetadataKind::FreeText);
    let mut unnamed = f.project().metadata_field(field).expect("champ").clone();
    unnamed.name.clear();
    f.update(unnamed);
    let expected = [
        EntityId::System(s),
        EntityId::MetadataField(field),
        EntityId::Class(c),
        EntityId::Attribute(a),
        EntityId::Method(m),
        EntityId::Parameter(p),
    ];
    assert_eq!(
        found(&f, DiagnosticKind::MissingName),
        expected.map(|id| (Severity::Warning, id))
    );
}

#[test]
fn duplicate_names_in_one_graph() {
    let mut f = Fixture::new();
    let s = f.system(f.root, "Édition");
    let c = f.class(f.root, " édition ");
    f.class(s, "Édition");
    f.class(f.root, "");
    f.class(f.root, " ");
    assert_eq!(
        found(&f, DiagnosticKind::DuplicateName),
        [
            (Severity::Warning, EntityId::System(s)),
            (Severity::Warning, EntityId::Class(c)),
        ]
    );
}

#[test]
fn missing_description_ignores_root() {
    let mut f = Fixture::new();
    let s = System::new(Some(f.root), "A", Position::default());
    let id = s.id;
    f.create(s);
    assert_eq!(
        found(&f, DiagnosticKind::MissingDescription),
        [(Severity::Info, EntityId::System(id))]
    );
}

#[test]
fn missing_required_metadata() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    let a1 = f.system(a, "A1");
    let id = f.field(f.root, MetadataKind::FreeText);
    let mut field = f.project().metadata_field(id).expect("champ").clone();
    assert_eq!(diagnose(f.project()), []);
    field.required = true;
    f.update(field);
    f.set(a, id, "fait");
    let expected = Diagnostic {
        severity: Severity::Warning,
        target: EntityId::System(a1),
        kind: DiagnosticKind::MissingMetadata {
            field: "Champ".into(),
        },
    };
    assert_eq!(diagnose(f.project()), [expected]);
}

#[test]
fn missing_required_own_metadata() {
    let mut f = Fixture::new();
    let a = f.system(f.root, "A");
    f.system(a, "A1");
    let id = f.own_field(a, MetadataKind::FreeText);
    let mut field = f.project().metadata_field(id).expect("champ").clone();
    field.required = true;
    f.update(field);
    let expected = Diagnostic {
        severity: Severity::Warning,
        target: EntityId::System(a),
        kind: DiagnosticKind::MissingMetadata {
            field: "Champ".into(),
        },
    };
    assert_eq!(diagnose(f.project()), [expected]);
    f.set(a, id, "fait");
    assert_eq!(diagnose(f.project()), []);
}

#[test]
fn missing_dependency_is_an_error() {
    let mut f = Fixture::new();
    let (a, b) = (f.system(f.root, "A"), f.system(f.root, "B"));
    let (ca, cb) = (f.class(a, "CA"), f.class(b, "CB"));
    let m = f.method(ca, "m");
    f.returns(m, TypeRef::Class(cb));
    assert_eq!(diagnose(f.project()), []);
    let dep = f.project().dependencies().next().expect("dépendance").id;
    f.delete(EntityId::Dependency(dep));
    let expected = Diagnostic {
        severity: Severity::Error,
        target: EntityId::ReturnValue(m),
        kind: DiagnosticKind::MissingDependency { from: a, to: b },
    };
    assert_eq!(diagnose(f.project()), [expected]);
}

#[test]
fn undescribed_dependency_of_strict_system() {
    let mut f = Fixture::new();
    let (a, b) = (f.system(f.root, "A"), f.system(f.root, "B"));
    let id = f.dependency(a, b);
    let mut d = f.project().dependency(id).expect("dépendance").clone();
    d.description = " ".into();
    f.update(d);
    assert_eq!(diagnose(f.project()), []);
    let mut strict = f.project().system(a).expect("système").clone();
    strict.strict_dependencies = true;
    f.update(strict);
    assert_eq!(
        found(&f, DiagnosticKind::UndescribedDependency),
        [(Severity::Warning, EntityId::Dependency(id))]
    );
}

#[test]
fn one_diagnostic_per_cycle() {
    let mut f = Fixture::new();
    let s: Vec<_> = (0..7).map(|i| f.system(f.root, &i.to_string())).collect();
    // Deux boucles qui partagent 0 (une composante), un pont, puis une autre boucle.
    let links = [
        (0, 1),
        (1, 2),
        (2, 0),
        (0, 3),
        (3, 0),
        (3, 4),
        (4, 5),
        (5, 4),
        (5, 6),
    ];
    for (from, to) in links {
        f.dependency(s[from], s[to]);
    }
    let cycle = |systems: &[SystemId]| Diagnostic {
        severity: Severity::Warning,
        target: EntityId::System(systems[0]),
        kind: DiagnosticKind::DependencyCycle {
            systems: systems.to_vec(),
        },
    };
    assert_eq!(diagnose(f.project()), [cycle(&s[0..4]), cycle(&s[4..6])]);
}

#[test]
fn most_severe_first() {
    let mut f = Fixture::new();
    let (a, b) = (f.system(f.root, ""), f.system(f.root, "B"));
    f.create(System::new(
        Some(b),
        "Sans description",
        Position::default(),
    ));
    let (ca, cb) = (f.class(a, "CA"), f.class(b, "CB"));
    f.attribute(ca, "x", TypeRef::Class(cb));
    let dep = f.project().dependencies().next().expect("dépendance").id;
    f.delete(EntityId::Dependency(dep));
    let found = diagnose(f.project());
    let severities: Vec<_> = found.iter().map(|d| d.severity).collect();
    assert_eq!(
        severities,
        [Severity::Error, Severity::Warning, Severity::Info]
    );
}

/// Garde-fou contre un retour au quadratique ; seuil large, la CI est lente et non optimisée.
#[test]
fn large_project_stays_fast() {
    let mut f = Fixture::new();
    let mut batch = Vec::new();
    let mut systems = vec![f.root];
    for i in 0..2_000 {
        let parent = systems[i / 8];
        let system = System::new(Some(parent), format!("S{i}"), Position::default());
        systems.push(system.id);
        batch.push(Command::Create(system.into()));
    }
    let mut classes: Vec<ClassId> = Vec::new();
    for i in 0..5_000 {
        let class = Class::new(systems[i % 2_000], format!("C{i}"), Position::default());
        let id = class.id;
        batch.push(Command::Create(class.into()));
        for k in 0..3 {
            let ty = match classes.get((i * 7 + k * 13) % classes.len().max(1)) {
                Some(target) => TypeRef::Class(*target),
                None => TypeRef::Unspecified,
            };
            batch.push(Command::Create(attribute(id, "x", ty).into()));
        }
        classes.push(id);
    }
    let timed = |name: &str, f: &mut Fixture, action: &mut dyn FnMut(&mut Fixture)| {
        let start = Instant::now();
        action(f);
        let elapsed = start.elapsed();
        println!("{name} : {elapsed:?}");
        assert!(elapsed < Duration::from_secs(5), "{name} : {elapsed:?}");
    };
    let mut batch = Some(Command::Batch(batch));
    timed("création", &mut f, &mut |f| {
        batch.take().map(|b| f.run(b));
    });
    timed("diagnostic", &mut f, &mut |f| {
        diagnose(f.project());
    });
    let mut target = f.project().clone();
    let mut moved = ChangeSet::default();
    timed("déplacement", &mut f, &mut |f| {
        moved = f.move_system(systems[1], systems[8]);
    });
    timed("fusion du déplacement", &mut f, &mut |f| {
        let merged = merge(&target, &moved, &Resolutions::new());
        target.apply(&merged.expect("aucune divergence"));
        assert_eq!(&target, f.project());
    });
    timed("suppression", &mut f, &mut |f| {
        moved = f.delete(EntityId::System(systems[8]));
    });
    // Refus d'une suppression massive contestée : le cas qui demande le plus de tours.
    timed("fusion refusée", &mut f, &mut |_| {
        let class = Class::new(systems[8], "Ajout", Position::default());
        let mut target = target.clone();
        target.apply(&ChangeSet(vec![Change::created(class)]));
        let root = EntityId::System(systems[8]);
        let conflicts = merge(&target, &moved, &Resolutions::new()).expect_err("conflit");
        assert_eq!(conflicts.len(), 1);
        let keep = Resolutions::from([(root, Resolution::KeepTarget)]);
        assert_eq!(merge(&target, &moved, &keep), Ok(ChangeSet::default()));
    });
}
