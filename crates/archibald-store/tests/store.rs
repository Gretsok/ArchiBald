//! La même suite tourne sur SQLite (toujours) et sur PostgreSQL (si `ARCHIBALD_TEST_POSTGRES`
//! contient une URL : une base temporaire par test, supprimée à la fin).

use archibald_core::*;
use archibald_store::{
    FORMAT, Location, PinnedVersion, PostgresConfig, Revision, Signature, Store, StoreError,
    TransactionId, TransactionStatus,
};
use std::fs;

// --- Banc d'essai ---

struct Pg {
    admin: postgres::Config,
    name: String,
}

impl Drop for Pg {
    fn drop(&mut self) {
        if let Ok(mut c) = self.admin.connect(postgres::NoTls) {
            let _ = c.batch_execute(&format!(
                "DROP DATABASE IF EXISTS {} WITH (FORCE)",
                self.name
            ));
        }
    }
}

struct Env {
    location: Location,
    dir: tempfile::TempDir,
    pg: Option<Pg>,
}

impl Env {
    fn sqlite() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let location = Location::Sqlite(dir.path().join("project.archibald"));
        Self {
            location,
            dir,
            pg: None,
        }
    }

    fn postgres() -> Option<Self> {
        let url = std::env::var("ARCHIBALD_TEST_POSTGRES").ok()?;
        let admin: postgres::Config = url.parse().expect("ARCHIBALD_TEST_POSTGRES invalide");
        let name = format!("archibald_test_{}", uuid::Uuid::now_v7().simple());
        let mut c = admin
            .connect(postgres::NoTls)
            .expect("connexion PostgreSQL");
        c.batch_execute(&format!("CREATE DATABASE {name}")).unwrap();
        let mut cfg = PostgresConfig::from_url(&url).unwrap();
        cfg.database = name.clone();
        Some(Self {
            location: Location::Postgres(cfg),
            dir: tempfile::tempdir().unwrap(),
            pg: Some(Pg { admin, name }),
        })
    }

    /// Exécute du SQL directement sur la base, hors de `Store`.
    fn raw(&self, sql: &str) {
        match (&self.location, &self.pg) {
            (Location::Sqlite(p), _) => rusqlite::Connection::open(p)
                .unwrap()
                .execute_batch(sql)
                .unwrap(),
            (_, Some(pg)) => {
                let mut cfg = pg.admin.clone();
                cfg.dbname(&pg.name);
                cfg.connect(postgres::NoTls)
                    .unwrap()
                    .batch_execute(sql)
                    .unwrap();
            }
            _ => unreachable!(),
        }
    }
}

fn each_backend(test: impl Fn(&Env)) {
    test(&Env::sqlite());
    match Env::postgres() {
        Some(env) => test(&env),
        None => eprintln!("ARCHIBALD_TEST_POSTGRES absent : suite PostgreSQL ignorée"),
    }
}

// --- Données ---

struct Sample {
    project: Project,
    root: SystemId,
    a: SystemId,
    b: SystemId,
    a1: SystemId,
    c1: ClassId,
    c2: ClassId,
    field_enum: MetadataFieldId,
    opt1: MetadataOptionId,
    opt2: MetadataOptionId,
    att_class: AttributeId,
    method: MethodId,
    param: ParameterId,
    dep: DependencyId,
}

