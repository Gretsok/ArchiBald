use crate::{
    ClassKind, ContextLinkId, EntityId, LinkReach, MetadataContent, MetadataField, MetadataFieldId,
    Project, SystemId, SystemKind,
};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiagnosticKind {
    /// Nom vide (tout type d'entité nommée).
    MissingName,
    /// Deux nœuds d'un même graphe portent le même nom.
    DuplicateName,
    /// Système non racine sans description de responsabilité.
    MissingDescription,
    /// Champ obligatoire non renseigné ; `target` est le système.
    MissingMetadata { field: String },
    /// Un type vise une classe d'un système dont on ne dépend pas ; `target` est l'élément typé.
    MissingDependency { from: SystemId, to: SystemId },
    /// Dépendance sans description alors que le système de départ est strict.
    UndescribedDependency,
    /// Dépendances circulaires entre systèmes ; `target` est un système du cycle.
    DependencyCycle { systems: Vec<SystemId> },
    /// Action ou point d'entrée dont ni l'entrée ni la sortie ne sont décrites.
    MissingIo,
    /// Tâche sans moment de lancement ni répétition.
    MissingSchedule,
    /// Point d'entrée HTTP sans route.
    MissingRoute,
    /// Point de sortie sans adresse, chemin, canal ou destinataire.
    MissingDestination,
    /// Énumération sans variante.
    EmptyEnumeration,
    /// Point d'entrée qu'aucune application ne contient.
    EntryPointOutsideApplication,
    /// Point de sortie qu'aucune application ne contient.
    ExitPointOutsideApplication,
    /// Chemin local absolu ou qui sort du dossier du projet (`..`) ; `target` porte le lien.
    LinkOutsideProject { link: ContextLinkId },
    /// Adresse `file:` : elle vise un fichier de la machine de qui l'ouvre.
    LinkToLocalFile { link: ContextLinkId },
    /// Adresse ni web ni de courriel : l'application ne l'ouvre pas.
    LinkUnsupported { link: ContextLinkId },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Diagnostic {
    pub severity: Severity,
    pub target: EntityId,
    pub kind: DiagnosticKind,
}

/// Contrôle la cohérence des specs, du plus grave au moins grave. N'empêche jamais de travailler.
///
/// À gravité égale, l'ordre ne dépend que du contenu du projet : la liste ne saute pas à l'écran.
pub fn diagnose(project: &Project) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    missing_dependencies(project, &mut out);
    missing_names(project, &mut out);
    duplicate_names(project, &mut out);
    missing_metadata(project, &mut out);
    undescribed_dependencies(project, &mut out);
    dependency_cycles(project, &mut out);
    missing_descriptions(project, &mut out);
    incomplete_nodes(project, &mut out);
    suspicious_links(project, &mut out);
    out.sort_by_key(|d| Reverse(d.severity));
    out
}

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

fn warning(target: EntityId, kind: DiagnosticKind) -> Diagnostic {
    Diagnostic {
        severity: Severity::Warning,
        target,
        kind,
    }
}

fn info(target: EntityId, kind: DiagnosticKind) -> Diagnostic {
    Diagnostic {
        severity: Severity::Info,
        target,
        kind,
    }
}

fn missing_dependencies(project: &Project, out: &mut Vec<Diagnostic>) {
    // Beaucoup de types relient les mêmes systèmes : un seul calcul par couple.
    let mut satisfied = HashMap::new();
    for (target, from, used) in project.type_uses() {
        let Some(used) = project.class(used) else {
            continue;
        };
        let to = used.system;
        let satisfied = satisfied
            .entry((from, to))
            .or_insert_with(|| project.can_use_types_of(from, to));
        if !*satisfied {
            out.push(Diagnostic {
                severity: Severity::Error,
                target,
                kind: DiagnosticKind::MissingDependency { from, to },
            });
        }
    }
}

fn missing_names(project: &Project, out: &mut Vec<Diagnostic>) {
    // Une référence s'affiche sous le nom de sa cible : le sien est facultatif.
    let systems = (project
        .systems()
        .filter(|s| s.kind != SystemKind::Reference))
    .map(|e| (EntityId::System(e.id), &e.name));
    let fields = (project.metadata_fields()).map(|e| (EntityId::MetadataField(e.id), &e.name));
    let classes = project.classes().map(|e| (EntityId::Class(e.id), &e.name));
    let attributes = (project.attributes()).map(|e| (EntityId::Attribute(e.id), &e.name));
    let methods = project.methods().map(|e| (EntityId::Method(e.id), &e.name));
    let parameters = (project.parameters()).map(|e| (EntityId::Parameter(e.id), &e.name));
    let io_values = (project.all_io_values()).map(|e| (EntityId::IoValue(e.id), &e.name));
    let nodes_and_fields = systems.chain(fields).chain(classes);
    let members = attributes.chain(methods).chain(parameters).chain(io_values);
    let unnamed = (nodes_and_fields.chain(members)).filter(|(_, name)| is_blank(name));
    out.extend(unnamed.map(|(id, _)| warning(id, DiagnosticKind::MissingName)));
}

