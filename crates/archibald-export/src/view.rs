//! Requêtes partagées par les deux formats : ordre, chemins, métadonnées, systèmes externes.

use crate::labels::system_kind_tag;
use archibald_core::{
    Class, Dependency, Diagnostic, DiagnosticKind, MetadataContent, MetadataField, MetadataKind,
    MetadataOptionId, MetadataValue, Position, Project, System, SystemId, SystemKind, diagnose,
};
use archibald_i18n::Lang;
use std::collections::{BTreeMap, HashMap};

/// Tri déterministe : position verticale, horizontale, nom, puis identifiant.
pub(crate) fn sort_in_reading_order<T, I: Ord>(
    items: &mut [T],
    key: impl Fn(&T) -> (Position, &str, I),
) {
    items.sort_by(|a, b| {
        let (pa, na, ia) = key(a);
        let (pb, nb, ib) = key(b);
        pa.y.total_cmp(&pb.y)
            .then(pa.x.total_cmp(&pb.x))
            .then_with(|| na.cmp(nb))
            .then_with(|| ia.cmp(&ib))
    });
}

pub(crate) fn sort_classes(items: &mut [&Class]) {
    sort_in_reading_order(items, |c| (c.position, c.name.as_str(), c.id));
}

/// Actions offertes par `system`, dans l'ordre d'affichage.
pub(crate) fn actions_of(project: &Project, system: SystemId) -> Vec<&System> {
    let mut children = ordered_children(project, system);
    children.retain(|c| c.kind == SystemKind::Action);
    children
}

/// Ancêtres de `id`, racine en premier, lui-même exclu.
pub(crate) fn ancestors_from_root(project: &Project, id: SystemId) -> Vec<&System> {
    let mut ancestors: Vec<_> = project.ancestors_or_self(id).skip(1).collect();
    ancestors.reverse();
    ancestors
}

/// Systèmes enfants de `parent`, dans l'ordre d'affichage.
pub fn ordered_children(project: &Project, parent: SystemId) -> Vec<&System> {
    let mut v: Vec<_> = project.child_systems(parent).collect();
    sort_in_reading_order(&mut v, |s| (s.position, s.name.as_str(), s.id));
    v
}

pub(crate) fn ordered_classes(project: &Project, system: SystemId) -> Vec<&Class> {
    let mut v: Vec<_> = project.classes_of(system).collect();
    sort_classes(&mut v);
    v
}

/// Nom affiché : « Sans nom » si vide.
pub fn display_name(lang: Lang, name: &str) -> String {
    if name.trim().is_empty() {
        lang.tr("export.unnamed").to_owned()
    } else {
        name.to_owned()
    }
}

/// Noms de la racine jusqu'au système (noms bruts, éventuellement vides).
pub(crate) fn path_names(project: &Project, id: SystemId) -> Vec<&str> {
    let mut v: Vec<_> = project
        .ancestors_or_self(id)
        .map(|s| s.name.as_str())
        .collect();
    v.reverse();
    v
}

/// Chemin complet lisible : `Projet / Parent / Système`. Une référence sans nom à elle se nomme
/// d'après sa cible : `Projet / Parent / → Projet / Cible`.
pub fn path_label(project: &Project, id: SystemId, lang: Lang) -> String {
    let mut names: Vec<_> = project
        .ancestors_or_self(id)
        .map(|s| match reference_target(s) {
            Some(target) if s.name.trim().is_empty() && project.system(target).is_some() => {
                format!("→ {}", path_label(project, target, lang))
            }
            _ => display_name(lang, &s.name),
        })
        .collect();
    names.reverse();
    names.join(" / ")
}

/// Nom d'un système suivi de son genre, `Serveur (application)` ; une référence se lit `→ chemin
/// de la cible`. Pour les listes et les arbres, où chaque nœud n'a qu'une ligne.
pub fn system_label(project: &Project, id: SystemId, lang: Lang) -> String {
    let Some(s) = project.system(id) else {
        return display_name(lang, "");
    };
    if let Some(target) = reference_target(s).filter(|t| project.system(*t).is_some()) {
        return format!("→ {}", path_label(project, target, lang));
    }
    let name = display_name(lang, &s.name);
    match system_kind_tag(s.kind) {
        Some(tag) => format!("{name} ({})", lang.tr(tag)),
        None => name,
    }
}

/// Cible d'une référence ; `None` pour tout autre système.
pub(crate) fn reference_target(s: &System) -> Option<SystemId> {
    (s.kind == SystemKind::Reference)
        .then_some(s.target)
        .flatten()
}

/// Application la plus proche qui contient `id`, lui-même exclu.
pub(crate) fn enclosing_application(project: &Project, id: SystemId) -> Option<&System> {
    project
        .ancestors_or_self(id)
        .skip(1)
        .find(|s| s.kind == SystemKind::Application)
}

/// Périmètre réel d'un export : un identifiant inconnu donne la racine, une référence sa cible.
pub(crate) fn effective_scope(project: &Project, scope: SystemId) -> SystemId {
    let scope = project.reference_target_or_self(scope);
    if project.system(scope).is_some() {
        scope
    } else {
        project.root()
    }
}

pub(crate) fn is_in_scope(project: &Project, scope: SystemId, id: SystemId) -> bool {
    project.is_ancestor_or_self(scope, id)
}

/// Le scope et ses descendants, parents avant enfants, frères dans l'ordre d'affichage.
pub(crate) fn systems_in_scope(project: &Project, scope: SystemId) -> Vec<&System> {
    let mut out = Vec::new();
    let mut stack: Vec<&System> = project.system(scope).into_iter().collect();
    while let Some(s) = stack.pop() {
        out.push(s);
        stack.extend(ordered_children(project, s.id).into_iter().rev());
    }
    out
}

