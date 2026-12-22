//! Noms des genres de nœuds, et ce que l'application propose de créer selon les règles du modèle.

use archibald_core::{HttpMethod, Project, SystemId, SystemKind};

/// Clé de traduction du nom d'un genre (« Tâche », « Endpoint HTTP »…).
pub fn label_key(kind: SystemKind) -> &'static str {
    match kind {
        SystemKind::Standard => "nodes.standard",
        SystemKind::Application => "nodes.application",
        SystemKind::External => "nodes.external",
        SystemKind::Action => "nodes.action",
        SystemKind::Task => "nodes.task",
        SystemKind::HttpEndpoint => "nodes.endpoint",
        SystemKind::Reference => "nodes.reference",
    }
}

/// Clé du nom donné à un nœud tout juste créé de ce genre.
pub fn new_name_key(kind: SystemKind) -> &'static str {
    match kind {
        SystemKind::Standard => "canvas.new_system",
        SystemKind::Application => "nodes.new_application",
        SystemKind::External => "nodes.new_external",
        SystemKind::Action => "nodes.new_action",
        SystemKind::Task => "nodes.new_task",
        SystemKind::HttpEndpoint => "nodes.new_endpoint",
        SystemKind::Reference => "nodes.new_reference",
    }
}

/// Méthode HTTP telle qu'on l'écrit ; rien si elle n'est pas précisée.
pub fn method_text(method: HttpMethod) -> &'static str {
    match method {
        HttpMethod::Unspecified => "",
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
        HttpMethod::Put => "PUT",
        HttpMethod::Patch => "PATCH",
        HttpMethod::Delete => "DELETE",
        HttpMethod::Head => "HEAD",
        HttpMethod::Options => "OPTIONS",
    }
}

/// Genres que l'on peut créer dans le graphe `graph`, dans l'ordre du menu. Le système classique
/// a son propre bouton ; le renvoi demande en plus une cible.
pub const OFFERED: [SystemKind; 6] = [
    SystemKind::Application,
    SystemKind::External,
    SystemKind::Action,
    SystemKind::Task,
    SystemKind::HttpEndpoint,
    SystemKind::Reference,
];

/// Genre du système dont on regarde le graphe ; la racine est toujours un système classique.
pub fn graph_kind(project: &Project, graph: SystemId) -> SystemKind {
    project
        .system(graph)
        .map_or(SystemKind::Standard, |s| s.kind)
}

/// Un nœud de ce genre peut-il naître dans ce graphe ?
pub fn allowed_in(project: &Project, graph: SystemId, kind: SystemKind) -> bool {
    graph_kind(project, graph).accepts_child(kind)
}

/// Des classes peuvent-elles naître dans ce graphe ?
pub fn classes_allowed_in(project: &Project, graph: SystemId) -> bool {
    graph_kind(project, graph).accepts_classes()
}

/// Systèmes qu'un renvoi placé dans `graph` peut viser : ni la racine, ni un renvoi, ni un système
/// dont le parent est `graph` ou l'un de ses descendants — un renvoi ne se place jamais plus haut
/// que sa cible dans sa propre branche.
pub fn reference_targets(project: &Project, graph: SystemId) -> Vec<SystemId> {
    project
        .systems()
        .filter(|s| s.kind != SystemKind::Reference)
        .filter(|s| {
            s.parent
                .is_some_and(|parent| !project.is_ancestor_or_self(graph, parent))
        })
        .map(|s| s.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, ChangeSet, Command, Entity, Position, System, Workspace};

    fn add(project: &mut Project, parent: SystemId, name: &str, kind: SystemKind) -> SystemId {
        let mut system = System::new(Some(parent), name, Position::default());
        system.kind = kind;
        let id = system.id;
        project.apply(&ChangeSet(vec![Change::created(system)]));
        id
    }

    #[test]
    fn only_kinds_the_graph_accepts_are_offered() {
        let mut p = Project::new("P");
        let root = p.root();
        let external = add(&mut p, root, "Banque", SystemKind::External);
        let task = add(&mut p, root, "Nuit", SystemKind::Task);
        assert!(allowed_in(&p, root, SystemKind::Task));
        assert!(allowed_in(&p, external, SystemKind::Action));
        assert!(!allowed_in(&p, external, SystemKind::Task));
        assert!(!classes_allowed_in(&p, external));
        assert!(!allowed_in(&p, task, SystemKind::Action));
        assert!(classes_allowed_in(&p, root));
    }

    /// La règle de l'interface est celle du modèle : chaque cible proposée est acceptée.
    #[test]
    fn a_reference_never_sits_above_its_target() {
        let mut p = Project::new("P");
        let root = p.root();
        let a = add(&mut p, root, "A", SystemKind::Standard);
        let a1 = add(&mut p, a, "A1", SystemKind::Standard);
        let a11 = add(&mut p, a1, "A11", SystemKind::Standard);
        let b = add(&mut p, root, "B", SystemKind::Standard);
        let in_a = reference_targets(&p, a);
        assert!(!in_a.contains(&a1), "a1 is right under a");
        assert!(!in_a.contains(&a11), "a11 is lower in a's branch");
        assert!(in_a.contains(&b));
        assert!(in_a.contains(&a), "from inside the target itself");
        assert!(!in_a.contains(&root));
        let in_a11 = reference_targets(&p, a11);
        assert!(in_a11.contains(&a1), "from below the target");
        for (graph, targets) in [(a, in_a), (a11, in_a11)] {
            for target in targets {
                let mut workspace = Workspace::new(p.clone());
                let mut reference = System::new(Some(graph), "R", Position::default());
                reference.kind = SystemKind::Reference;
                reference.target = Some(target);
                let created = workspace.execute(Command::Create(Entity::System(reference)));
                assert!(created.is_ok(), "{created:?}");
            }
        }
    }
}