/// Un diagnostic sur chaque homonyme : tous sont à départager.
fn duplicate_names(project: &Project, out: &mut Vec<Diagnostic>) {
    let systems = project
        .systems()
        .filter(|s| s.kind != SystemKind::Reference)
        .filter_map(|s| Some((s.parent?, EntityId::System(s.id), &s.name)));
    let classes = project
        .classes()
        .map(|c| (c.system, EntityId::Class(c.id), &c.name));
    let nodes: Vec<_> = systems
        .chain(classes)
        .filter(|(_, _, name)| !is_blank(name))
        .map(|(graph, id, name)| ((graph, name.trim().to_lowercase()), id))
        .collect();
    let mut counts: HashMap<_, usize> = HashMap::new();
    for (key, _) in &nodes {
        *counts.entry(key).or_default() += 1;
    }
    let duplicates = nodes.iter().filter(|(key, _)| counts[key] > 1);
    out.extend(duplicates.map(|(_, id)| warning(*id, DiagnosticKind::DuplicateName)));
}

fn missing_metadata(project: &Project, out: &mut Vec<Diagnostic>) {
    let filled = |system: SystemId, field: MetadataFieldId| {
        let value = project.metadata_value(system, field);
        value.is_some_and(|v| !matches!(&v.content, MetadataContent::Text(t) if is_blank(t)))
    };
    // Chaque système hérite de la liste de son parent, partagée tant qu'un niveau n'ajoute rien.
    let mut pending: Vec<(SystemId, Rc<Vec<&MetadataField>>)> =
        vec![(project.root(), Rc::default())];
    while let Some((id, required)) = pending.pop() {
        // Une référence ne porte aucune métadonnée, et ne contient rien.
        if project.is_reference(id) {
            continue;
        }
        let own = project.own_fields(id).into_iter().filter(|f| f.required);
        let applicable = required.iter().copied().chain(own);
        for field in applicable.filter(|f| !filled(id, f.id)) {
            let field = field.name.clone();
            let kind = DiagnosticKind::MissingMetadata { field };
            out.push(warning(EntityId::System(id), kind));
        }
        let mut added = project.fields_transmitted_by(id);
        added.retain(|f| f.required);
        let inherited = match added.is_empty() {
            true => required,
            false => Rc::new(required.iter().copied().chain(added).collect()),
        };
        pending.extend(project.child_systems(id).map(|s| (s.id, inherited.clone())));
    }
}

fn undescribed_dependencies(project: &Project, out: &mut Vec<Diagnostic>) {
    let strict = |id| project.system(id).is_some_and(|s| s.strict_dependencies);
    let vague = project
        .dependencies()
        .filter(|d| is_blank(&d.description) && strict(d.from));
    out.extend(vague.map(|d| {
        let target = EntityId::Dependency(d.id);
        warning(target, DiagnosticKind::UndescribedDependency)
    }));
}

fn missing_descriptions(project: &Project, out: &mut Vec<Diagnostic>) {
    let vague = project.systems().filter(|s| {
        s.parent.is_some() && s.kind != SystemKind::Reference && is_blank(&s.description)
    });
    out.extend(vague.map(|s| info(EntityId::System(s.id), DiagnosticKind::MissingDescription)));
}

