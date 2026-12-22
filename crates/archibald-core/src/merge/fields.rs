//! Fusion d'une entité présente des deux côtés, champ par champ.

use super::Field;
use crate::*;
use std::collections::HashSet;

/// Entité combinée et champs en désaccord. Pour ceux-ci, `take` choisit les changements plutôt que
/// le projet. Sans base (créée des deux côtés), toute différence est un désaccord.
pub(super) fn combine(
    base: Option<&Entity>,
    target: &Entity,
    incoming: &Entity,
    take: bool,
) -> (Entity, Vec<Field>) {
    let mut merger = Merger {
        take,
        disputed: Vec::new(),
    };
    let entity = merger.entity(base, target, incoming);
    merger.disputed.sort_unstable();
    (entity, merger.disputed)
}

/// Même contenu : au plus déplacées sur le graphe ou dans leur liste.
pub(super) fn same_but_layout(a: &Entity, b: &Entity) -> bool {
    let mut a = a.clone();
    match (&mut a, b) {
        (Entity::System(a), Entity::System(b)) => a.position = b.position,
        (Entity::Class(a), Entity::Class(b)) => a.position = b.position,
        (Entity::MetadataField(a), Entity::MetadataField(b)) => a.order = b.order,
        (Entity::Attribute(a), Entity::Attribute(b)) => a.order = b.order,
        (Entity::Method(a), Entity::Method(b)) => a.order = b.order,
        (Entity::Parameter(a), Entity::Parameter(b)) => a.order = b.order,
        (Entity::IoValue(a), Entity::IoValue(b)) => a.order = b.order,
        _ => {}
    }
    a == *b
}

struct Merger {
    take: bool,
    disputed: Vec<Field>,
}

macro_rules! combine_fields {
    ($self:ident, $variant:ident, $base:ident, $target:ident, $incoming:ident,
     $($($path:ident).+ => $field:ident),* $(,)?) => {{
        let base = match $base {
            Some(Entity::$variant(base)) => Some(base),
            _ => None,
        };
        let mut out = $target.clone();
        $(out.$($path).+ = $self.pick(
            Field::$field,
            base.map(|b| &b.$($path).+),
            &$target.$($path).+,
            &$incoming.$($path).+,
        );)*
        out
    }};
}

impl Merger {
    fn pick<T: Clone + PartialEq>(
        &mut self,
        field: Field,
        base: Option<&T>,
        target: &T,
        incoming: &T,
    ) -> T {
        if target == incoming || base == Some(incoming) {
            return target.clone();
        }
        // Une disposition différente ne mérite pas une question.
        let layout = matches!(field, Field::Position | Field::Order);
        if layout || base == Some(target) {
            return incoming.clone();
        }
        if !self.disputed.contains(&field) {
            self.disputed.push(field);
        }
        if self.take { incoming } else { target }.clone()
    }