/// Dépendances rangées par système, en un seul passage, dans l'ordre d'affichage de l'autre bout.
#[derive(Default)]
pub(crate) struct DependenciesBySystem<'a> {
    outgoing: HashMap<SystemId, Vec<&'a Dependency>>,
    incoming: HashMap<SystemId, Vec<&'a Dependency>>,
}

impl<'a> DependenciesBySystem<'a> {
    pub fn of(project: &'a Project) -> Self {
        let mut out = Self::default();
        for d in project.dependencies() {
            out.outgoing.entry(d.from).or_default().push(d);
            out.incoming.entry(d.to).or_default().push(d);
        }
        let to: fn(&Dependency) -> SystemId = |d| d.to;
        let from: fn(&Dependency) -> SystemId = |d| d.from;
        for (lists, other) in [(&mut out.outgoing, to), (&mut out.incoming, from)] {
            for list in lists.values_mut() {
                sort_in_reading_order(list, |d| {
                    let s = project.system(other(d));
                    (
                        s.map_or(Position::default(), |s| s.position),
                        s.map_or("", |s| s.name.as_str()),
                        (other(d), d.id),
                    )
                });
            }
        }
        out
    }

    pub fn outgoing(&self, system: SystemId) -> &[&'a Dependency] {
        self.outgoing.get(&system).map_or(&[], Vec::as_slice)
    }

    pub fn incoming(&self, system: SystemId) -> &[&'a Dependency] {
        self.incoming.get(&system).map_or(&[], Vec::as_slice)
    }
}

/// Incohérences qu'aucune autre partie du document ne montre et qui touchent le périmètre : sans
/// elles, le lecteur trancherait au hasard.
pub(crate) fn unresolved_inconsistencies(project: &Project, scope: SystemId) -> Vec<Diagnostic> {
    let mut found = diagnose(project);
    found.retain(|d| match &d.kind {
        DiagnosticKind::MissingDependency { from, .. } => is_in_scope(project, scope, *from),
        DiagnosticKind::DependencyCycle { systems } => {
            systems.iter().any(|s| is_in_scope(project, scope, *s))
        }
        _ => false,
    });
    found
}

/// Un champ applicable à un système et sa valeur éventuelle (vide = non renseignée).
pub(crate) struct ApplicableField<'a> {
    pub field: &'a MetadataField,
    pub value: Option<&'a MetadataValue>,
}

/// Valeur renseignée : une valeur existante, ni texte vide ni option inconnue de l'énumération.
pub(crate) enum FilledValue<'a> {
    Text(&'a str),
    Option { id: String, label: Option<&'a str> },
}

impl ApplicableField<'_> {
    pub fn filled_value(&self) -> Option<FilledValue<'_>> {
        match &self.value?.content {
            MetadataContent::Text(t) if t.trim().is_empty() => None,
            MetadataContent::Text(t) => Some(FilledValue::Text(t)),
            MetadataContent::Option(id) => {
                let label = option_label(self.field, *id);
                let id = id.to_string();
                Some(FilledValue::Option { id, label })
            }
        }
    }
}

/// `None` si l'énumération n'a plus cette option.
pub(crate) fn option_label(field: &MetadataField, id: MetadataOptionId) -> Option<&str> {
    let MetadataKind::Enumeration(options) = &field.kind else {
        return None;
    };
    let option = options.iter().find(|o| o.id == id)?;
    Some(&option.label)
}

pub(crate) fn applicable_fields_of(
    project: &Project,
    system: SystemId,
) -> Vec<ApplicableField<'_>> {
    project
        .fields_applicable_to(system)
        .into_iter()
        .map(|field| ApplicableField {
            field,
            value: project.metadata_value(system, field.id),
        })
        .collect()
}

/// Ce qu'un périmètre utilise hors de lui, par lui-même ou par les dépendances de ses ancêtres (elles
/// valent pour tout leur contenu).
pub(crate) struct OutsideSystem<'a> {
    pub system: &'a System,
    /// Classes de ce système visées par un type du périmètre.
    pub classes: Vec<&'a Class>,
}

pub(crate) fn systems_used_outside_scope(
    project: &Project,
    scope: SystemId,
) -> Vec<OutsideSystem<'_>> {
    let inside = |id| is_in_scope(project, scope, id);
    let mut found: BTreeMap<SystemId, Vec<&Class>> = BTreeMap::new();
    for d in project.dependencies() {
        let available = inside(d.from) || is_in_scope(project, d.from, scope);
        if available && !inside(d.to) && project.system(d.to).is_some() {
            found.entry(d.to).or_default();
        }
    }
    for s in systems_in_scope(project, scope) {
        // Une référence montre sa cible ici : hors du périmètre, elle doit au moins y être nommée.
        if let Some(target) = reference_target(s).filter(|t| !inside(*t))
            && project.system(target).is_some()
        {
            found.entry(target).or_default();
        }
    }
    for (_, user, target) in project.type_uses() {
        let Some(target) = project.class(target) else {
            continue;
        };
        if inside(user) && !inside(target.system) {
            let classes = found.entry(target.system).or_default();
            if !classes.iter().any(|c| c.id == target.id) {
                classes.push(target);
            }
        }
    }
    let mut out: Vec<_> = found
        .into_iter()
        .filter_map(|(id, mut classes)| {
            sort_classes(&mut classes);
            Some(OutsideSystem {
                system: project.system(id)?,
                classes,
            })
        })
        .collect();
    sort_in_reading_order(&mut out, |e| {
        (e.system.position, e.system.name.as_str(), e.system.id)
    });
    out
}