fn sample() -> Sample {
    let mut project = Project::new("Démo \"quoted\" l'été");
    let root = project.root();
    let mut a = System::new(Some(root), "A", Position::new(1.5, -2.25));
    a.description = "décrit\nsur deux lignes".into();
    a.strict_dependencies = true;
    let b = System::new(Some(root), "B", Position::new(0.1, 3.0));
    let a1 = System::new(Some(a.id), "A1", Position::default());
    let f_text = MetadataField {
        id: MetadataFieldId::new(),
        owner: root,
        name: "Owner".into(),
        description: "who".into(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Descendants,
        required: true,
        order: 1,
    };
    // Propre à A : la portée doit faire l'aller-retour.
    let f_own = MetadataField {
        id: MetadataFieldId::new(),
        owner: a.id,
        name: "Note".into(),
        description: String::new(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Own,
        required: false,
        order: 0,
    };
    let v_own = MetadataValue {
        system: a.id,
        field: f_own.id,
        content: MetadataContent::Text("à moi".into()),
    };
    let opt1 = MetadataOption {
        id: MetadataOptionId::new(),
        label: "Alpha".into(),
    };
    let opt2 = MetadataOption {
        id: MetadataOptionId::new(),
        label: "Beta".into(),
    };
    let f_enum = MetadataField {
        id: MetadataFieldId::new(),
        owner: a.id,
        name: "Level".into(),
        description: String::new(),
        kind: MetadataKind::Enumeration(vec![opt2.clone(), opt1.clone()]),
        scope: MetadataScope::Descendants,
        required: false,
        order: -3,
    };
    let v_text = MetadataValue {
        system: a.id,
        field: f_text.id,
        content: MetadataContent::Text("équipe \"core\"".into()),
    };
    let v_opt = MetadataValue {
        system: a1.id,
        field: f_enum.id,
        content: MetadataContent::Option(opt1.id),
    };
    let dep = Dependency {
        id: DependencyId::new(),
        from: a.id,
        to: b.id,
        description: "A appelle B".into(),
        linked: Vec::new(),
    };
    let mut c1 = Class::new(a.id, "C1", Position::new(10.0, 20.5));
    c1.attributes_exhaustive = true;
    let c2 = Class::new(b.id, "C2", Position::new(-1.0, -1.0));
    let att = |class: ClassId, name: &str, spec: TypeSpec, order: i32| Attribute {
        id: AttributeId::new(),
        class,
        name: name.into(),
        description: String::new(),
        spec,
        order,
        comment: String::new(),
    };
    let att_ext = att(
        c1.id,
        "bytes",
        TypeSpec {
            ty: TypeRef::External("Vec<u8>".into()),
            passing: Passing::Copy,
        },
        0,
    );
    let att_class = att(
        c1.id,
        "peer",
        TypeSpec {
            ty: TypeRef::Class(c2.id),
            passing: Passing::Reference,
        },
        1,
    );
    let att_none = att(c1.id, "free", TypeSpec::default(), 2);
    let m1 = Method {
        id: MethodId::new(),
        class: c1.id,
        name: "run".into(),
        description: "d".into(),
        order: 0,
        comment: String::new(),
    };
    let m2 = Method {
        id: MethodId::new(),
        class: c1.id,
        name: "stop".into(),
        description: String::new(),
        order: 1,
        comment: String::new(),
    };
    let m3 = Method {
        id: MethodId::new(),
        class: c2.id,
        name: "noop".into(),
        description: String::new(),
        order: 0,
        comment: String::new(),
    };
    let p1 = Parameter {
        id: ParameterId::new(),
        method: m1.id,
        name: "n".into(),
        description: String::new(),
        spec: TypeSpec {
            ty: TypeRef::External("u32".into()),
            passing: Passing::Copy,
        },
        order: 0,
        comment: String::new(),
    };
    let p2 = Parameter {
        id: ParameterId::new(),
        method: m1.id,
        name: "other".into(),
        description: String::new(),
        spec: TypeSpec {
            ty: TypeRef::Class(c2.id),
            passing: Passing::Unspecified,
        },
        order: 1,
        comment: String::new(),
    };
    let r1 = ReturnValue {
        method: m1.id,
        description: "self".into(),
        spec: TypeSpec {
            ty: TypeRef::Class(c1.id),
            passing: Passing::Reference,
        },
        comment: String::new(),
    };
    let r2 = ReturnValue {
        method: m2.id,
        description: String::new(),
        spec: TypeSpec {
            ty: TypeRef::External("()".into()),
            passing: Passing::Unspecified,
        },
        comment: String::new(),
    };
    let ids = (
        a.id,
        b.id,
        a1.id,
        c1.id,
        c2.id,
        f_enum.id,
        opt1.id,
        opt2.id,
        att_class.id,
        m1.id,
        p2.id,
        dep.id,
    );
    let entities: Vec<Entity> = vec![
        a.into(),
        b.into(),
        a1.into(),
        f_text.into(),
        f_enum.into(),
        f_own.into(),
        v_text.into(),
        v_opt.into(),
        v_own.into(),
        dep.into(),
        c1.into(),
        c2.into(),
        att_ext.into(),
        att_class.into(),
        att_none.into(),
        m1.into(),
        m2.into(),
        m3.into(),
        p1.into(),
        p2.into(),
        r1.into(),
        r2.into(),
    ];
    project.apply(&ChangeSet(
        entities.into_iter().map(Change::created).collect(),
    ));
    Sample {
        project,
        root,
        a: ids.0,
        b: ids.1,
        a1: ids.2,
        c1: ids.3,
        c2: ids.4,
        field_enum: ids.5,
        opt1: ids.6,
        opt2: ids.7,
        att_class: ids.8,
        method: ids.9,
        param: ids.10,
        dep: ids.11,
    }
}

fn create(env: &Env, project: &Project) -> Store {
    Store::create(&env.location, project).unwrap().0
}

fn rev(n: i64) -> Revision {
    Revision {
        number: n,
        updated_at_ms: 0,
    }
}

// --- Aller-retour ---

#[test]
fn roundtrip_every_entity_kind() {
    each_backend(|env| {
        let s = sample();
        let (mut store, revision) = Store::create(&env.location, &s.project).unwrap();
        assert_eq!(revision.number, 0);
        assert_eq!(store.read_project().unwrap().project, s.project);
        let (_, snapshot) = Store::open(&env.location).unwrap();
        assert_eq!(snapshot.project, s.project);
        assert_eq!(snapshot.revision, revision);
    });
}

#[test]
fn unicode_and_quotes_survive() {
    each_backend(|env| {
        let mut p = Project::new("Pro'jet \"x\" \\ ; DROP TABLE systems; -- é 日本語 🦀");
        let root = p.root();
        let mut sys = System::new(Some(root), "it's \"A\"\n\ttab", Position::default());
        sys.description = "ligne1\r\nligne2 ' \" \\ % _ ? $1 \u{1F980}".into();
        let class = Class::new(sys.id, "Ça'va", Position::default());
        let attr = Attribute {
            id: AttributeId::new(),
            class: class.id,
            name: "n".into(),
            description: String::new(),
            spec: TypeSpec {
                ty: TypeRef::External("Map<String, \"x\">".into()),
                passing: Passing::Copy,
            },
            order: i32::MIN,
            comment: String::new(),
        };
        p.apply(&ChangeSet(vec![
            Change::created(sys),
            Change::created(class),
            Change::created(attr),
        ]));
        let mut store = create(env, &p);
        assert_eq!(store.read_project().unwrap().project, p);
    });
}

// --- Écritures incrémentales ---

#[test]
fn incremental_commits_match_expected_state() {
    each_backend(|env| {
        let s = sample();
        let mut expected = s.project.clone();
        let mut store = create(env, &expected);
        let step = |store: &mut Store, cs: ChangeSet, expected: &mut Project| {
            let before = store.read_revision().unwrap();
            let c = store.commit_to_main(&cs).unwrap();
            assert_eq!(c.before, before);
            assert_eq!(c.after.number, before.number + 1);
            expected.apply(&cs);
            assert_eq!(store.read_project().unwrap().project, *expected);
            assert_eq!(Store::open(&env.location).unwrap().1.project, *expected);
        };

        // Créations : nouveau système, classe, attribut visant une classe, méthode, dépendance.
        let sys = System::new(Some(s.root), "S", Position::new(5.0, 6.0));
        let class = Class::new(sys.id, "K", Position::default());
        let attr = Attribute {
            id: AttributeId::new(),
            class: class.id,
            name: "x".into(),
            description: String::new(),
            spec: TypeSpec {
                ty: TypeRef::Class(s.c2),
                passing: Passing::Copy,
            },
            order: 0,
            comment: String::new(),
        };
        let dep2 = Dependency {
            id: DependencyId::new(),
            from: sys.id,
            to: s.b,
            description: String::new(),
            linked: Vec::new(),
        };
        let (sys_id, class_id, attr_id) = (sys.id, class.id, attr.id);
        step(
            &mut store,
            ChangeSet(vec![
                Change::created(sys),
                Change::created(class),
                Change::created(attr.clone()),
                Change::created(dep2),
            ]),
            &mut expected,
        );

        // Mises à jour : type d'attribut classe -> externe, paramètre -> non spécifié, valeur,
        // champ énumération (une option retirée, une ajoutée), position, nom.
        let mut attr2 = attr.clone();
        attr2.spec = TypeSpec {
            ty: TypeRef::External("i64".into()),
            passing: Passing::Reference,
        };
        let old_peer = s.project.attribute(s.att_class).unwrap().clone();
        let mut peer = old_peer.clone();
        peer.spec = TypeSpec::default();
        let old_param = s.project.parameter(s.param).unwrap().clone();
        let mut param = old_param.clone();
        param.spec = TypeSpec {
            ty: TypeRef::Class(s.c1),
            passing: Passing::Copy,
        };
        let old_field = s.project.metadata_field(s.field_enum).unwrap().clone();
        let new_opt = MetadataOption {
            id: MetadataOptionId::new(),
            label: "Gamma".into(),
        };
        let mut field = old_field.clone();
        field.kind = MetadataKind::Enumeration(vec![
            new_opt.clone(),
            MetadataOption {
                id: s.opt2,
                label: "Beta2".into(),
            },
        ]);
        let old_val = s
            .project
            .metadata_value(s.a1, s.field_enum)
            .unwrap()
            .clone();
        let mut val = old_val.clone();
        val.content = MetadataContent::Option(new_opt.id);
        let old_sys = expected.system(s.a).unwrap().clone();
        let mut sys_a = old_sys.clone();
        sys_a.name = "A renommé".into();
        sys_a.position = Position::new(9.0, 9.5);
        step(
            &mut store,
            ChangeSet(vec![
                Change::updated(attr, attr2),
                Change::updated(old_peer, peer),
                Change::updated(old_param, param),
                Change::updated(old_field, field),
                Change::updated(old_val, val),
                Change::updated(old_sys, sys_a),
            ]),
            &mut expected,
        );
        let _ = s.opt1;

        // Suppressions, enfants avant parents.
        let dep = expected.dependency(s.dep).unwrap().clone();
        let ret = expected.return_value(s.method).unwrap().clone();
        let params: Vec<_> = expected
            .parameters_of(s.method)
            .into_iter()
            .cloned()
            .collect();
        let method = expected.method(s.method).unwrap().clone();
        let mut cs: Vec<Change> = vec![Change::deleted(dep), Change::deleted(ret)];
        cs.extend(params.into_iter().map(Change::deleted));
        cs.push(Change::deleted(method));
        cs.push(Change::deleted(
            expected.attribute(attr_id).unwrap().clone(),
        ));
        cs.push(Change::deleted(expected.class(class_id).unwrap().clone()));
        // Dépendance vers sys_id : supprimée avant le système.
        let dep_sys: Vec<_> = expected
            .dependencies()
            .filter(|d| d.from == sys_id)
            .cloned()
            .collect();
        cs.extend(dep_sys.into_iter().map(Change::deleted));
        cs.push(Change::deleted(expected.system(sys_id).unwrap().clone()));
        step(&mut store, ChangeSet(cs), &mut expected);
    });
}

#[test]
fn revision_semantics() {
    each_backend(|env| {
        let s = sample();
        let (mut store, created) = Store::create(&env.location, &s.project).unwrap();
        // Vide : rien n'est écrit.
        let c = store.commit_to_main(&ChangeSet::default()).unwrap();
        assert_eq!((c.before, c.after), (created, created));
        assert_eq!(store.read_revision().unwrap(), created);
        // Non vide : +1, horloge jamais en arrière.
        let mut a1 = s.project.system(s.a1).unwrap().clone();
        let old = a1.clone();
        a1.name = "x".into();
        let c = store
            .commit_to_main(&ChangeSet(vec![Change::updated(old, a1)]))
            .unwrap();
        assert_eq!(c.before, created);
        assert_eq!(c.after.number, 1);
        assert!(c.after.updated_at_ms >= created.updated_at_ms);
        assert_eq!(store.read_revision().unwrap(), c.after);
        assert_eq!(store.read_project().unwrap().revision, c.after);
    });
}

#[test]
fn two_stores_see_each_other() {
    each_backend(|env| {
        let s = sample();
        let mut a = create(env, &s.project);
        let (mut b, snap) = Store::open(&env.location).unwrap();
        assert_eq!(snap.revision.number, 0);
        let old = s.project.system(s.b).unwrap().clone();
        let mut new = old.clone();
        new.name = "renommé par A".into();
        let ca = a
            .commit_to_main(&ChangeSet(vec![Change::updated(old, new.clone())]))
            .unwrap();
        assert_eq!(b.read_revision().unwrap(), ca.after);
        let loaded = b.read_project().unwrap();
        assert_eq!(loaded.revision, ca.after);
        assert_eq!(loaded.project.system(s.b).unwrap(), &new);
        // B écrit à son tour : sa révision « avant » est celle de A.
        let old2 = s.project.system(s.a1).unwrap().clone();
        let mut new2 = old2.clone();
        new2.name = "par B".into();
        let cb = b
            .commit_to_main(&ChangeSet(vec![Change::updated(old2, new2)]))
            .unwrap();
        assert_eq!(cb.before, ca.after);
        assert_eq!(a.read_revision().unwrap(), cb.after);
    });
}

#[test]
fn commit_expecting_refuses_stale_revision() {
    each_backend(|env| {
        let s = sample();
        let (mut app, created) = Store::create(&env.location, &s.project).unwrap();
        let (mut ai, _) = Store::open(&env.location).unwrap();
        let rename = |n: &str, id: SystemId, p: &Project| {
            let old = p.system(id).unwrap().clone();
            let mut new = old.clone();
            new.name = n.into();
            ChangeSet(vec![Change::updated(old, new)])
        };
        // L'application écrit : l'IA, qui attend toujours la révision de départ, est refusée.
        let ca = app.commit_to_main(&rename("app", s.b, &s.project)).unwrap();
        match ai.commit_at_revision(created, &rename("ia", s.a1, &s.project)) {
            Err(StoreError::Stale { current }) => assert_eq!(current, ca.after),
            other => panic!("Stale attendu : {other:?}"),
        }
        // Rien n'a été écrit.
        let snap = ai.read_project().unwrap();
        assert_eq!(snap.revision, ca.after);
        assert_eq!(snap.project.system(s.a1).unwrap().name, "A1");
        // Même chose avec un ChangeSet vide.
        assert!(matches!(
            ai.commit_at_revision(created, &ChangeSet::default()),
            Err(StoreError::Stale { .. })
        ));
        // À jour : accepté (seul le numéro compte), et vide = before == after.
        let ok = ai
            .commit_at_revision(rev(ca.after.number), &rename("ia", s.a1, &s.project))
            .unwrap();
        assert_eq!(
            (ok.before, ok.after.number),
            (ca.after, ca.after.number + 1)
        );
        let empty = app
            .commit_at_revision(rev(ok.after.number), &ChangeSet::default())
            .unwrap();
        assert_eq!((empty.before, empty.after), (ok.after, ok.after));
        // Les deux avancent à tour de rôle sans perdre d'écriture.
        let again = app
            .commit_at_revision(rev(ok.after.number), &rename("app2", s.b, &s.project))
            .unwrap();
        assert_eq!(again.after.number, ok.after.number + 1);
    });
}

#[test]
fn concurrent_commit_expecting_has_one_winner() {
    each_backend(|env| {
        let s = sample();
        let (mut first, created) = Store::create(&env.location, &s.project).unwrap();
        let (mut second, _) = Store::open(&env.location).unwrap();
        let cs = |n: &str| {
            let old = s.project.system(s.b).unwrap().clone();
            let mut new = old.clone();
            new.name = n.into();
            ChangeSet(vec![Change::updated(old, new)])
        };
        let (cs1, cs2) = (cs("un"), cs("deux"));
        let h1 = std::thread::spawn(move || {
            first
                .commit_at_revision(created, &cs1)
                .map(|c| c.after.number)
        });
        let h2 = std::thread::spawn(move || {
            second
                .commit_at_revision(created, &cs2)
                .map(|c| c.after.number)
        });
        let results = [h1.join().unwrap(), h2.join().unwrap()];
        let wins = results.iter().filter(|r| r.is_ok()).count();
        let stale = results
            .iter()
            .filter(|r| matches!(r, Err(StoreError::Stale { .. })))
            .count();
        assert_eq!((wins, stale), (1, 1), "{results:?}");
        assert_eq!(Store::open(&env.location).unwrap().1.revision.number, 1);
    });
}

// --- Erreurs et concurrence ---

#[test]
fn open_and_create_errors() {
    each_backend(|env| {
        assert!(matches!(
            Store::open(&env.location),
            Err(StoreError::NotAProject)
        ));
        let s = sample();
        create(env, &s.project);
        assert!(matches!(
            Store::create(&env.location, &s.project),
            Err(StoreError::AlreadyExists)
        ));
        // Le projet existant est intact.
        assert_eq!(Store::open(&env.location).unwrap().1.project, s.project);
    });
}

#[test]
fn newer_schema_is_refused() {
    each_backend(|env| {
        create(env, &sample().project);
        env.raw("UPDATE schema_version SET version = 99");
        match Store::open(&env.location) {
            Err(StoreError::NewerSchema { found }) => assert_eq!(found, 99),
            other => panic!("NewerSchema attendu : {other:?}"),
        }
    });
}

#[test]
fn failed_change_rolls_back_everything() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let before = store.read_project().unwrap();
        let good = Class::new(s.a, "Bonne", Position::default());
        let orphan = Class::new(SystemId::new(), "Orpheline", Position::default());
        let r = store.commit_to_main(&ChangeSet(vec![
            Change::created(good),
            Change::created(orphan),
        ]));
        assert!(matches!(r, Err(StoreError::Conflict(_))), "{r:?}");
        let after = store.read_project().unwrap();
        assert_eq!(after.project, before.project);
        assert_eq!(after.revision, before.revision);
        // Le Store reste utilisable.
        let ok = Class::new(s.a, "Ok", Position::default());
        store
            .commit_to_main(&ChangeSet(vec![Change::created(ok)]))
            .unwrap();
    });
}

