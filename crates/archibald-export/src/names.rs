//! Noms tels que le Markdown les écrit : sans ambiguïté même si un nom est vide, contient un
//! séparateur ou est porté par plusieurs voisins.

use crate::view::*;
use archibald_core::{Class, ClassId, Project, SystemId, TypeRef};
use archibald_i18n::Lang;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};

/// Remplace ce qui ne se voit pas mais change la lecture : commandes de terminal, inversion du
/// sens d'écriture, caractères « étiquettes » qui cachent du texte à un humain, pas à une IA.
pub(crate) fn visible(c: char) -> char {
    match c {
        '\n' | '\t' => c,
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{e0000}'..='\u{e007f}' => '\u{fffd}',
        c if c.is_control() => '\u{fffd}',
        c => c,
    }
}

/// Texte ramené à une ligne, caractères invisibles ou de commande neutralisés : sûr dans un titre
/// comme dans un terminal.
pub fn one_line(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").chars().map(visible).collect()
}

/// Conventions employées dans le document : le mode d'emploi n'explique que celles-là.
#[derive(Default)]
pub(crate) struct NamingConventions {
    pub unnamed: Cell<bool>,
    pub quoted: Cell<bool>,
    pub numbered: Cell<bool>,
}

/// Noms prêts à écrire dans le document. Les homonymes sont repérés une fois pour toutes : sans
/// numéro, deux voisins de même nom seraient indiscernables pour le lecteur.
pub(crate) struct DocumentNames<'a> {
    project: &'a Project,
    lang: Lang,
    pub conventions: NamingConventions,
    /// Numéro parmi les voisins de même nom ; absent si le nom est seul.
    systems: HashMap<SystemId, usize>,
    classes: HashMap<ClassId, usize>,
    class_names: HashSet<String>,
}

/// Les séparateurs des chemins et des signatures, et nos propres marques.
fn needs_quotes(name: &str) -> bool {
    const SEPARATORS: [&str; 8] = [" / ", ": ", ", ", "->", "(", ")", "\"", " #"];
    SEPARATORS.iter().any(|s| name.contains(s))
        || name.starts_with(['/', '?'])
        || name.ends_with(['/', ':', ','])
}

/// Numérote, dans l'ordre donné, les éléments qui partagent un nom.
fn number_homonyms<I: Copy + Eq + std::hash::Hash>(
    items: &[(I, String)],
    out: &mut HashMap<I, usize>,
) {
    let mut seen: HashMap<&str, Vec<I>> = HashMap::new();
    for (id, name) in items {
        seen.entry(name).or_default().push(*id);
    }
    for same in seen.values().filter(|same| same.len() > 1) {
        out.extend(same.iter().enumerate().map(|(i, id)| (*id, i + 1)));
    }
}

impl<'a> DocumentNames<'a> {
    pub fn new(project: &'a Project, lang: Lang) -> Self {
        let (mut systems, mut classes) = (HashMap::new(), HashMap::new());
        for s in project.systems() {
            let children = ordered_children(project, s.id);
            let children: Vec<_> = children.iter().map(|c| (c.id, one_line(&c.name))).collect();
            number_homonyms(&children, &mut systems);
            let own = ordered_classes(project, s.id);
            let own: Vec<_> = own.iter().map(|c| (c.id, one_line(&c.name))).collect();
            number_homonyms(&own, &mut classes);
        }
        Self {
            project,
            lang,
            conventions: NamingConventions::default(),
            systems,
            classes,
            class_names: project.classes().map(|c| one_line(&c.name)).collect(),
        }
    }

    /// Nom d'un élément, à placer dans du code.
    pub fn name(&self, name: &str) -> String {
        let name = one_line(name);
        if name.is_empty() {
            self.conventions.unnamed.set(true);
            self.lang.tr("export.unnamed_marker").to_owned()
        } else if needs_quotes(&name) {
            self.conventions.quoted.set(true);
            format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            name
        }
    }

    fn numbered(&self, name: &str, number_homonyms: Option<&usize>) -> String {
        let name = self.name(name);
        match number_homonyms {
            Some(n) => {
                self.conventions.numbered.set(true);
                format!("{name} #{n}")
            }
            None => name,
        }
    }

    pub fn system(&self, id: SystemId) -> String {
        let name = self.project.system(id).map_or("", |s| s.name.as_str());
        self.numbered(name, self.systems.get(&id))
    }

    pub fn path(&self, id: SystemId) -> String {
        let mut path: Vec<_> = self
            .project
            .ancestors_or_self(id)
            .map(|s| self.system(s.id))
            .collect();
        path.reverse();
        path.join(" / ")
    }

    pub fn class(&self, class: &Class) -> String {
        self.numbered(&class.name, self.classes.get(&class.id))
    }

    pub fn class_path(&self, class: &Class) -> String {
        format!("{} / {}", self.path(class.system), self.class(class))
    }

    /// Type vu depuis `owner` : une classe d'un autre système est qualifiée par son chemin, un type
    /// externe qui se lirait comme une classe du projet est marqué.
    pub fn type_name(&self, owner: SystemId, ty: &TypeRef) -> String {
        match ty {
            TypeRef::Unspecified => "?".to_owned(),
            TypeRef::External(t) => {
                let t = one_line(t);
                if t.is_empty() {
                    "?".to_owned()
                } else if t == "?" || t.contains(" / ") || self.class_names.contains(&t) {
                    format!("{t} ({})", self.lang.tr("export.outside_project"))
                } else {
                    t
                }
            }
            TypeRef::Class(id) => match self.project.class(*id) {
                Some(c) if c.system == owner => self.class(c),
                Some(c) => self.class_path(c),
                None => self.lang.tr("export.unknown_type").to_owned(),
            },
            TypeRef::List(item) => format!("List<{}>", self.type_name(owner, item)),
            TypeRef::Map(key, value) => format!(
                "Map<{}, {}>",
                self.type_name(owner, key),
                self.type_name(owner, value)
            ),
        }
    }
}