/// Ce que chaque genre de nœud gagne à préciser.
fn incomplete_nodes(project: &Project, out: &mut Vec<Diagnostic>) {
    for system in project.systems() {
        let target = EntityId::System(system.id);
        if system.kind.has_io()
            && is_blank(&system.input)
            && is_blank(&system.output)
            && project.io_value_ids(system.id).next().is_none()
        {
            out.push(info(target, DiagnosticKind::MissingIo));
        }
        match system.kind {
            SystemKind::Task if is_blank(&system.schedule) && is_blank(&system.recurrence) => {
                out.push(warning(target, DiagnosticKind::MissingSchedule));
            }
            SystemKind::HttpEndpoint if is_blank(&system.route) => {
                out.push(warning(target, DiagnosticKind::MissingRoute));
            }
            SystemKind::HttpCall if is_blank(&system.route) => {
                out.push(warning(target, DiagnosticKind::MissingDestination));
            }
            kind if kind.has_destination() && is_blank(&system.destination) => {
                out.push(warning(target, DiagnosticKind::MissingDestination));
            }
            _ => {}
        }
        let outside = match system.kind {
            kind if kind.is_entry_point() => DiagnosticKind::EntryPointOutsideApplication,
            kind if kind.is_exit_point() => DiagnosticKind::ExitPointOutsideApplication,
            _ => continue,
        };
        let mut ancestors = project.ancestors_or_self(system.id).skip(1);
        if !ancestors.any(|s| s.kind == SystemKind::Application) {
            out.push(info(target, outside));
        }
    }
    let empty = project
        .classes()
        .filter(|c| c.kind == ClassKind::Enumeration && project.attributes_of(c.id).is_empty());
    out.extend(empty.map(|c| warning(EntityId::Class(c.id), DiagnosticKind::EmptyEnumeration)));
}

fn suspicious_links(project: &Project, out: &mut Vec<Diagnostic>) {
    let systems = project
        .systems()
        .map(|s| (EntityId::System(s.id), &s.links));
    let classes = project.classes().map(|c| (EntityId::Class(c.id), &c.links));
    for (target, links) in systems.chain(classes) {
        out.extend(links.iter().filter_map(|l| {
            let link = l.id;
            let kind = match l.reach() {
                LinkReach::LocalFile => DiagnosticKind::LinkToLocalFile { link },
                LinkReach::OutsideProject => DiagnosticKind::LinkOutsideProject { link },
                // Adresse pas encore écrite : rien à craindre ni à dire.
                LinkReach::Unsupported if !is_blank(&l.target) => {
                    DiagnosticKind::LinkUnsupported { link }
                }
                LinkReach::Unsupported | LinkReach::Expected => return None,
            };
            Some(warning(target, kind))
        }));
    }
}

fn dependency_cycles(project: &Project, out: &mut Vec<Diagnostic>) {
    // `systems` est trié par id : numéros et composantes sont donc stables.
    let ids: Vec<_> = project.systems().map(|s| s.id).collect();
    let numbers: HashMap<_, _> = ids.iter().enumerate().map(|(n, id)| (*id, n)).collect();
    let mut edges = vec![Vec::new(); ids.len()];
    for d in project.dependencies() {
        if let (Some(from), Some(to)) = (numbers.get(&d.from), numbers.get(&d.to)) {
            edges[*from].push(*to);
        }
    }
    let mut cycles = strongly_connected_components(&edges);
    cycles.retain(|c| c.len() > 1);
    cycles.iter_mut().for_each(|c| c.sort_unstable());
    cycles.sort_unstable();
    for cycle in cycles {
        let systems: Vec<_> = cycle.into_iter().map(|n| ids[n]).collect();
        let target = EntityId::System(systems[0]);
        out.push(warning(target, DiagnosticKind::DependencyCycle { systems }));
    }
}

/// Composantes fortement connexes (Tarjan), sans récursion : une longue chaîne de dépendances ne
/// doit pas faire déborder la pile.
fn strongly_connected_components(edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    const UNSEEN: usize = usize::MAX;
    // Rang de découverte d'un nœud, et le plus petit rang qu'il peut rejoindre.
    let mut order = vec![UNSEEN; edges.len()];
    let mut low = vec![UNSEEN; edges.len()];
    let mut open = vec![false; edges.len()];
    let mut stack = Vec::new();
    let mut components = Vec::new();
    let mut seen = 0;
    for start in 0..edges.len() {
        if order[start] != UNSEEN {
            continue;
        }
        // (nœud, prochaine arête à suivre)
        let mut calls = vec![(start, 0)];
        while let Some((node, edge)) = calls.pop() {
            if edge == 0 {
                (order[node], low[node]) = (seen, seen);
                seen += 1;
                stack.push(node);
                open[node] = true;
            } else {
                // Retour de l'arête précédente.
                let child = edges[node][edge - 1];
                if open[child] {
                    low[node] = low[node].min(low[child]);
                }
            }
            if let Some(&next) = edges[node].get(edge) {
                calls.push((node, edge + 1));
                if order[next] == UNSEEN {
                    calls.push((next, 0));
                }
            } else if low[node] == order[node] {
                let first = stack.iter().rposition(|n| *n == node).unwrap_or(0);
                let component = stack.split_off(first);
                component.iter().for_each(|n| open[*n] = false);
                components.push(component);
            }
        }
    }
    components
}