    fn entity(&mut self, base: Option<&Entity>, target: &Entity, incoming: &Entity) -> Entity {
        match (target, incoming) {
            (Entity::System(t), Entity::System(i)) => combine_fields!(self, System, base, t, i,
                parent => Owner,
                name => Name,
                description => Description,
                strict_dependencies => StrictDependencies,
                position => Position,
                kind => Kind,
                comment => Comment,
                links => Links,
                target => Target,
                input => Input,
                output => Output,
                schedule => Schedule,
                recurrence => Recurrence,
                http_method => HttpMethod,
                route => Route,
                destination => Destination,
            )
            .into(),
            (Entity::MetadataField(t), Entity::MetadataField(i)) => {
                let mut out = combine_fields!(self, MetadataField, base, t, i,
                    owner => Owner,
                    name => Name,
                    description => Description,
                    required => Required,
                    scope => Scope,
                    order => Order,
                );
                let base = match base {
                    Some(Entity::MetadataField(base)) => Some(&base.kind),
                    _ => None,
                };
                out.kind = self.kind(base, &t.kind, &i.kind);
                out.into()
            }
            (Entity::MetadataValue(t), Entity::MetadataValue(i)) => {
                combine_fields!(self, MetadataValue, base, t, i, content => Content).into()
            }
            (Entity::Dependency(t), Entity::Dependency(i)) => {
                combine_fields!(self, Dependency, base, t, i,
                    from => From,
                    to => To,
                    description => Description,
                )
                .into()
            }
            (Entity::Class(t), Entity::Class(i)) => combine_fields!(self, Class, base, t, i,
                system => Owner,
                name => Name,
                description => Description,
                attributes_exhaustive => AttributesExhaustive,
                methods_exhaustive => MethodsExhaustive,
                position => Position,
                kind => Kind,
                comment => Comment,
                links => Links,
            )
            .into(),
            (Entity::Attribute(t), Entity::Attribute(i)) => {
                combine_fields!(self, Attribute, base, t, i,
                    class => Owner,
                    name => Name,
                    description => Description,
                    comment => Comment,
                    spec.ty => Type,
                    spec.passing => Passing,
                    order => Order,
                )
                .into()
            }
            (Entity::Method(t), Entity::Method(i)) => combine_fields!(self, Method, base, t, i,
                class => Owner,
                name => Name,
                description => Description,
                comment => Comment,
                order => Order,
            )
            .into(),
            (Entity::Parameter(t), Entity::Parameter(i)) => {
                combine_fields!(self, Parameter, base, t, i,
                    method => Owner,
                    name => Name,
                    description => Description,
                    comment => Comment,
                    spec.ty => Type,
                    spec.passing => Passing,
                    order => Order,
                )
                .into()
            }
            (Entity::ReturnValue(t), Entity::ReturnValue(i)) => {
                combine_fields!(self, ReturnValue, base, t, i,
                    description => Description,
                    comment => Comment,
                    spec.ty => Type,
                    spec.passing => Passing,
                )
                .into()
            }
            (Entity::IoValue(t), Entity::IoValue(i)) => combine_fields!(self, IoValue, base, t, i,
                owner => Owner,
                direction => Direction,
                name => Name,
                description => Description,
                comment => Comment,
                spec.ty => Type,
                spec.passing => Passing,
                order => Order,
            )
            .into(),
            // Impossible : le type d'entité fait partie de l'identifiant.
            _ => target.clone(),
        }
    }

    fn kind(
        &mut self,
        base: Option<&MetadataKind>,
        target: &MetadataKind,
        incoming: &MetadataKind,
    ) -> MetadataKind {
        use MetadataKind::Enumeration;
        match (target, incoming) {
            (Enumeration(t), Enumeration(i)) if t != i => {
                let base = match base {
                    Some(Enumeration(options)) => options.as_slice(),
                    _ => &[],
                };
                Enumeration(self.options(base, t, i))
            }
            _ => self.pick(Field::Kind, base, target, incoming),
        }
    }

    fn options(
        &mut self,
        base: &[MetadataOption],
        target: &[MetadataOption],
        incoming: &[MetadataOption],
    ) -> Vec<MetadataOption> {
        let find = |list: &[MetadataOption], id| list.iter().find(|o| o.id == id).cloned();
        let ids = |list: &[MetadataOption]| list.iter().map(|o| o.id).collect::<Vec<_>>();

        // L'ordre suit les changements s'ils l'ont modifié, sinon le projet.
        let shared = |list: &[MetadataOption], other: &[MetadataOption]| {
            let mut ids = ids(list);
            ids.retain(|id| other.iter().any(|o| o.id == *id));
            ids
        };
        let reordered = shared(base, incoming) != shared(incoming, base);
        let (mut order, guest) = match reordered {
            true => (ids(incoming), ids(target)),
            false => (ids(target), ids(incoming)),
        };
        // Une option propre à l'autre liste garde sa place après celle qui la précédait.
        let mut at = 0;
        for id in guest {
            match order.iter().position(|o| *o == id) {
                Some(found) => at = found + 1,
                None => {
                    order.insert(at, id);
                    at += 1;
                }
            }
        }

        let mut seen = HashSet::new();
        order.retain(|id| seen.insert(*id));
        order
            .into_iter()
            .filter_map(|id| {
                // `None` vaut « absente » : ajout, retrait et renommage suivent la même règle.
                let (base, target, incoming) =
                    (find(base, id), find(target, id), find(incoming, id));
                self.pick(Field::Kind, Some(&base), &target, &incoming)
            })
            .collect()
    }
}
