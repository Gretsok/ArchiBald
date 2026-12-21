//! Supprimer un gros système produit des milliers de changements : les décrire ne doit pas
//! comparer chacun à tous les autres.

use archibald_core::{
    Change, ChangeSet, Class, Entity, Method, MethodId, Parameter, ParameterId, Position, Project,
    ReturnValue, System, TypeSpec,
};
use archibald_export::describe_changes;
use archibald_i18n::Lang;
use std::time::{Duration, Instant};

#[test]
fn describing_a_huge_removal_stays_fast() {
    let root = System::new(None, "P", Position::default());
    let mut removed: Vec<Entity> = Vec::new();
    for c in 0..1_000 {
        let class = Class::new(root.id, format!("C{c}"), Position::default());
        for m in 0..5 {
            let method = Method {
                id: MethodId::new(),
                class: class.id,
                name: format!("m{m}"),
                description: String::new(),
                order: m,
                comment: String::new(),
            };
            for order in 0..2 {
                removed.push(Entity::Parameter(Parameter {
                    id: ParameterId::new(),
                    method: method.id,
                    name: format!("p{order}"),
                    description: String::new(),
                    spec: TypeSpec::default(),
                    order,
                    comment: String::new(),
                }));
            }
            removed.push(Entity::ReturnValue(ReturnValue {
                method: method.id,
                description: String::new(),
                spec: TypeSpec::default(),
                comment: String::new(),
            }));
            removed.push(method.into());
        }
        removed.push(class.into());
    }
    let after = Project::from_entities([root.clone().into()]).unwrap();
    let before =
        Project::from_entities(std::iter::once(root.into()).chain(removed.clone())).unwrap();
    let changes = ChangeSet(
        removed
            .into_iter()
            .map(|e| Change {
                before: Some(e),
                after: None,
            })
            .collect(),
    );

    let start = Instant::now();
    let lines = describe_changes(&before, &after, &changes, Lang::Fr);

    assert_eq!(lines.len(), 1_000);
    let methods = lines[0].details[0].before.as_deref();
    assert_eq!(methods, Some("m0, m1, m2, m3, m4"));
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
}