#[test]
fn writes_against_entities_deleted_elsewhere() {
    each_backend(|env| {
        let s = sample();
        let mut a = create(env, &s.project);
        let (mut b, _) = Store::open(&env.location).unwrap();

        // A supprime la classe C2 (et ce qui la porte), B (périmé) agit encore dessus.
        let mut p = s.project.clone();
        let mut dels = vec![];
        for att in p.attributes_of(s.c2).into_iter().cloned() {
            dels.push(Change::deleted(att));
        }
        // La méthode de C2 n'a ni paramètre ni retour ; on met d'abord à jour ce qui visait C2.
        let peer = p.attribute(s.att_class).unwrap().clone();
        let mut peer2 = peer.clone();
        peer2.spec = TypeSpec::default();
        let par = p.parameter(s.param).unwrap().clone();
        let mut par2 = par.clone();
        par2.spec = TypeSpec::default();
        let m3: Vec<_> = p.methods_of(s.c2).into_iter().cloned().collect();
        let mut cs = vec![Change::updated(peer, peer2), Change::updated(par, par2)];
        cs.extend(dels);
        cs.extend(m3.into_iter().map(Change::deleted));
        let c2 = p.class(s.c2).unwrap().clone();
        cs.push(Change::deleted(c2.clone()));
        let cs = ChangeSet(cs);
        a.commit_to_main(&cs).unwrap();
        p.apply(&cs);

        // Mise à jour d'une entité disparue : conflit, pas de résurrection.
        let mut renamed = c2.clone();
        renamed.name = "tard".into();
        let r = b.commit_to_main(&ChangeSet(vec![Change::updated(c2.clone(), renamed)]));
        assert!(matches!(r, Err(StoreError::Conflict(_))), "{r:?}");
        // Création sous un parent disparu : conflit.
        let att = Attribute {
            id: AttributeId::new(),
            class: s.c2,
            name: "n".into(),
            description: String::new(),
            spec: TypeSpec::default(),
            order: 0,
            comment: String::new(),
        };
        let r = b.commit_to_main(&ChangeSet(vec![Change::created(att)]));
        assert!(matches!(r, Err(StoreError::Conflict(_))), "{r:?}");
        // Type visant la classe disparue : conflit (clé étrangère différée, vérifiée au commit).
        let mut p2 = p.attribute(s.att_class).unwrap().clone();
        let old = p2.clone();
        p2.spec = TypeSpec {
            ty: TypeRef::Class(s.c2),
            passing: Passing::Copy,
        };
        let r = b.commit_to_main(&ChangeSet(vec![Change::updated(old, p2)]));
        assert!(matches!(r, Err(StoreError::Conflict(_))), "{r:?}");
        // Supprimer ce qui n'existe plus : succès (idempotent).
        b.commit_to_main(&ChangeSet(vec![Change::deleted(c2)]))
            .unwrap();
        assert_eq!(b.read_project().unwrap().project, p);
    });
}

#[test]
fn deleting_a_system_removes_what_another_session_added_inside() {
    each_backend(|env| {
        let s = sample();
        let mut a = create(env, &s.project);
        let (mut b, _) = Store::open(&env.location).unwrap();
        // B ajoute une classe dans B-système ; A (qui l'ignore) supprime le système.
        let extra = Class::new(s.b, "Extra", Position::default());
        b.commit_to_main(&ChangeSet(vec![Change::created(extra.clone())]))
            .unwrap();
        let mut cs = vec![Change::deleted(
            s.project.dependency(s.dep).unwrap().clone(),
        )];
        // Ce que A sait de B-système : la classe C2 et sa méthode, à supprimer avant le système.
        for m in s.project.methods_of(s.c2) {
            cs.push(Change::deleted(m.clone()));
        }
        let peer = s.project.attribute(s.att_class).unwrap().clone();
        let mut peer2 = peer.clone();
        peer2.spec = TypeSpec::default();
        let par = s.project.parameter(s.param).unwrap().clone();
        let mut par2 = par.clone();
        par2.spec = TypeSpec::default();
        cs.insert(0, Change::updated(par, par2));
        cs.insert(0, Change::updated(peer, peer2));
        cs.push(Change::deleted(s.project.class(s.c2).unwrap().clone()));
        cs.push(Change::deleted(s.project.system(s.b).unwrap().clone()));
        a.commit_to_main(&ChangeSet(cs)).unwrap();
        let loaded = a.read_project().unwrap().project;
        assert!(loaded.system(s.b).is_none());
        assert!(loaded.class(extra.id).is_none(), "cascade : base cohérente");
        assert!(loaded.classes().all(|c| loaded.system(c.system).is_some()));
    });
}

#[test]
fn duplicate_dependency_keeps_the_existing_one() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let twin = Dependency {
            id: DependencyId::new(),
            from: s.a,
            to: s.b,
            description: "doublon".into(),
            linked: Vec::new(),
        };
        store
            .commit_to_main(&ChangeSet(vec![Change::created(twin)]))
            .unwrap();
        let deps: Vec<_> = store
            .read_project()
            .unwrap()
            .project
            .dependencies()
            .cloned()
            .collect();
        assert_eq!(deps.len(), 1);
        assert_eq!(deps[0].id, s.dep);
        assert_eq!(deps[0].description, "A appelle B");
    });
}

#[test]
fn deleting_a_class_frees_the_types_that_target_it() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        // Un autre poste supprime C2 sans connaître les attributs qui le visent.
        let c2 = s.project.class(s.c2).unwrap().clone();
        let mut cs: Vec<Change> = s
            .project
            .methods_of(s.c2)
            .into_iter()
            .cloned()
            .map(Change::deleted)
            .collect();
        cs.push(Change::deleted(c2));
        store.commit_to_main(&ChangeSet(cs)).unwrap();
        let p = store.read_project().unwrap().project;
        // Comme `Command::Delete` : le nom du type est gardé.
        let name = TypeRef::External("C2".into());
        assert_eq!(p.attribute(s.att_class).unwrap().spec.ty, name);
        assert_eq!(p.parameter(s.param).unwrap().spec.ty, name);
    });
}

#[test]
fn type_cycle_in_one_change_set_is_accepted() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let k1 = Class::new(s.a, "K1", Position::default());
        let k2 = Class::new(s.a, "K2", Position::default());
        let mk = |class: ClassId, to: ClassId| Attribute {
            id: AttributeId::new(),
            class,
            name: "x".into(),
            description: String::new(),
            spec: TypeSpec {
                ty: TypeRef::Class(to),
                passing: Passing::Unspecified,
            },
            order: 0,
            comment: String::new(),
        };
        // L'attribut de K1 vise K2, créé plus tard dans le même ChangeSet.
        let cs = ChangeSet(vec![
            Change::created(k1.clone()),
            Change::created(mk(k1.id, k2.id)),
            Change::created(k2.clone()),
            Change::created(mk(k2.id, k1.id)),
        ]);
        store.commit_to_main(&cs).unwrap();
        let mut expected = s.project.clone();
        expected.apply(&cs);
        assert_eq!(store.read_project().unwrap().project, expected);
    });
}

#[test]
fn enumeration_option_removal_rules() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let old_field = s.project.metadata_field(s.field_enum).unwrap().clone();
        let old_val = s
            .project
            .metadata_value(s.a1, s.field_enum)
            .unwrap()
            .clone(); // vise opt1
        let mut field = old_field.clone();
        field.kind = MetadataKind::Enumeration(vec![MetadataOption {
            id: s.opt2,
            label: "Beta".into(),
        }]);
        // Retirer une option encore utilisée : conflit, rien d'écrit.
        let r = store.commit_to_main(&ChangeSet(vec![Change::updated(
            old_field.clone(),
            field.clone(),
        )]));
        assert!(matches!(r, Err(StoreError::Conflict(_))), "{r:?}");
        assert_eq!(store.read_project().unwrap().project, s.project);
        // Le même retrait, avec la valeur déplacée dans le même ChangeSet (peu importe l'ordre).
        let mut val = old_val.clone();
        val.content = MetadataContent::Option(s.opt2);
        let cs = ChangeSet(vec![
            Change::updated(old_field, field),
            Change::updated(old_val, val),
        ]);
        store.commit_to_main(&cs).unwrap();
        let mut expected = s.project.clone();
        expected.apply(&cs);
        assert_eq!(store.read_project().unwrap().project, expected);
    });
}

// --- Spécifique SQLite ---

fn sqlite_path(env: &Env) -> std::path::PathBuf {
    match &env.location {
        Location::Sqlite(p) => p.clone(),
        Location::Postgres(_) => unreachable!(),
    }
}

#[test]
fn sqlite_open_never_creates_a_file() {
    let env = Env::sqlite();
    let path = sqlite_path(&env);
    assert!(matches!(
        Store::open(&env.location),
        Err(StoreError::NotAProject)
    ));
    assert!(!path.exists());
    assert_eq!(fs::read_dir(env.dir.path()).unwrap().count(), 0);
}

#[test]
fn sqlite_foreign_files_are_never_touched() {
    let env = Env::sqlite();
    let path = sqlite_path(&env);
    // Fichier quelconque.
    fs::write(&path, b"ceci n'est pas une base SQLite, loin de la").unwrap();
    assert!(matches!(
        Store::open(&env.location),
        Err(StoreError::NotAProject)
    ));
    assert!(matches!(
        Store::create(&env.location, &Project::new("x")),
        Err(StoreError::AlreadyExists)
    ));
    assert_eq!(
        fs::read(&path).unwrap(),
        b"ceci n'est pas une base SQLite, loin de la"
    );
    // Base SQLite d'une autre application.
    fs::remove_file(&path).unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE autre (x); INSERT INTO autre VALUES (1);")
        .unwrap();
    let bytes = fs::read(&path).unwrap();
    assert!(matches!(
        Store::open(&env.location),
        Err(StoreError::NotAProject)
    ));
    assert!(matches!(
        Store::create(&env.location, &Project::new("x")),
        Err(StoreError::AlreadyExists)
    ));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    // Fichier vide : accepté.
    fs::remove_file(&path).unwrap();
    fs::write(&path, b"").unwrap();
    assert!(matches!(
        Store::open(&env.location),
        Err(StoreError::NotAProject)
    ));
    Store::create(&env.location, &Project::new("x")).unwrap();
}

