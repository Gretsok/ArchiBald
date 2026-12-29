//! Ce qui rendrait plus claires les specs qu'une IA vient d'écrire. Contrairement aux
//! diagnostics, que l'utilisateur voit aussi, ces remarques ne portent que sur ce que l'IA a créé
//! et ne s'adressent qu'à elle : un petit modèle suit mieux une remarque précise sur son travail
//! qu'une règle lue plus tôt.

use crate::{refs::path_of, text::quoted};
use archibald_core::*;
use std::collections::BTreeSet;

/// `written` : ce que l'IA a créé. Une dépendance créée d'office n'en fait pas partie.
pub fn advise(project: &Project, written: &BTreeSet<EntityId>) -> Vec<String> {
    let systems: Vec<_> = written
        .iter()
        .filter_map(|id| match id {
            EntityId::System(id) => project.system(*id),
            _ => None,
        })
        .collect();
    let dependencies = written.iter().filter_map(|id| match id {
        EntityId::Dependency(id) => project.dependency(*id),
        _ => None,
    });
    [
        whole_groups_used(project, dependencies),
        no_data_structure(project, &systems),
        inputs_and_outputs_in_text(project, &systems),
        exit_points_nothing_uses(project, &systems),
        entry_points_without_action(project, &systems),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Tout ce qu'une transaction a créé et que `main` n'a pas, sauf les dépendances qu'un type
/// explique : elles ont pu être créées d'office.
pub fn written_since(main: &Project, project: &Project) -> BTreeSet<EntityId> {
    let is_new = |id: &EntityId| main.entity(*id).is_none();
    let system_of = |class| project.class(class).map(|c| c.system);
    let typed: BTreeSet<_> = project
        .type_uses()
        .filter_map(|(_, user, class)| Some((user, system_of(class)?)))
        .collect();
    let systems = project.systems().map(|s| EntityId::System(s.id));
    let dependencies = project
        .dependencies()
        .filter(|d| !typed.contains(&(d.from, d.to)))
        .map(|d| EntityId::Dependency(d.id));
    systems.chain(dependencies).filter(is_new).collect()
}

/// Quelques éléments entre guillemets, puis leur nombre.
fn listed(items: impl IntoIterator<Item = String>) -> Option<String> {
    const SHOWN: usize = 8;
    let mut items: Vec<_> = items.into_iter().collect();
    let hidden = items.len().saturating_sub(SHOWN);
    items.truncate(SHOWN);
    if hidden > 0 {
        items.push(format!("and {hidden} more"));
    }
    (!items.is_empty()).then(|| items.join("; "))
}

fn path(project: &Project, id: SystemId) -> String {
    quoted(&path_of(project, EntityId::System(id)))
}

fn actions_of(project: &Project, system: SystemId) -> Vec<String> {
    let children = project.child_systems(system);
    children
        .filter(|s| s.kind == SystemKind::Action)
        .map(|s| quoted(&s.name))
        .collect()
}

/// Le comportement doit être une action du système utilisé, pas le texte de la dépendance.
fn whole_groups_used<'a>(
    project: &Project,
    dependencies: impl Iterator<Item = &'a Dependency>,
) -> Option<String> {
    let whole = dependencies.filter_map(|d| {
        let used = project.system(d.to)?;
        let actions = actions_of(project, d.to);
        let is_group = match used.kind {
            SystemKind::Standard | SystemKind::Application => true,
            // Sans action, un service tiers est tout ce que l'on en sait.
            SystemKind::External => !actions.is_empty(),
            _ => false,
        };
        let offers = match actions.is_empty() {
            true => "it has no action yet".into(),
            false => format!("its actions: {}", actions.join(", ")),
        };
        is_group.then(|| {
            format!(
                "{} -> {} ({offers})",
                path(project, d.from),
                path(project, d.to)
            )
        })
    });
    let whole = listed(whole)?;
    Some(format!(
        "These dependencies point at a whole group, so nobody knows what is used in it: {whole}. \
         Replace each one by dependencies from the action or entry point that needs something to \
         the action it uses. Create the actions that are missing."
    ))
}

fn no_data_structure(project: &Project, systems: &[&System]) -> Option<String> {
    let has_action = systems.iter().any(|s| s.kind == SystemKind::Action);
    (has_action && project.classes().next().is_none()).then(|| {
        "The project has no data structure. Create a struct, a class or an enumeration for each \
         piece of data that its actions receive, return or keep, and use it as the type of their \
         inputs and outputs."
            .into()
    })
}

fn inputs_and_outputs_in_text(project: &Project, systems: &[&System]) -> Option<String> {
    let in_text = systems.iter().filter_map(|s| {
        let only_text = |direction, text: &str| {
            !text.trim().is_empty() && project.io_values(s.id, direction).is_empty()
        };
        // Une tâche part à une heure dite : elle ne reçoit d'ordinaire rien.
        let receives = s.kind != SystemKind::Task;
        let input = receives && only_text(IoDirection::Input, &s.input);
        let output = only_text(IoDirection::Output, &s.output);
        let what = match (input, output) {
            (true, true) => "input and output",
            (true, false) => "input",
            (false, true) => "output",
            (false, false) => return None,
        };
        Some(format!("{what} of {}", path(project, s.id)))
    });
    let in_text = listed(in_text)?;
    Some(format!(
        "These are only described in free text: {in_text}. Add typed values with create_io_value \
         (or in inputs and outputs at creation), using a data structure when there are several \
         fields. Then clear the text that says nothing more, such as \"none\"."
    ))
}

fn exit_points_nothing_uses(project: &Project, systems: &[&System]) -> Option<String> {
    let used: BTreeSet<_> = project.dependencies().map(|d| d.to).collect();
    let alone = systems
        .iter()
        .filter(|s| s.kind.is_exit_point() && !used.contains(&s.id))
        .map(|s| path(project, s.id));
    let alone = listed(alone)?;
    Some(format!(
        "Nothing triggers these exit points: {alone}. Add a dependency to each one from the action \
         or the task that uses it."
    ))
}

fn entry_points_without_action(project: &Project, systems: &[&System]) -> Option<String> {
    let users: BTreeSet<_> = project.dependencies().map(|d| d.from).collect();
    let alone = systems
        .iter()
        .filter(|s| s.kind.is_entry_point() && !users.contains(&s.id))
        .map(|s| path(project, s.id));
    let alone = listed(alone)?;
    Some(format!(
        "Nobody knows what these entry points start: {alone}. Add a dependency from each one to \
         the actions that do the work. Create them if needed."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::tests::after;
    use serde_json::{Value, json};

    /// Les conseils après ces opérations sur un projet vide.
    fn advice(ops: Value) -> Vec<String> {
        let before = Project::new("p");
        let after = after(&before, ops);
        advise(&after, &written_since(&before, &after))
    }

    #[test]
    fn a_dependency_on_a_group_asks_for_the_action_that_is_used() {
        let ops = json!([
            {"op": "create_system", "ref": "loop", "kind": "task", "name": "Loop"},
            {"op": "create_system", "ref": "combat", "name": "Combat"},
            {"op": "create_class", "system": "$combat", "name": "Enemy"},
            {"op": "create_system", "ref": "shop", "name": "Shop"},
            {"op": "create_system", "parent": "$shop", "kind": "action", "name": "Sell"},
            {"op": "create_dependency", "from": "$loop", "to": "$combat",
             "description": "moves the enemies"},
            {"op": "create_dependency", "from": "$loop", "to": "$shop"},
        ]);
        let advice = advice(ops);
        assert_eq!(advice.len(), 1, "{advice:?}");
        for expected in [
            "\"Loop\" -> \"Combat\" (it has no action yet)",
            "\"Loop\" -> \"Shop\" (its actions: \"Sell\")",
        ] {
            assert!(advice[0].contains(expected), "{advice:?}");
        }
    }

    #[test]
    fn a_dependency_that_types_explain_is_not_a_mistake() {
        let ops = json!([
            {"op": "create_system", "ref": "a", "name": "A"},
            {"op": "create_system", "ref": "b", "name": "B"},
            {"op": "create_class", "ref": "money", "system": "$b", "name": "Money"},
            {"op": "create_class", "system": "$a", "name": "Order",
             "attributes": [{"name": "total", "type": {"class": "$money"}}]},
        ]);
        assert!(advice(ops).is_empty());
    }

    #[test]
    fn free_text_unused_points_and_missing_data_are_noticed() {
        let ops = json!([
            {"op": "create_system", "ref": "pay", "kind": "external", "name": "Bank"},
            {"op": "create_system", "kind": "action", "name": "Charge",
             "input": "The amount", "outputs": [{"name": "receipt", "type": "String"}]},
            {"op": "create_system", "ref": "call", "kind": "http_call", "name": "Debit"},
            {"op": "create_system", "kind": "file", "name": "Export"},
            {"op": "create_system", "kind": "task", "name": "Purge", "input": "None"},
            {"op": "create_dependency", "from": "$call", "to": "$pay"},
        ]);
        let advice = advice(ops).join("\n");
        for expected in [
            "no data structure",
            "only described in free text: input of \"Charge\".",
            "Nothing triggers these exit points: \"Debit\"; \"Export\".",
            "what these entry points start: \"Purge\".",
        ] {
            assert!(advice.contains(expected), "{expected}\n{advice}");
        }
        assert!(!advice.contains("whole group"), "{advice}");
    }

    #[test]
    fn only_what_was_just_written_is_judged() {
        let old = after(
            &Project::new("p"),
            json!([{"op": "create_system", "kind": "file", "name": "Export"}]),
        );
        let new = after(&old, json!([{"op": "create_system", "name": "Billing"}]));
        assert!(advise(&new, &written_since(&old, &new)).is_empty());
    }
}
