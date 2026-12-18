//! Requêtes partagées par les deux formats : ordre, chemins, métadonnées, systèmes externes.

use archibald_core::{
    Class, Dependency, Diagnostic, DiagnosticKind, MetadataContent, MetadataField, MetadataKind,
    MetadataValue, Position, Project, System, SystemId, diagnose,
};
use archibald_i18n::Lang;
use std::collections::{BTreeMap, HashMap};

/// Tri déterministe : position verticale, horizontale, nom, puis identifiant.
pub(crate) fn sort_placed<T, I: Ord>(items: &mut [T], key: impl Fn(&T) -> (Position, &str, I)) {
    items.sort_by(|a, b| {
        let (pa, na, ia) = key(a);
        let (pb, nb, ib) = key(b);
        pa.y.total_cmp(&pb.y)
            .then(pa.x.total_cmp(&pb.x))
            .then_with(|| na.cmp(nb))
            .then_with(|| ia.cmp(&ib))
    });
}

pub(crate) fn sort_systems(items: &mut [&System]) {
    sort_placed(items, |s| (s.position, s.name.as_str(), s.id));
}

pub(crate) fn sort_classes(items: &mut [&Class]) {
    sort_placed(items, |c| (c.position, c.name.as_str(), c.id));
}

/// Systèmes enfants de `parent`, dans l'ordre d'affichage.
pub fn ordered_children(project: &Project, parent: SystemId) -> Vec<&System> {
    let mut v: Vec<_> = project.child_systems(parent).collect();
    sort_systems(&mut v);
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

/// Chemin complet lisible : `Projet / Parent / Système`.
pub fn path_label(project: &Project, id: SystemId, lang: Lang) -> String {
    path_names(project, id)
        .into_iter()
        .map(|n| display_name(lang, n))
        .collect::<Vec<_>>()
        .join(" / ")
}

pub(crate) fn in_subtree(project: &Project, scope: SystemId, id: SystemId) -> bool {
    project.is_ancestor_or_self(scope, id)
}

/// Le scope et ses descendants, parents avant enfants, frères dans l'ordre d'affichage.
pub(crate) fn subtree(project: &Project, scope: SystemId) -> Vec<&System> {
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
pub(crate) struct Dependencies<'a> {
    outgoing: HashMap<SystemId, Vec<&'a Dependency>>,
    incoming: HashMap<SystemId, Vec<&'a Dependency>>,
}

impl<'a> Dependencies<'a> {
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
                sort_placed(list, |d| {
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
pub(crate) fn issues(project: &Project, scope: SystemId) -> Vec<Diagnostic> {
    let mut found = diagnose(project);
    found.retain(|d| match &d.kind {
        DiagnosticKind::MissingDependency { from, .. } => in_subtree(project, scope, *from),
        DiagnosticKind::DependencyCycle { systems } => {
            systems.iter().any(|s| in_subtree(project, scope, *s))
        }
        _ => false,
    });
    found
}

/// Comme `Lang::tr_with`, en un seul passage : un nom saisi qui contient `{value}` n'est pas pris
/// pour un emplacement à remplir.
pub(crate) fn fill(lang: Lang, key: &'static str, args: &[(&str, &str)]) -> String {
    let mut rest = lang.tr(key);
    let mut out = String::with_capacity(rest.len());
    while let Some(start) = rest.find('{') {
        let (before, tail) = rest.split_at(start);
        out.push_str(before);
        let known = tail.find('}').and_then(|end| {
            let value = args.iter().find(|(name, _)| *name == &tail[1..end])?.1;
            Some((value, &tail[end + 1..]))
        });
        let (text, next) = known.unwrap_or_else(|| tail.split_at(1));
        out.push_str(text);
        rest = next;
    }
    out.push_str(rest);
    out
}

/// Un champ applicable à un système et sa valeur éventuelle (vide = non renseignée).
pub(crate) struct MetaEntry<'a> {
    pub field: &'a MetadataField,
    pub value: Option<&'a MetadataValue>,
}

/// Valeur renseignée : une valeur existante, ni texte vide ni option inconnue de l'énumération.
pub(crate) enum Resolved<'a> {
    Text(&'a str),
    Option { id: String, label: Option<&'a str> },
}

impl MetaEntry<'_> {
    pub fn resolved(&self) -> Option<Resolved<'_>> {
        match &self.value?.content {
            MetadataContent::Text(t) if t.trim().is_empty() => None,
            MetadataContent::Text(t) => Some(Resolved::Text(t)),
            MetadataContent::Option(id) => {
                let label = match &self.field.kind {
                    MetadataKind::Enumeration(options) => options
                        .iter()
                        .find(|o| o.id == *id)
                        .map(|o| o.label.as_str()),
                    MetadataKind::FreeText => None,
                };
                Some(Resolved::Option {
                    id: id.to_string(),
                    label,
                })
            }
        }
    }
}

pub(crate) fn metadata_of(project: &Project, system: SystemId) -> Vec<MetaEntry<'_>> {
    project
        .fields_applicable_to(system)
        .into_iter()
        .map(|field| MetaEntry {
            field,
            value: project.metadata_value(system, field.id),
        })
        .collect()
}

/// Ce qu'un périmètre utilise hors de lui, par lui-même ou par les dépendances de ses ancêtres (elles
/// valent pour tout leur contenu).
pub(crate) struct External<'a> {
    pub system: &'a System,
    /// Classes de ce système visées par un type du périmètre.
    pub classes: Vec<&'a Class>,
}

pub(crate) fn externals(project: &Project, scope: SystemId) -> Vec<External<'_>> {
    let inside = |id| in_subtree(project, scope, id);
    let mut found: BTreeMap<SystemId, Vec<&Class>> = BTreeMap::new();
    for d in project.dependencies() {
        let available = inside(d.from) || in_subtree(project, d.from, scope);
        if available && !inside(d.to) && project.system(d.to).is_some() {
            found.entry(d.to).or_default();
        }
    }
    for (_, owner, target) in project.type_references() {
        let (Some(owner), Some(target)) = (project.class(owner), project.class(target)) else {
            continue;
        };
        if inside(owner.system) && !inside(target.system) {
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
            Some(External {
                system: project.system(id)?,
                classes,
            })
        })
        .collect();
    sort_placed(&mut out, |e| {
        (e.system.position, e.system.name.as_str(), e.system.id)
    });
    out
}