#[test]
fn sqlite_uses_wal_and_foreign_keys() {
    let env = Env::sqlite();
    let mut store = create(&env, &Project::new("x"));
    let conn = rusqlite::Connection::open(sqlite_path(&env)).unwrap();
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    // Clés étrangères actives côté Store : un parent inconnu est refusé.
    let orphan = Class::new(SystemId::new(), "o", Position::default());
    assert!(
        store
            .commit_to_main(&ChangeSet(vec![Change::created(orphan)]))
            .is_err()
    );
}

// --- Divers ---

#[test]
fn unreachable_postgres_fails_fast_with_an_error() {
    let cfg = PostgresConfig {
        host: "127.0.0.1".into(),
        port: 1,
        database: "x".into(),
        user: "u".into(),
        password: "p".into(),
        tls: false,
    };
    let started = std::time::Instant::now();
    assert!(Store::open(&Location::Postgres(cfg.clone())).is_err());
    assert!(Store::create(&Location::Postgres(cfg), &Project::new("x")).is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}

#[test]
fn postgres_reconnects_after_the_connection_is_cut() {
    let Some(env) = Env::postgres() else {
        eprintln!("ARCHIBALD_TEST_POSTGRES absent : test ignoré");
        return;
    };
    let s = sample();
    let mut store = create(&env, &s.project);
    let before = store.read_revision().unwrap();
    let pg = env.pg.as_ref().unwrap();
    let mut admin = pg.admin.connect(postgres::NoTls).unwrap();
    // Sans attendre ensuite : la coupure peut arriver avant la requête suivante, ou pendant.
    let mut cut = || {
        let cut = admin.query(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
             WHERE datname = $1 AND application_name = 'archibald'",
            &[&pg.name],
        );
        assert!(!cut.unwrap().is_empty());
    };
    cut();
    assert_eq!(store.read_revision().unwrap(), before);
    cut();
    assert_eq!(store.read_project().unwrap().revision, before);
    cut();
    let written = store
        .commit_to_main(&rename(&s.project, s.a, "Après la coupure"))
        .unwrap();
    assert_eq!(written.before, before);
    assert_eq!(store.history(None, 10).unwrap().len(), 1);
}

// --- Historique et transactions ---

fn sig(author: &str, by_ai: bool, message: &str) -> Signature {
    Signature {
        author: author.into(),
        by_ai,
        message: message.into(),
    }
}

fn rename(p: &Project, id: SystemId, name: &str) -> ChangeSet {
    let old = p.system(id).unwrap().clone();
    let mut new = old.clone();
    new.name = name.into();
    ChangeSet(vec![Change::updated(old, new)])
}

#[test]
fn every_write_leaves_a_history_entry() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        assert!(store.history(None, 10).unwrap().is_empty());
        let c1 = store
            .commit_to_main(&rename(&s.project, s.a, "un"))
            .unwrap();
        let cs2 = rename(&s.project, s.b, "deux");
        let c2 = store
            .commit_signed(Some(c1.after), &cs2, &sig("Claude", true, "renomme B"))
            .unwrap();
        // Un ChangeSet vide n'ajoute rien.
        store.commit_to_main(&ChangeSet::default()).unwrap();
        let log = store.history(None, 10).unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].revision, Some(c2.after.number));
        assert_eq!(log[0].signature, sig("Claude", true, "renomme B"));
        assert_eq!(log[0].changes, cs2);
        assert_eq!(log[0].transaction, None);
        assert_eq!(log[0].created_at_ms, c2.after.updated_at_ms);
        assert_eq!(log[1].revision, Some(c1.after.number));
        assert_eq!(log[1].signature, Signature::default());
        // Pagination.
        let page = store.history(Some(c2.after.number), 10).unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].revision, Some(c1.after.number));
        assert_eq!(store.history(None, 1).unwrap().len(), 1);
        assert!(store.history(Some(c1.after.number), 10).unwrap().is_empty());
        // commit_signed refuse une révision périmée, sans écrire.
        let r = store.commit_signed(Some(c1.after), &cs2, &sig("x", false, ""));
        assert!(matches!(r, Err(StoreError::Stale { .. })));
        assert_eq!(store.history(None, 10).unwrap().len(), 2);
    });
}

#[test]
fn pulse_reads_both_counters() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let p0 = store.read_change_counters().unwrap();
        assert_eq!((p0.revision.number, p0.transactions), (0, 0));
        store.commit_to_main(&rename(&s.project, s.a, "x")).unwrap();
        let p1 = store.read_change_counters().unwrap();
        assert_eq!((p1.revision.number, p1.transactions), (1, 0));
        let tx = store
            .begin_transaction(&sig("Claude", true, "t"))
            .unwrap()
            .transaction;
        assert_eq!(store.read_change_counters().unwrap().transactions, 1);
        store
            .commit_to_transaction(
                tx.id,
                0,
                &rename(&s.project, s.b, "y"),
                &sig("Claude", true, ""),
            )
            .unwrap();
        assert_eq!(store.read_change_counters().unwrap().transactions, 2);
        // Un commit vide dans la transaction ne change rien.
        store
            .commit_to_transaction(tx.id, 1, &ChangeSet::default(), &sig("Claude", true, ""))
            .unwrap();
        assert_eq!(store.read_change_counters().unwrap().transactions, 2);
        store.submit_transaction(tx.id).unwrap();
        store.discard_transaction(tx.id).unwrap();
        let p = store.read_change_counters().unwrap();
        assert_eq!((p.revision.number, p.transactions), (1, 4));
    });
}

/// Le projet de départ tenait dans une seule valeur, en clair : au-delà de 64 Mo, plus personne ne
/// pouvait ouvrir de transaction, et chacune ajoutait au fichier une copie du projet.
#[test]
fn a_transaction_opens_on_a_huge_project_and_stays_small() {
    let env = Env::sqlite();
    let mut project = Project::new("Énorme");
    let long = "Une description bien trop longue. ".repeat(30_000);
    let systems = (0..70).map(|i| {
        let mut system = System::new(Some(project.root()), format!("S{i}"), Position::default());
        system.description.clone_from(&long);
        Change::created(system)
    });
    let created = ChangeSet(systems.collect());
    project.apply(&created);
    let mut store = create(&env, &project);
    let size = || {
        fs::metadata(env.dir.path().join("project.archibald"))
            .unwrap()
            .len()
    };
    env.raw("PRAGMA wal_checkpoint(TRUNCATE)");
    let before = size();
    let by = sig("Claude", true, "essai");
    let id = store.begin_transaction(&by).unwrap().transaction.id;
    assert_eq!(store.read_transaction(id).unwrap().base, project);
    env.raw("PRAGMA wal_checkpoint(TRUNCATE)");
    assert!(size() < before + before / 10, "{before} -> {}", size());
}

#[test]
fn transaction_is_isolated_and_consistent() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let begun = store
            .begin_transaction(&sig("Claude", true, "refactor"))
            .unwrap();
        assert_eq!(begun.transaction.status, TransactionStatus::Open);
        assert_eq!(begun.transaction.commits, 0);
        assert_eq!(begun.transaction.base.number, 0);
        assert_eq!(begun.base, s.project);
        assert_eq!(begun.project, s.project);
        let id = begun.transaction.id;
        let cs = rename(&s.project, s.a, "dans la transaction");
        let t = store
            .commit_to_transaction(id, 0, &cs, &sig("Claude", true, "renomme"))
            .unwrap();
        assert_eq!((t.commits, t.status), (1, TransactionStatus::Open));
        // La version principale n'a pas bougé.
        let main = store.read_project().unwrap();
        assert_eq!(main.project, s.project);
        assert_eq!(main.revision.number, 0);
        assert!(store.history(None, 10).unwrap().is_empty());
        // Même si la version principale avance, la transaction garde sa base.
        store
            .commit_to_main(&rename(&s.project, s.b, "principale"))
            .unwrap();
        let snap = store.read_transaction(id).unwrap();
        assert_eq!(snap.base, s.project);
        assert_eq!(
            snap.project.system(s.a).unwrap().name,
            "dans la transaction"
        );
        assert_eq!(snap.project.system(s.b).unwrap().name, "B");
        let mut rebuilt = snap.base.clone();
        rebuilt.apply(&snap.changes);
        assert_eq!(rebuilt, snap.project);
        assert_eq!(snap.changes, cs);
        // Journal de la transaction.
        let log = store.read_transaction_commits(id).unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].signature, sig("Claude", true, "renomme"));
        assert_eq!((log[0].revision, log[0].transaction), (None, Some(id)));
        assert_eq!(log[0].changes, cs);
    });
}

#[test]
fn two_authors_in_one_transaction() {
    each_backend(|env| {
        let s = sample();
        let mut ai = create(env, &s.project);
        let (mut user, _) = Store::open(&env.location).unwrap();
        let id = ai
            .begin_transaction(&sig("Claude", true, "t"))
            .unwrap()
            .transaction
            .id;
        ai.commit_to_transaction(
            id,
            0,
            &rename(&s.project, s.a, "ia"),
            &sig("Claude", true, "1"),
        )
        .unwrap();
        // L'utilisateur croit encore à 0 commit : refusé, avec l'état courant.
        match user.commit_to_transaction(
            id,
            0,
            &rename(&s.project, s.b, "moi"),
            &sig("Moi", false, "2"),
        ) {
            Err(StoreError::TransactionStale { current }) => assert_eq!(current.commits, 1),
            other => panic!("TransactionStale attendu : {other:?}"),
        }
        user.commit_to_transaction(
            id,
            1,
            &rename(&s.project, s.b, "moi"),
            &sig("Moi", false, "2"),
        )
        .unwrap();
        let log = user.read_transaction_commits(id).unwrap();
        let who: Vec<_> = log
            .iter()
            .map(|c| (c.signature.author.as_str(), c.signature.by_ai))
            .collect();
        assert_eq!(who, [("Claude", true), ("Moi", false)]);
        let snap = ai.read_transaction(id).unwrap();
        assert_eq!(snap.project.system(s.a).unwrap().name, "ia");
        assert_eq!(snap.project.system(s.b).unwrap().name, "moi");
    });
}

#[test]
fn apply_writes_main_and_closes_the_transaction() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let id = store
            .begin_transaction(&sig("Claude", true, "Titre"))
            .unwrap()
            .transaction
            .id;
        let cs = rename(&s.project, s.a, "appliqué");
        store
            .commit_to_transaction(id, 0, &cs, &sig("Claude", true, ""))
            .unwrap();
        store.submit_transaction(id).unwrap();
        let rev = store.read_revision().unwrap();
        let c = store
            .apply_transaction(id, 1, rev, &cs, &sig("Moi", false, ""))
            .unwrap();
        assert_eq!((c.before, c.after.number), (rev, 1));
        let snap = store.read_project().unwrap();
        assert_eq!(snap.project.system(s.a).unwrap().name, "appliqué");
        let log = store.history(None, 5).unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].transaction, Some(id));
        assert_eq!(log[0].revision, Some(1));
        assert_eq!(
            log[0].signature,
            sig("Moi", false, "Titre"),
            "message vide = titre"
        );
        assert_eq!(log[0].changes, cs);
        let t = store.list_transactions(true).unwrap();
        assert_eq!(t[0].status, TransactionStatus::Applied);
        // Terminée : plus aucune écriture.
        assert!(matches!(
            store.commit_to_transaction(id, 1, &cs, &sig("x", false, "")),
            Err(StoreError::TransactionClosed)
        ));
        assert!(matches!(
            store.submit_transaction(id),
            Err(StoreError::TransactionClosed)
        ));
        assert!(matches!(
            store.discard_transaction(id),
            Err(StoreError::TransactionClosed)
        ));
        assert!(matches!(
            store.apply_transaction(id, 1, c.after, &cs, &sig("x", false, "")),
            Err(StoreError::TransactionClosed)
        ));
    });
}

