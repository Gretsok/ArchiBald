//! Commandes aléatoires sur un projet, et contrôle de ses règles. Sert aussi aux tests de
//! `archibald-store`, qui inclut ce fichier.

use archibald_core::*;
use proptest::prelude::*;
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct Step {
    pub kind: u8,
    pub a: usize,
    pub b: usize,
    pub c: usize,
}

pub fn step() -> impl Strategy<Value = Step> {
    (0u8..25, 0usize..64, 0usize..64, 0usize..64).prop_map(|(kind, a, b, c)| Step { kind, a, b, c })
}

/// Identifiants prévisibles, pour que proptest puisse réduire un échec.
pub struct Ids(pub u128);

impl Ids {
    fn next(&mut self) -> Uuid {
        self.0 += 1;
        Uuid::from_u128(self.0)
    }
}

fn pick<T>(items: impl IntoIterator<Item = T>, index: usize) -> Option<T> {
    let items: Vec<_> = items.into_iter().collect();
    let len = items.len().max(1);
    items.into_iter().nth(index % len)
}

/// Une option appartient à un seul champ : son identifiant se déduit du sien.
fn option_id(field: MetadataFieldId, n: usize) -> MetadataOptionId {
    MetadataOptionId(Uuid::from_u128((field.0.as_u128() << 8) + n as u128))
}

/// Texte libre, ou énumération de 2 ou 3 options : passer de l'une à l'autre en retire une.
fn kind(field: MetadataFieldId, seed: usize) -> MetadataKind {
    let count = match seed % 3 {
        0 => return MetadataKind::FreeText,
        n => n + 1,
    };
    let mut options: Vec<_> = (0..count)
        .map(|n| MetadataOption {
            id: option_id(field, n),
            label: ["o", "p"][seed / 3 % 2].into(),
        })
        .collect();
    options.rotate_left(seed / 6 % count);
    MetadataKind::Enumeration(options)
}

pub fn resolve(step: &Step, p: &Project, ids: &mut Ids) -> Option<Command> {
    let Step { kind: op, a, b, c } = *step;
    let system = |i| pick(p.systems().map(|s| s.id), i);
    let class = |i| pick(p.classes().map(|c| c.id), i);
    let method = |i| pick(p.methods().map(|m| m.id), i);
    let ty = |i: usize| match i % 4 {
        0 => TypeRef::Unspecified,
        _ => class(i).map_or(TypeRef::External("u8".into()), TypeRef::Class),
    };
    let name = ["", "Alpha", "Beta"][c % 3];
    let order = (c % 4) as i32;
    let description = String::new();
    let entity: Entity = match op {
        0 | 1 => {
            let mut s = System::new(Some(system(a)?), name, Position::default());
            s.id = SystemId(ids.next());
            s.into()
        }
        2 | 3 => {
            let mut k = Class::new(system(a)?, name, Position::default());
            k.id = ClassId(ids.next());
            k.into()
        }
        4 | 5 => Attribute {
            id: AttributeId(ids.next()),
            class: class(a)?,
            name: name.into(),
            description,
            comment: String::new(),
            spec: TypeSpec {
                ty: ty(b),
                passing: Passing::Unspecified,
            },
            order,
        }
        .into(),
        6 => Method {
            id: MethodId(ids.next()),
            class: class(a)?,
            name: name.into(),
            description,
            comment: String::new(),
            order,
        }
        .into(),
        7 => Parameter {
            id: ParameterId(ids.next()),
            method: method(a)?,
            name: name.into(),
            description,
            comment: String::new(),
            spec: TypeSpec {
                ty: ty(b),
                passing: Passing::Unspecified,
            },
            order,
        }
        .into(),
        8 => ReturnValue {
            method: method(a)?,
            description,
            comment: String::new(),
            spec: TypeSpec {
                ty: ty(b),
                passing: Passing::Unspecified,
            },
        }
        .into(),
        9 => Dependency {
            id: DependencyId(ids.next()),
            from: system(a)?,
            to: system(b)?,
            description,
            linked: Vec::new(),
        }
        .into(),
        10 => {
            let id = MetadataFieldId(ids.next());
            MetadataField {
                id,
                owner: system(a)?,
                name: name.into(),
                description,
                kind: kind(id, b),
                // Un champ sur trois est propre à son système.
                scope: match (c / 4) % 3 {
                    0 => MetadataScope::Own,
                    _ => MetadataScope::Descendants,
                },
                required: c % 2 == 0,
                order,
            }
            .into()
        }
        _ => return resolve_change(step, p),
    };
    Some(Command::Create(entity))
}