#[test]
fn apply_refuses_when_either_side_moved() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let (mut other, _) = Store::open(&env.location).unwrap();
        let id = store
            .begin_transaction(&sig("Claude", true, "t"))
            .unwrap()
            .transaction
            .id;
        let cs = rename(&s.project, s.a, "x");
        store
            .commit_to_transaction(id, 0, &cs, &sig("Claude", true, ""))
            .unwrap();
        let rev0 = store.read_revision().unwrap();
        // La version principale bouge.
        let moved = other
            .commit_to_main(&rename(&s.project, s.b, "ailleurs"))
            .unwrap();
        match store.apply_transaction(id, 1, rev0, &cs, &sig("Moi", false, "")) {
            Err(StoreError::Stale { current }) => assert_eq!(current, moved.after),
            other => panic!("Stale attendu : {other:?}"),
        }
        // La transaction bouge.
        other
            .commit_to_transaction(
                id,
                1,
                &rename(&s.project, s.a1, "y"),
                &sig("Moi", false, ""),
            )
            .unwrap();
        match store.apply_transaction(id, 1, moved.after, &cs, &sig("Moi", false, "")) {
            Err(StoreError::TransactionStale { current }) => assert_eq!(current.commits, 2),
            other => panic!("TransactionStale attendu : {other:?}"),
        }
        // Rien n'a été écrit, la transaction est toujours ouverte.
        assert_eq!(store.read_revision().unwrap(), moved.after);
        assert_eq!(store.list_transactions(false).unwrap().len(), 1);
        // Refait sur l'état courant : réussit.
        let c = store
            .apply_transaction(id, 2, moved.after, &cs, &sig("Moi", false, ""))
            .unwrap();
        assert_eq!(c.after.number, moved.after.number + 1);
    });
}

#[test]
fn apply_with_empty_merge_only_closes() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let id = store
            .begin_transaction(&sig("Claude", true, "t"))
            .unwrap()
            .transaction
            .id;
        store
            .commit_to_transaction(
                id,
                0,
                &rename(&s.project, s.a, "x"),
                &sig("Claude", true, ""),
            )
            .unwrap();
        let rev = store.read_revision().unwrap();
        let c = store
            .apply_transaction(id, 1, rev, &ChangeSet::default(), &sig("Moi", false, ""))
            .unwrap();
        assert_eq!((c.before, c.after), (rev, rev));
        assert_eq!(store.read_revision().unwrap(), rev);
        assert!(store.history(None, 5).unwrap().is_empty());
        assert_eq!(
            store.list_transactions(true).unwrap()[0].status,
            TransactionStatus::Applied
        );
    });
}

#[test]
fn failure_in_the_middle_of_apply_changes_nothing() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let id = store
            .begin_transaction(&sig("Claude", true, "t"))
            .unwrap()
            .transaction
            .id;
        store
            .commit_to_transaction(
                id,
                0,
                &rename(&s.project, s.a, "x"),
                &sig("Claude", true, ""),
            )
            .unwrap();
        let before_pulse = store.read_change_counters().unwrap();
        let mut merged = rename(&s.project, s.a, "x");
        merged.0.push(Change::created(Class::new(
            SystemId::new(),
            "orpheline",
            Position::default(),
        )));
        let r = store.apply_transaction(
            id,
            1,
            before_pulse.revision,
            &merged,
            &sig("Moi", false, ""),
        );
        assert!(matches!(r, Err(StoreError::Conflict(_))), "{r:?}");
        assert_eq!(store.read_change_counters().unwrap(), before_pulse);
        assert_eq!(store.read_project().unwrap().project, s.project);
        assert!(store.history(None, 5).unwrap().is_empty());
        let t = &store.list_transactions(false).unwrap()[0];
        assert_eq!((t.status, t.commits), (TransactionStatus::Open, 1));
    });
}

#[test]
fn discard_keeps_content_and_listing_orders_by_recent_change() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let t1 = store
            .begin_transaction(&sig("A", false, "premiere"))
            .unwrap()
            .transaction
            .id;
        let t2 = store
            .begin_transaction(&sig("B", true, "seconde"))
            .unwrap()
            .transaction
            .id;
        let ids =
            |v: Vec<archibald_store::Transaction>| v.into_iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(ids(store.list_transactions(false).unwrap()), [t2, t1]);
        store
            .commit_to_transaction(t1, 0, &rename(&s.project, s.a, "z"), &sig("A", false, ""))
            .unwrap();
        assert_eq!(ids(store.list_transactions(false).unwrap()), [t1, t2]);
        let d = store.discard_transaction(t1).unwrap();
        assert_eq!(d.status, TransactionStatus::Discarded);
        assert_eq!(ids(store.list_transactions(false).unwrap()), [t2]);
        assert_eq!(ids(store.list_transactions(true).unwrap()), [t1, t2]);
        // Contenu toujours consultable.
        let snap = store.read_transaction(t1).unwrap();
        assert_eq!(snap.transaction.status, TransactionStatus::Discarded);
        assert_eq!(snap.project.system(s.a).unwrap().name, "z");
        assert_eq!(store.read_transaction_commits(t1).unwrap().len(), 1);
        assert!(matches!(
            store.commit_to_transaction(t1, 1, &rename(&s.project, s.a, "w"), &sig("A", false, "")),
            Err(StoreError::TransactionClosed)
        ));
        // Un commit dans une transaction soumise la rouvre.
        store.submit_transaction(t2).unwrap();
        let t = store
            .commit_to_transaction(t2, 0, &rename(&s.project, s.b, "q"), &sig("B", true, ""))
            .unwrap();
        assert_eq!(t.status, TransactionStatus::Open);
    });
}

#[test]
fn unknown_transaction_is_reported() {
    each_backend(|env| {
        let mut store = create(env, &sample().project);
        let id = TransactionId(uuid::Uuid::now_v7());
        let any = ChangeSet::default();
        assert!(matches!(
            store.read_transaction(id),
            Err(StoreError::TransactionNotFound)
        ));
        assert!(matches!(
            store.read_transaction_commits(id),
            Err(StoreError::TransactionNotFound)
        ));
        assert!(matches!(
            store.commit_to_transaction(id, 0, &any, &Signature::default()),
            Err(StoreError::TransactionNotFound)
        ));
        assert!(matches!(
            store.submit_transaction(id),
            Err(StoreError::TransactionNotFound)
        ));
        assert!(matches!(
            store.discard_transaction(id),
            Err(StoreError::TransactionNotFound)
        ));
        let rev = store.read_revision().unwrap();
        assert!(matches!(
            store.apply_transaction(id, 0, rev, &any, &Signature::default()),
            Err(StoreError::TransactionNotFound)
        ));
    });
}

#[test]
fn damaged_json_is_corrupt_not_a_panic() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let id = store
            .begin_transaction(&sig("A", false, "t"))
            .unwrap()
            .transaction
            .id;
        store
            .commit_to_transaction(id, 0, &rename(&s.project, s.a, "x"), &sig("A", false, ""))
            .unwrap();
        store.commit_to_main(&rename(&s.project, s.b, "y")).unwrap();
        env.raw("UPDATE transaction_snapshots SET entities = 'pas du json'");
        assert!(matches!(
            store.read_transaction(id),
            Err(StoreError::Corrupt(_))
        ));
        // Les listes ne lisent pas les instantanés : elles marchent encore.
        assert_eq!(store.list_transactions(true).unwrap().len(), 1);
        assert_eq!(store.history(None, 5).unwrap().len(), 1);
        env.raw("UPDATE commits SET changes = '{\"x\":'");
        assert!(matches!(
            store.history(None, 5),
            Err(StoreError::Corrupt(_))
        ));
        assert!(matches!(
            store.read_transaction_commits(id),
            Err(StoreError::Corrupt(_))
        ));
    });
}

// --- Postes qui écrivent sans s'être rechargés ---

/// Rejoue l'historique depuis `start` : chaque entrée doit décrire ce qui s'est vraiment passé.
fn replay_history(store: &mut Store, start: &Project) -> Project {
    let mut project = start.clone();
    for commit in store.history(None, usize::MAX).unwrap().iter().rev() {
        for change in &commit.changes.0 {
            let id = change.entity_id().unwrap();
            assert_eq!(project.entity(id), change.before, "{:?}", commit.revision);
            project.apply(&ChangeSet(vec![change.clone()]));
        }
    }
    project
}

#[test]
fn a_late_write_keeps_other_fields_and_is_logged_as_it_happened() {
    each_backend(|env| {
        let s = sample();
        let mut a = create(env, &s.project);
        let (mut b, _) = Store::open(&env.location).unwrap();
        a.commit_to_main(&rename(&s.project, s.b, "renommé"))
            .unwrap();
        // B, pas encore rechargé, déplace le même système.
        let old = s.project.system(s.b).unwrap().clone();
        let mut moved = old.clone();
        moved.position = Position::new(77.0, 7.0);
        b.commit_to_main(&ChangeSet(vec![Change::updated(old.clone(), moved)]))
            .unwrap();
        // Le même champ des deux côtés : le dernier gagne.
        b.commit_to_main(&rename(&s.project, s.b, "dernier"))
            .unwrap();
        let project = b.read_project().unwrap().project;
        let system = project.system(s.b).unwrap();
        assert_eq!(system.position, Position::new(77.0, 7.0));
        assert_eq!(system.name, "dernier");
        assert_eq!(replay_history(&mut b, &s.project), project);
    });
}

#[test]
fn a_late_deletion_logs_everything_it_took() {
    each_backend(|env| {
        let s = sample();
        let mut a = create(env, &s.project);
        let (mut b, _) = Store::open(&env.location).unwrap();
        let extra = Class::new(s.a1, "Ajoutée ailleurs", Position::default());
        b.commit_to_main(&ChangeSet(vec![Change::created(extra.clone())]))
            .unwrap();
        let mut ws = Workspace::new(s.project.clone());
        let deletion = ws
            .execute(Command::Delete(vec![EntityId::System(s.a1)]))
            .unwrap();
        a.commit_to_main(&deletion).unwrap();
        let project = a.read_project().unwrap().project;
        assert!(project.class(extra.id).is_none());
        assert_eq!(replay_history(&mut a, &s.project), project);
        // Annuler ce commit rend donc aussi la classe de l'autre.
        let undone = a.history(None, 1).unwrap().remove(0).changes.inverse();
        let back = merge(&project, &undone, &Resolutions::new()).unwrap();
        a.commit_to_main(&back).unwrap();
        assert_eq!(
            a.read_project().unwrap().project.class(extra.id),
            Some(&extra)
        );
    });
}

/// Deux déplacements valides séparément formeraient une boucle, impossible à relire.
#[test]
fn opposite_moves_never_make_a_loop() {
    each_backend(|env| {
        let s = sample();
        let mut a = create(env, &s.project);
        let (mut b, _) = Store::open(&env.location).unwrap();
        let into = |id: SystemId, parent: SystemId| {
            let mut system = s.project.system(id).unwrap().clone();
            system.parent = Some(parent);
            let mut ws = Workspace::new(s.project.clone());
            ws.execute(Command::Update(system.into())).unwrap()
        };
        a.commit_to_main(&into(s.a, s.b)).unwrap();
        let r = b.commit_to_main(&into(s.b, s.a));
        assert!(matches!(r, Err(StoreError::Conflict(_))), "{r:?}");
        let project = b.read_project().unwrap().project;
        assert_eq!(replay_history(&mut b, &s.project), project);
    });
}

// --- Création ---

#[test]
fn losing_the_creation_race_never_deletes_the_winner() {
    for _ in 0..8 {
        let env = Env::sqlite();
        let start = std::sync::Barrier::new(4);
        let wins = std::thread::scope(|scope| {
            let create = || {
                start.wait();
                Store::create(&env.location, &Project::new("x")).is_ok()
            };
            let all: Vec<_> = (0..4).map(|_| scope.spawn(create)).collect();
            all.into_iter()
                .map(|h| h.join().unwrap())
                .filter(|ok| *ok)
                .count()
        });
        assert_eq!(wins, 1);
        Store::open(&env.location).unwrap();
    }
}

#[test]
fn a_failed_creation_can_be_retried() {
    let env = Env::sqlite();
    // Déjà là, vide : `create` ne le supprimera pas en échouant.
    fs::write(sqlite_path(&env), b"").unwrap();
    let mut broken = Project::new("x");
    let orphan = Class::new(SystemId::new(), "o", Position::default());
    broken.apply(&ChangeSet(vec![Change::created(orphan)]));
    assert!(Store::create(&env.location, &broken).is_err());
    Store::create(&env.location, &Project::new("x")).unwrap();
}

// --- Part de l'IA ---

#[test]
fn ai_work_stays_visible_whoever_opens_and_applies() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let user = sig("Moi", false, "t");
        let ai = sig("Claude", true, "");
        let mut finish = |author: &Signature, name: &str| {
            let t = store.begin_transaction(&user).unwrap().transaction;
            assert!(!t.has_ai_commits);
            let main = store.read_project().unwrap();
            let cs = rename(&main.project, s.a, name);
            let t = store.commit_to_transaction(t.id, 0, &cs, author).unwrap();
            assert_eq!(t.has_ai_commits, author.by_ai);
            assert_eq!(store.list_transactions(false).unwrap()[0], t);
            assert_eq!(store.read_transaction(t.id).unwrap().transaction, t);
            store
                .apply_transaction(t.id, 1, main.revision, &cs, &user)
                .unwrap();
            let commit = store.history(None, 1).unwrap().remove(0);
            assert!(!commit.signature.by_ai);
            assert_eq!(commit.includes_ai, author.by_ai);
            let log = store.read_transaction_commits(t.id).unwrap();
            assert_eq!(log[0].includes_ai, author.by_ai);
        };
        finish(&user, "par moi");
        finish(&ai, "par l'IA");
        let project = store.read_project().unwrap().project;
        let direct = rename(&project, s.b, "direct");
        store.commit_signed(None, &direct, &ai).unwrap();
        assert!(store.history(None, 1).unwrap()[0].includes_ai);
    });
}

#[test]
fn read_only_works_on_every_backend() {
    each_backend(|env| {
        let s = sample();
        let mut writer = create(env, &s.project);
        let (mut reader, snapshot) = Store::open_read_only(&env.location).unwrap();
        assert_eq!(snapshot.project, s.project);
        let cs = rename(&s.project, s.a, "x");
        assert!(matches!(
            reader.commit_to_main(&cs),
            Err(StoreError::ReadOnly)
        ));
        let after = writer.commit_to_main(&cs).unwrap().after;
        assert_eq!(reader.read_change_counters().unwrap().revision, after);
        assert_eq!(reader.history(None, 5).unwrap().len(), 1);
    });
}

/// Un projet qu'on ne pourrait plus rouvrir ne doit jamais être écrit.
#[test]
fn a_write_never_leaves_an_unsound_project() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let current = store.read_revision().unwrap();
        let old = s.project.system(s.b).unwrap().clone();
        let mut inside = old.clone();
        inside.parent = Some(s.a1);
        let a = s.project.system(s.a).unwrap().clone();
        let mut into_b = a.clone();
        into_b.parent = Some(s.b);
        let cs = ChangeSet(vec![
            Change::updated(old, inside),
            Change::updated(a, into_b),
        ]);
        let r = store.commit_at_revision(current, &cs);
        assert!(matches!(r, Err(StoreError::Conflict(_))), "{r:?}");
        assert_eq!(store.read_project().unwrap().project, s.project);
    });
}

#[test]
fn postgres_errors_say_what_the_server_refused() {
    let Some(env) = Env::postgres() else {
        eprintln!("ARCHIBALD_TEST_POSTGRES absent : test ignoré");
        return;
    };
    let Location::Postgres(mut cfg) = env.location.clone() else {
        unreachable!()
    };
    cfg.password = "pas le bon mot de passe".into();
    let Err(error) = Store::open(&Location::Postgres(cfg)) else {
        panic!("un mauvais mot de passe doit être refusé");
    };
    // « db error » seul ne dit pas quoi corriger : le motif donné par le serveur doit suivre.
    assert!(error.to_string().contains("password"), "{error}");
}

// --- Versions : paramètres du projet, format, migrations, droits ---

fn pin(text: &str) -> PinnedVersion {
    text.parse().unwrap()
}

#[test]
fn a_new_project_is_at_the_current_format_and_not_pinned() {
    each_backend(|env| {
        create(env, &sample().project);
        let info = Store::read_info_without_opening(&env.location).unwrap();
        assert_eq!(info.format, FORMAT);
        assert_eq!(info.pin, None);
        assert!(!info.pin_offered);
    });
}

#[test]
fn pin_is_stored_in_the_project() {
    each_backend(|env| {
        let mut store = create(env, &sample().project);
        store.set_pinned_version(Some(pin("0.3"))).unwrap();
        store.mark_pin_offered().unwrap();
        let info = Store::read_info_without_opening(&env.location).unwrap();
        assert_eq!(info.pin, Some(pin("0.3")));
        assert!(info.pin_offered);
        // Un autre poste le voit aussi par sa propre connexion.
        let (mut other, _) = Store::open(&env.location).unwrap();
        assert_eq!(other.read_info().unwrap().pin, Some(pin("0.3")));
        store.set_pinned_version(None).unwrap();
        let info = Store::read_info_without_opening(&env.location).unwrap();
        assert_eq!(info.pin, None);
        assert!(info.pin_offered, "la proposition reste faite");
        let (mut reader, _) = Store::open_read_only(&env.location).unwrap();
        assert!(matches!(
            reader.set_pinned_version(Some(pin("1.0"))),
            Err(StoreError::ReadOnly)
        ));
        assert!(matches!(
            reader.mark_pin_offered(),
            Err(StoreError::ReadOnly)
        ));
    });
}

#[test]
fn pins_are_major_and_minor_only() {
    assert_eq!(pin("0.3"), PinnedVersion { major: 0, minor: 3 });
    assert_eq!(pin("12.40").to_string(), "12.40");
    for bad in ["", "1", "1.2.3", "a.b", "1.", ".2", "-1.2", "1.2 ", "01.2"] {
        assert!(bad.parse::<PinnedVersion>().is_err(), "{bad:?}");
    }
}

/// Une version plus ancienne doit pouvoir lire les paramètres d'un projet qu'elle ne sait plus
/// ouvrir : c'est ce qui lui permet de dire quelle version l'ouvrira.
#[test]
fn inspect_reads_projects_from_newer_versions() {
    each_backend(|env| {
        let mut store = create(env, &sample().project);
        store.set_pinned_version(Some(pin("7.2"))).unwrap();
        drop(store);
        env.raw(
            "UPDATE schema_version SET version = 99; \
             CREATE TABLE future_things (id TEXT NOT NULL PRIMARY KEY); \
             INSERT INTO archibald_meta (key, value) VALUES ('future_key', 'x');",
        );
        assert!(matches!(
            Store::open(&env.location),
            Err(StoreError::NewerSchema { found: 99 })
        ));
        let info = Store::read_info_without_opening(&env.location).unwrap();
        assert_eq!(info.format, 99);
        assert_eq!(info.pin, Some(pin("7.2")));
    });
}

#[test]
fn inspect_refuses_a_disguised_settings_table() {
    let env = Env::sqlite();
    create(&env, &sample().project);
    env.raw(
        "DROP TABLE archibald_meta; \
         CREATE TABLE archibald_meta (key TEXT, value TEXT, extra TEXT);",
    );
    assert!(matches!(
        Store::read_info_without_opening(&env.location),
        Err(StoreError::Corrupt(_))
    ));
}

#[test]
fn inspect_of_nothing_is_not_a_project() {
    let env = Env::sqlite();
    assert!(matches!(
        Store::read_info_without_opening(&env.location),
        Err(StoreError::NotAProject)
    ));
    fs::write(sqlite_path(&env), b"pas une base").unwrap();
    assert!(matches!(
        Store::read_info_without_opening(&env.location),
        Err(StoreError::NotAProject)
    ));
}

/// Un poste resté ouvert pendant qu'un autre met le projet à jour ne doit plus rien écrire.
#[test]
fn an_open_store_notices_that_another_version_upgraded_the_project() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        env.raw("UPDATE schema_version SET version = 99");
        assert!(matches!(
            store.read_change_counters(),
            Err(StoreError::NewerSchema { found: 99 })
        ));
        let mut renamed = s.project.system(s.a).unwrap().clone();
        renamed.name = "autre".into();
        let cs = ChangeSet(vec![Change::updated(
            s.project.system(s.a).unwrap().clone(),
            renamed,
        )]);
        assert!(matches!(
            store.commit_to_main(&cs),
            Err(StoreError::NewerSchema { found: 99 })
        ));
    });
}

#[test]
fn the_creator_is_maintainer_and_a_reader_is_not() {
    each_backend(|env| {
        let mut store = create(env, &sample().project);
        assert!(store.is_maintainer().unwrap());
        let (mut reader, _) = Store::open_read_only(&env.location).unwrap();
        assert!(!reader.is_maintainer().unwrap());
        // Sans l'ouvrir : ce qu'il faut savoir avant de proposer une mise à jour.
        assert!(Store::can_upgrade_format(&env.location).unwrap());
    });
}