/// Commandes portant sur des entités existantes.
fn resolve_change(step: &Step, p: &Project) -> Option<Command> {
    let Step { kind: op, a, b, c } = *step;
    let system = |i| pick(p.systems().map(|s| s.id), i);
    let class = |i| pick(p.classes().map(|c| c.id), i);
    let field = |i| pick(p.metadata_fields().cloned(), i);
    Some(match op {
        11 => {
            let mut d = pick(p.dependencies().cloned(), a)?;
            (d.from, d.to) = (system(b)?, system(c)?);
            Command::Update(d.into())
        }
        12 => {
            let mut f = field(a)?;
            f.kind = kind(f.id, b);
            Command::Update(f.into())
        }
        13 => {
            let field = field(b)?;
            let content = match (&field.kind, c % 5) {
                (_, 0) => None,
                (MetadataKind::FreeText, 1) => Some(MetadataContent::Text(" ".into())),
                (MetadataKind::FreeText, _) => Some(MetadataContent::Text("v".into())),
                (_, n) => Some(MetadataContent::Option(option_id(field.id, n % 3))),
            };
            Command::SetMetadata {
                system: system(a)?,
                field: field.id,
                content,
            }
        }
        14 | 15 => {
            // Sans la racine, qui ferait échouer l'essentiel des déplacements.
            let movable = p.systems().filter(|s| s.parent.is_some()).cloned();
            let mut s = pick(movable, a)?;
            s.parent = Some(system(b)?);
            Command::Update(s.into())
        }
        16 => {
            let mut k = p.class(class(a)?)?.clone();
            k.system = system(b)?;
            Command::Update(k.into())
        }
        17 => {
            let typed = p.entities().into_iter().filter(|e| e.type_spec().is_some());
            let mut e = pick(typed, a)?;
            let ty = class(b).map_or(TypeRef::Unspecified, TypeRef::Class);
            match &mut e {
                Entity::Attribute(x) => x.spec.ty = ty,
                Entity::Parameter(x) => x.spec.ty = ty,
                Entity::ReturnValue(x) => x.spec.ty = ty,
                _ => return None,
            }
            Command::Update(e)
        }
        18 => {
            let all: Vec<_> = p.entities().iter().map(Entity::id).collect();
            let chosen = [a, b].into_iter().take(1 + c % 2);
            Command::Delete(chosen.filter_map(|i| pick(all.clone(), i)).collect())
        }
        19 | 20 => {
            let mut e = pick(p.entities(), a)?;
            let (text, other) = (["Nom", "Autre", ""][b % 3].to_owned(), b % 2 == 0);
            match &mut e {
                Entity::System(x) if other => x.name = text,
                Entity::System(x) => x.description = text,
                Entity::MetadataField(x) if other => x.name = text,
                Entity::MetadataField(x) if c % 3 == 0 => {
                    x.scope = match x.scope {
                        MetadataScope::Own => MetadataScope::Descendants,
                        MetadataScope::Descendants => MetadataScope::Own,
                    }
                }
                Entity::MetadataField(x) => x.order = c as i32,
                Entity::MetadataValue(_) => return None,
                Entity::Dependency(x) => x.description = text,
                Entity::Class(x) if other => x.name = text,
                Entity::Class(x) => x.methods_exhaustive = c % 2 == 0,
                Entity::Attribute(x) if other => x.name = text,
                Entity::Attribute(x) => x.order = c as i32,
                Entity::Method(x) => x.description = text,
                Entity::Parameter(x) => x.spec.passing = Passing::Copy,
                Entity::ReturnValue(x) => x.description = text,
                Entity::IoValue(x) => x.description = text,
            }
            Command::Update(e)
        }
        21 | 22 => {
            let mut k = p.class(class(a)?)?.clone();
            let outside = TypeRef::External("Clone".into());
            k.implements = match c % 4 {
                0 => Vec::new(),
                1 => vec![TypeRef::Class(class(b)?)],
                2 => vec![outside, TypeRef::Class(class(b)?)],
                _ => vec![TypeRef::Class(class(b)?), TypeRef::Class(class(c)?)],
            };
            k.kind = [ClassKind::Class, ClassKind::Interface, ClassKind::Trait][b % 3];
            Command::Update(k.into())
        }
        23 => {
            let mut d = pick(p.dependencies().cloned(), a)?;
            let attribute = pick(p.attributes().map(|x| EntityId::Attribute(x.id)), b);
            let method = pick(p.methods().map(|x| EntityId::Method(x.id)), c);
            let node = system(b + c).map(EntityId::System);
            let linked = [attribute, method, node].into_iter().flatten();
            d.linked = linked.take(c % 4).collect();
            Command::Update(d.into())
        }
        _ => {
            let to = Position::new(b as f32, c as f32);
            Command::MoveNodes(vec![
                (NodeId::System(system(a + 1)?), to),
                (NodeId::Class(class(b)?), to),
            ])
        }
    })
}