/// Un fichier en lecture seule ne peut pas être mis à jour : ne pas le proposer.
#[test]
fn a_read_only_file_may_not_be_upgraded() {
    let env = Env::sqlite();
    create(&env, &sample().project);
    let Location::Sqlite(path) = &env.location else {
        unreachable!()
    };
    let mut permissions = std::fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(path, permissions.clone()).unwrap();
    assert!(!Store::can_upgrade_format(&env.location).unwrap());
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(path, permissions).unwrap();
}

#[test]
fn backup_is_a_sqlite_copy_that_opens_on_its_own() {
    each_backend(|env| {
        let s = sample();
        let mut store = create(env, &s.project);
        let mut renamed = s.project.system(s.a).unwrap().clone();
        renamed.name = "renommé".into();
        let cs = ChangeSet(vec![Change::updated(
            s.project.system(s.a).unwrap().clone(),
            renamed,
        )]);
        store.commit_to_main(&cs).unwrap();
        store.set_pinned_version(Some(pin("0.4"))).unwrap();
        let expected = store.read_project().unwrap().project;
        let history = store.history(None, 100).unwrap().len();
        drop(store);

        let copy = env.dir.path().join("copie.archibald");
        Store::backup(&env.location, &copy).unwrap();
        let backup = Location::Sqlite(copy.clone());
        let (mut opened, snapshot) = Store::open_read_only(&backup).unwrap();
        assert_eq!(snapshot.project, expected);
        assert_eq!(opened.history(None, 100).unwrap().len(), history);
        assert_eq!(
            Store::read_info_without_opening(&backup).unwrap().pin,
            Some(pin("0.4"))
        );
        // Jamais par-dessus un fichier existant.
        assert!(matches!(
            Store::backup(&env.location, &copy),
            Err(StoreError::AlreadyExists)
        ));
    });
}

/// Sur PostgreSQL, un membre de l'équipe a les droits de `member_grants` : il écrit dans le
/// projet, mais ne peut ni le figer ni le mettre à jour.
#[test]
fn postgres_members_write_data_but_not_settings() {
    let Some(env) = Env::postgres() else {
        eprintln!("ARCHIBALD_TEST_POSTGRES absent : test ignoré");
        return;
    };
    let s = sample();
    create(&env, &s.project);
    let Some(pg) = &env.pg else { unreachable!() };
    let role = format!("membre_{}", &pg.name[pg.name.len() - 8..]);
    env.raw(&format!(
        "CREATE ROLE {role} LOGIN PASSWORD 'membre'; {}",
        archibald_store::member_grants(&role)
    ));
    let Location::Postgres(mut cfg) = env.location.clone() else {
        unreachable!()
    };
    cfg.user = role.clone();
    cfg.password = "membre".into();
    let member = Location::Postgres(cfg);
    let (mut store, _) = Store::open(&member).unwrap();
    assert!(!store.is_maintainer().unwrap());
    assert!(!Store::can_upgrade_format(&member).unwrap());
    let mut renamed = s.project.system(s.a).unwrap().clone();
    renamed.name = "par un membre".into();
    let cs = ChangeSet(vec![Change::updated(
        s.project.system(s.a).unwrap().clone(),
        renamed,
    )]);
    store.commit_to_main(&cs).unwrap();
    assert!(store.set_pinned_version(Some(pin("0.1"))).is_err());
    drop(store);
    // Le rôle vit au niveau du serveur, pas dans la base temporaire : le retirer, après ses droits.
    env.raw(&format!("DROP OWNED BY {role}"));
    let mut c = pg.admin.connect(postgres::NoTls).unwrap();
    c.batch_execute(&format!("DROP ROLE {role}")).unwrap();
}

// --- Genres de nœuds, entrées et sorties, liens, collections (format 5) ---

/// Tout ce que le format 5 ajoute, sur le projet d'exemple : chaque genre de système, chaque
/// genre de classe, des commentaires partout, des liens de contexte, des entrées et sorties, et
/// des types imbriqués qui visent des classes en profondeur.
struct Kinds {
    project: Project,
    s: Sample,
    action: SystemId,
    reference: SystemId,
    io_in: IoValueId,
    record: ClassId,
}

fn link(kind: LinkKind, target: &str, label: &str) -> ContextLink {
    ContextLink {
        id: ContextLinkId::new(),
        kind,
        target: target.into(),
        label: label.into(),
    }
}

fn kinds() -> Kinds {
    let s = sample();
    let mut project = s.project.clone();
    let root = s.root;
    let mut app = System::new(Some(root), "Serveur", Position::new(5.0, 5.0));
    app.kind = SystemKind::Application;
    app.comment = "Un seul exécutable.\nDeux lignes, des \"guillemets\" et l'apostrophe.".into();
    app.links = vec![
        link(LinkKind::Url, "https://example.com/doc?a=1&b=2", "Doc"),
        link(LinkKind::LocalPath, "docs/serveur.md", ""),
        link(LinkKind::Url, "https://example.com/second", "Deuxième"),
    ];
    let mut external = System::new(Some(root), "Paiement", Position::default());
    external.kind = SystemKind::External;
    let mut action = System::new(Some(external.id), "Payer", Position::new(1.0, 2.0));
    action.kind = SystemKind::Action;
    action.input = "Un montant et une carte".into();
    action.output = "Un reçu".into();
    let mut task = System::new(Some(app.id), "Purge", Position::default());
    task.kind = SystemKind::Task;
    task.schedule = "Chaque nuit à 3 h".into();
    task.recurrence = "toutes les 5 min".into();
    task.input = "rien".into();
    let mut endpoint = System::new(Some(app.id), "Commande", Position::default());
    endpoint.kind = SystemKind::HttpEndpoint;
    endpoint.http_method = HttpMethod::Patch;
    endpoint.route = "/commandes/{id}".into();
    endpoint.output = "La commande".into();
    let mut call = System::new(Some(app.id), "Débiter", Position::default());
    call.kind = SystemKind::HttpCall;
    call.http_method = HttpMethod::Post;
    call.route = "https://api.exemple.fr/debits".into();
    call.output = "Accepté ou refusé".into();
    let exits = [
        (SystemKind::File, "factures/{mois}.pdf"),
        (SystemKind::Message, "commandes.payees"),
        (SystemKind::Notification, "e-mail au client"),
    ]
    .map(|(kind, destination)| {
        let mut exit = System::new(Some(app.id), destination, Position::default());
        exit.kind = kind;
        exit.destination = destination.into();
        exit
    });
    let mut reference = System::new(Some(s.b), "Vers Payer", Position::new(-3.0, 4.0));
    reference.kind = SystemKind::Reference;
    reference.target = Some(action.id);
    reference.comment = "renvoi".into();

    let mut record = Class::new(app.id, "Reçu", Position::default());
    record.kind = ClassKind::Struct;
    record.comment = "Des données, sans comportement".into();
    record.links = vec![link(LinkKind::Url, "https://example.com/recu", "")];
    let mut interface = Class::new(app.id, "Imprimable", Position::default());
    interface.kind = ClassKind::Interface;
    interface.implements = vec![TypeRef::External("Display".into())];
    let mut behaviour = Class::new(app.id, "Horodaté", Position::default());
    behaviour.kind = ClassKind::Trait;
    record.implements = vec![
        TypeRef::Class(interface.id),
        TypeRef::Class(behaviour.id),
        TypeRef::External("Clone \"o'\"".into()),
    ];
    let mut state = Class::new(app.id, "État", Position::default());
    state.kind = ClassKind::Enumeration;
    let variant = Attribute {
        id: AttributeId::new(),
        class: state.id,
        name: "Payé".into(),
        description: String::new(),
        comment: "variante avec donnée".into(),
        spec: TypeSpec {
            ty: TypeRef::Class(record.id),
            passing: Passing::Unspecified,
        },
        order: 0,
    };
    // Dictionnaire de listes : les classes visées en profondeur doivent survivre.
    let nested = TypeRef::Map(
        Box::new(TypeRef::External("String".into())),
        Box::new(TypeRef::List(Box::new(TypeRef::Class(s.c2)))),
    );
    let collection = Attribute {
        id: AttributeId::new(),
        class: record.id,
        name: "lignes".into(),
        description: String::new(),
        comment: "commentaire d'attribut".into(),
        spec: TypeSpec {
            ty: nested.clone(),
            passing: Passing::Reference,
        },
        order: 0,
    };
    let io_in = IoValue {
        id: IoValueId::new(),
        owner: action.id,
        direction: IoDirection::Input,
        name: "montant".into(),
        description: "en centimes".into(),
        comment: "jamais négatif".into(),
        spec: TypeSpec {
            ty: TypeRef::External("u64".into()),
            passing: Passing::Copy,
        },
        order: 0,
    };
    let io_list = IoValue {
        id: IoValueId::new(),
        owner: action.id,
        direction: IoDirection::Input,
        name: "articles".into(),
        description: String::new(),
        comment: String::new(),
        spec: TypeSpec {
            ty: TypeRef::List(Box::new(TypeRef::Class(record.id))),
            passing: Passing::Unspecified,
        },
        order: 1,
    };
    let io_out = IoValue {
        id: IoValueId::new(),
        owner: endpoint.id,
        direction: IoDirection::Output,
        name: "reçu".into(),
        description: String::new(),
        comment: String::new(),
        spec: TypeSpec {
            ty: TypeRef::Class(record.id),
            passing: Passing::Reference,
        },
        order: 0,
    };
    let io_untyped = IoValue {
        id: IoValueId::new(),
        owner: task.id,
        direction: IoDirection::Output,
        name: "journal".into(),
        description: String::new(),
        comment: String::new(),
        spec: TypeSpec::default(),
        order: -1,
    };

    // Commentaires des membres existants.
    let mut changes = Vec::new();
    let mut commented = |e: Entity| {
        let mut after = e.clone();
        match &mut after {
            Entity::Attribute(a) => a.comment = "attribut commenté".into(),
            Entity::Method(m) => m.comment = "méthode commentée".into(),
            Entity::Parameter(p) => p.comment = "paramètre commenté".into(),
            Entity::ReturnValue(r) => r.comment = "retour commenté".into(),
            _ => {}
        }
        changes.push(Change::updated(e, after));
    };
    commented(s.project.attribute(s.att_class).unwrap().clone().into());
    commented(s.project.method(s.method).unwrap().clone().into());
    commented(s.project.parameter(s.param).unwrap().clone().into());
    commented(Entity::ReturnValue(
        s.project.return_value(s.method).unwrap().clone(),
    ));
    let mut linked = Dependency::new(app.id, external.id);
    linked.linked = vec![
        EntityId::System(action.id),
        EntityId::Attribute(collection.id),
        EntityId::Method(s.method),
    ];
    let ids = (action.id, reference.id, io_in.id, record.id);
    let mut created: Vec<Entity> = vec![
        app.into(),
        external.into(),
        action.into(),
        task.into(),
        endpoint.into(),
        call.into(),
        reference.into(),
        linked.into(),
        interface.into(),
        behaviour.into(),
        record.into(),
        state.into(),
        variant.into(),
        collection.into(),
        io_in.into(),
        io_list.into(),
        io_out.into(),
        io_untyped.into(),
    ];
    created.extend(exits.map(Entity::from));
    changes.extend(created.into_iter().map(Change::created));
    project.apply(&ChangeSet(changes));
    assert!(project.is_valid());
    Kinds {
        project,
        s,
        action: ids.0,
        reference: ids.1,
        io_in: ids.2,
        record: ids.3,
    }
}

#[test]
fn roundtrip_every_new_kind_and_field() {
    each_backend(|env| {
        let k = kinds();
        let (mut store, _) = Store::create(&env.location, &k.project).unwrap();
        assert_eq!(store.read_project().unwrap().project, k.project);
        let (_, snapshot) = Store::open(&env.location).unwrap();
        assert_eq!(snapshot.project, k.project);
        // L'ordre des liens est celui de la liste.
        let app = snapshot.project.systems().find(|s| s.name == "Serveur");
        let targets: Vec<_> = app
            .unwrap()
            .links
            .iter()
            .map(|l| l.target.as_str())
            .collect();
        assert_eq!(targets[1], "docs/serveur.md");
    });
}

#[test]
fn the_deepest_allowed_type_survives() {
    each_backend(|env| {
        let k = kinds();
        let mut store = create(env, &k.project);
        let mut ty = TypeRef::Class(k.s.c1);
        while ty.depth() < MAX_TYPE_DEPTH {
            ty = match ty.depth() % 2 {
                0 => TypeRef::List(Box::new(ty)),
                _ => TypeRef::Map(Box::new(ty), Box::new(TypeRef::Class(k.record))),
            };
        }
        let before = k.project.io_value(k.io_in).unwrap().clone();
        let mut after = before.clone();
        after.spec.ty = ty;
        let cs = ChangeSet(vec![Change::updated(before, after)]);
        store.commit_to_main(&cs).unwrap();
        let mut expected = k.project.clone();
        expected.apply(&cs);
        assert_eq!(store.read_project().unwrap().project, expected);
    });
}

#[test]
fn new_entities_go_through_commits_history_and_transactions() {
    each_backend(|env| {
        let k = kinds();
        let mut store = create(env, &k.project);
        let mut expected = k.project.clone();

        // Commit direct : changer une valeur, en ajouter une, en supprimer une.
        let io = expected.io_value(k.io_in).unwrap().clone();
        let mut changed = io.clone();
        changed.direction = IoDirection::Output;
        changed.name = "total".into();
        changed.spec.ty = TypeRef::List(Box::new(TypeRef::Class(k.s.c1)));
        let added = IoValue {
            id: IoValueId::new(),
            name: "devise".into(),
            order: 5,
            ..io.clone()
        };
        let cs = ChangeSet(vec![
            Change::updated(io.clone(), changed.clone()),
            Change::created(added.clone()),
        ]);
        store.commit_to_main(&cs).unwrap();
        expected.apply(&cs);
        assert_eq!(store.read_project().unwrap().project, expected);
        assert_eq!(store.history(None, 1).unwrap()[0].changes, cs);
        let cs = ChangeSet(vec![Change::deleted(added)]);
        store.commit_to_main(&cs).unwrap();
        expected.apply(&cs);
        assert_eq!(store.read_project().unwrap().project, expected);

        // Une transaction change le genre d'une classe, les liens d'un système et une sortie.
        let by = sig("Claude", true, "genres");
        let id = store.begin_transaction(&by).unwrap().transaction.id;
        let class = expected.class(k.record).unwrap().clone();
        let mut enumeration = class.clone();
        enumeration.kind = ClassKind::Enumeration;
        enumeration.links.clear();
        let action = expected.system(k.action).unwrap().clone();
        let mut linked = action.clone();
        linked.links = vec![link(LinkKind::LocalPath, "../ailleurs.txt", "là")];
        linked.comment = "commenté dans la transaction".into();
        let cs = ChangeSet(vec![
            Change::updated(class, enumeration),
            Change::updated(action, linked),
        ]);
        store.commit_to_transaction(id, 0, &cs, &by).unwrap();
        let tx = store.read_transaction(id).unwrap();
        let mut seen = expected.clone();
        seen.apply(&cs);
        assert_eq!(tx.project, seen);
        let rev = store.read_revision().unwrap();
        store
            .apply_transaction(id, 1, rev, &cs, &sig("Moi", false, ""))
            .unwrap();
        expected.apply(&cs);
        assert_eq!(store.read_project().unwrap().project, expected);
        let (_, reopened) = Store::open(&env.location).unwrap();
        assert_eq!(reopened.project, expected);
    });
}

#[test]
fn a_late_write_to_new_fields_is_merged_with_main() {
    each_backend(|env| {
        let k = kinds();
        let mut late = create(env, &k.project);
        let mut other = Store::open(&env.location).unwrap().0;
        // Un autre poste change la route ; on change le commentaire sans le savoir.
        let endpoint = k.project.systems().find(|s| s.name == "Commande").unwrap();
        let mut routed = endpoint.clone();
        routed.route = "/v2/commandes".into();
        other
            .commit_to_main(&ChangeSet(vec![Change::updated(endpoint.clone(), routed)]))
            .unwrap();
        let mut commented = endpoint.clone();
        commented.comment = "tardif".into();
        late.commit_to_main(&ChangeSet(vec![Change::updated(
            endpoint.clone(),
            commented,
        )]))
        .unwrap();
        let p = late.read_project().unwrap().project;
        let s = p.system(endpoint.id).unwrap();
        assert_eq!(
            (s.route.as_str(), s.comment.as_str()),
            ("/v2/commandes", "tardif")
        );
    });
}

#[test]
fn deleting_a_target_in_the_database_takes_its_references() {
    each_backend(|env| {
        let k = kinds();
        create(env, &k.project);
        let fk = match env.location {
            Location::Sqlite(_) => "PRAGMA foreign_keys = ON;",
            Location::Postgres(_) => "",
        };
        env.raw(&format!(
            "{fk} DELETE FROM systems WHERE id = '{}'",
            k.action
        ));
        let p = Store::open(&env.location).unwrap().1.project;
        assert!(p.system(k.reference).is_none());
        assert!(p.io_value(k.io_in).is_none());
    });
}

#[test]
fn a_class_deleted_in_the_database_leaves_nested_types_sound() {
    each_backend(|env| {
        let k = kinds();
        create(env, &k.project);
        let fk = match env.location {
            Location::Sqlite(_) => "PRAGMA foreign_keys = ON;",
            Location::Postgres(_) => "",
        };
        // Un poste supprime C2 sans rien savoir des types qui le visent en profondeur.
        env.raw(&format!("{fk} DELETE FROM classes WHERE id = '{}'", k.s.c2));
        let p = Store::open(&env.location).unwrap().1.project;
        let collection = p.attributes().find(|a| a.name == "lignes").unwrap();
        assert_eq!(
            collection.spec.ty,
            TypeRef::Map(
                Box::new(TypeRef::External("String".into())),
                Box::new(TypeRef::List(Box::new(TypeRef::Unspecified))),
            )
        );
    });
}

/// Les listes en JSON n'ont pas de clé étrangère : ce qui n'existe plus en est oublié, le reste
/// demeure.
#[test]
fn elements_deleted_in_the_database_leave_the_lists_that_name_them() {
    each_backend(|env| {
        let k = kinds();
        create(env, &k.project);
        let fk = match env.location {
            Location::Sqlite(_) => "PRAGMA foreign_keys = ON;",
            Location::Postgres(_) => "",
        };
        env.raw(&format!(
            "{fk} DELETE FROM classes WHERE name = 'Imprimable'; \
             DELETE FROM systems WHERE id = '{}'",
            k.action
        ));
        let p = Store::open(&env.location).unwrap().1.project;
        assert_eq!(p.class(k.record).unwrap().implements.len(), 2);
        let linked = p.dependencies().map(|d| d.linked.len());
        assert_eq!(linked.max(), Some(2));
    });
}

#[test]
fn only_sqlite_accepts_local_paths() {
    each_backend(|env| {
        let store = create(env, &Project::new("p"));
        let expected = matches!(env.location, Location::Sqlite(_));
        assert_eq!(store.supports_local_paths(), expected);
        assert_eq!(env.location.supports_local_paths(), expected);
    });
}

#[test]
fn a_colleague_s_revision_is_seen_without_reloading() {
    each_backend(|env| {
        let s = sample();
        let mut mine = create(env, &s.project);
        let mut colleague = Store::open(&env.location).unwrap().0;
        let known = mine.read_revision().unwrap();
        colleague
            .commit_signed(
                None,
                &rename(&s.project, s.a, "neuf"),
                &sig("Léa", false, "m"),
            )
            .unwrap();
        let now = mine.read_revision().unwrap();
        assert!(now.number > known.number);
        let last = mine.history(None, 1).unwrap();
        assert_eq!(last[0].signature.author, "Léa");
        assert_eq!(
            mine.read_project()
                .unwrap()
                .project
                .system(s.a)
                .unwrap()
                .name,
            "neuf"
        );
    });
}

/// L'utilitaire des autres crates : un vrai projet à chaque format connu, relu à l'identique ; un
/// projet que l'ancien format ne sait pas dire est refusé.
#[test]
fn projects_can_be_written_at_any_older_format() {
    let mut project = Project::new("ancien");
    let a = System::new(Some(project.root()), "A", Position::default());
    let class = Class::new(a.id, "C", Position::default());
    project.apply(&ChangeSet(vec![Change::created(a), Change::created(class)]));
    for format in 1..=FORMAT {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.archibald");
        archibald_store::create_sqlite_at_format(&path, &project, format).unwrap();
        let location = Location::Sqlite(path.clone());
        assert_eq!(
            Store::read_info_without_opening(&location).unwrap().format,
            format
        );
        assert_eq!(Store::open_read_only(&location).unwrap().1.project, project);
        // Et retour : la réécriture d'un projet au format courant.
        Store::upgrade_format(&location).unwrap();
        archibald_store::rewrite_sqlite_at_format(&path, format).unwrap();
        assert_eq!(
            Store::read_info_without_opening(&location).unwrap().format,
            format
        );
        assert_eq!(Store::open_read_only(&location).unwrap().1.project, project);
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("k.archibald");
    let k = kinds();
    let refused = archibald_store::create_sqlite_at_format(&path, &k.project, 4);
    assert!(
        matches!(refused, Err(StoreError::Corrupt(_))),
        "{refused:?}"
    );
    // Le format 5 connaît les genres, pas les points de sortie.
    let refused = archibald_store::create_sqlite_at_format(&path, &k.project, 5);
    assert!(refused.is_err());
    // Le format 6 ne connaît ni les interfaces ni les éléments liés.
    let refused = archibald_store::create_sqlite_at_format(&path, &k.project, 6);
    assert!(refused.is_err());
    let refused = archibald_store::create_sqlite_at_format(&path, &project, FORMAT + 1);
    assert!(refused.is_err());
}