/// Aucune référence pendante et toutes les règles du domaine respectées.
pub fn check_integrity(p: &Project) {
    let entities = p.entities();
    for entity in &entities {
        let needs: Vec<EntityId> = match entity {
            Entity::System(s) => {
                assert_eq!(s.parent.is_none(), s.id == p.root());
                s.parent.map(EntityId::System).into_iter().collect()
            }
            Entity::MetadataField(f) => vec![EntityId::System(f.owner)],
            Entity::MetadataValue(v) => {
                let field = p.metadata_field(v.field).expect("champ de la valeur");
                assert!(p.field_applies(field, v.system));
                match (&field.kind, &v.content) {
                    (MetadataKind::FreeText, MetadataContent::Text(_)) => {}
                    (MetadataKind::Enumeration(o), MetadataContent::Option(id)) => {
                        assert!(o.iter().any(|o| o.id == *id));
                    }
                    _ => panic!("valeur incompatible"),
                }
                vec![EntityId::System(v.system)]
            }
            Entity::Dependency(d) => {
                assert!(!p.is_ancestor_or_self(d.from, d.to));
                assert!(!p.is_ancestor_or_self(d.to, d.from));
                let ends = [EntityId::System(d.from), EntityId::System(d.to)];
                ends.into_iter().chain(d.linked.iter().copied()).collect()
            }
            Entity::Class(c) => {
                let implemented = c.implements.iter().flat_map(TypeRef::classes);
                let implemented: Vec<_> = implemented.map(EntityId::Class).collect();
                assert!(!implemented.contains(&entity.id()));
                [vec![EntityId::System(c.system)], implemented].concat()
            }
            Entity::Attribute(a) => vec![EntityId::Class(a.class)],
            Entity::Method(m) => vec![EntityId::Class(m.class)],
            Entity::Parameter(x) => vec![EntityId::Method(x.method)],
            Entity::ReturnValue(r) => vec![EntityId::Method(r.method)],
            Entity::IoValue(v) => vec![EntityId::System(v.owner)],
        };
        let target = match entity.type_spec().map(|s| &s.ty) {
            Some(TypeRef::Class(id)) => Some(EntityId::Class(*id)),
            _ => None,
        };
        for id in needs.into_iter().chain(target) {
            assert!(p.entity(id).is_some(), "{entity:?} vise {id:?}, absent");
        }
    }
    // `entities` part de la racine : un système perdu dans une boucle n'y serait pas.
    let reachable = entities.iter().filter(|e| matches!(e, Entity::System(_)));
    assert_eq!(reachable.count(), p.systems().count());
    let pairs: BTreeSet<_> = p.dependencies().map(|d| (d.from, d.to)).collect();
    assert_eq!(pairs.len(), p.dependencies().count());
}
