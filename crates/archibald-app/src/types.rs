//! Écriture et lecture des types dans un champ de texte.
//!
//! Chaque classe du projet a un libellé unique, qualifié par son système (`Paiement / Carte`).
//! Choisir ce libellé désigne la classe ; tout autre texte est un type externe au projet.

use crate::rank::rank;
use archibald_core::{ClassId, Project, SystemId, TypeRef};
use archibald_export::{display_name, path_label};
use archibald_i18n::Lang;
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub struct ClassLabels {
    labels: BTreeMap<ClassId, String>,
    by_label: HashMap<String, ClassId>,
    by_name: HashMap<String, Vec<(SystemId, ClassId)>>,
}

impl ClassLabels {
    pub fn new(project: &Project, lang: Lang) -> Self {
        let short = |class: &archibald_core::Class| {
            let system = project.system(class.system).map_or("", |s| &s.name);
            let name = display_name(lang, &class.name);
            format!("{} / {name}", display_name(lang, system))
        };
        let mut uses: HashMap<String, usize> = HashMap::new();
        for class in project.classes() {
            *uses.entry(short(class)).or_default() += 1;
        }
        let mut out = Self::default();
        for class in project.classes() {
            let mut label = short(class);
            if uses[&label] > 1 {
                let path = path_label(project, class.system, lang);
                label = format!("{path} / {}", display_name(lang, &class.name));
            }
            // Deux classes de même chemin complet : un numéro les sépare.
            let base = label.clone();
            let mut copy = 2;
            while out.by_label.contains_key(&label) {
                label = format!("{base} ({copy})");
                copy += 1;
            }
            out.by_label.insert(label.clone(), class.id);
            out.labels.insert(class.id, label);
            let name = class.name.trim();
            if !name.is_empty() {
                let same_name = out.by_name.entry(name.to_owned()).or_default();
                same_name.push((class.system, class.id));
            }
        }
        out
    }

    pub fn label(&self, class: ClassId) -> &str {
        self.labels.get(&class).map_or("", String::as_str)
    }

    /// Texte du champ pour ce type, vu depuis `from` : le nom seul s'il suffit à désigner la classe.
    pub fn display(&self, project: &Project, ty: &TypeRef, from: SystemId) -> String {
        match ty {
            TypeRef::Unspecified => String::new(),
            TypeRef::External(text) => text.clone(),
            TypeRef::Class(id) => match project.class(*id) {
                Some(class) if self.parse(&class.name, from) == *ty => class.name.trim().to_owned(),
                _ => self.label(*id).to_owned(),
            },
            TypeRef::List(item) => format!("List<{}>", self.display(project, item, from)),
            TypeRef::Map(key, value) => format!(
                "Map<{}, {}>",
                self.display(project, key, from),
                self.display(project, value, from)
            ),
        }
    }

    /// Le nom seul d'une classe est accepté s'il ne laisse aucun doute : classe du même système,
    /// ou seule de ce nom dans le projet.
    pub fn parse(&self, text: &str, from: SystemId) -> TypeRef {
        let text = text.trim();
        if text.is_empty() {
            return TypeRef::Unspecified;
        }
        if let Some(class) = self.by_label.get(text) {
            return TypeRef::Class(*class);
        }
        let candidates = self.by_name.get(text).map_or(&[][..], Vec::as_slice);
        let mut local = candidates.iter().filter(|(system, _)| *system == from);
        match (local.next(), local.next(), candidates) {
            (Some((_, class)), None, _) | (None, None, [(_, class)]) => TypeRef::Class(*class),
            _ => TypeRef::External(text.to_owned()),
        }
    }

    /// Classes qui correspondent au texte, les plus proches d'abord.
    pub fn suggestions(&self, text: &str, limit: usize) -> Vec<(ClassId, &str)> {
        let mut found: Vec<_> = self
            .labels
            .iter()
            .filter_map(|(id, label)| {
                let name = label.rsplit(" / ").next().unwrap_or(label);
                let by_name = rank(text, name);
                let by_label = rank(text, label).map(|r| r + 50);
                let best = by_name.into_iter().chain(by_label).min()?;
                Some((best, label.as_str(), *id))
            })
            .collect();
        found.sort();
        found.truncate(limit);
        found.into_iter().map(|(_, l, id)| (id, l)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, ChangeSet, Class, Position, System};

    struct Fixture {
        project: Project,
        catalogue: SystemId,
        paiement: SystemId,
    }

    fn add(project: &mut Project, entity: impl Into<archibald_core::Entity>) {
        project.apply(&ChangeSet(vec![Change::created(entity)]));
    }

    fn fixture() -> Fixture {
        let mut project = Project::new("Boutique");
        let root = project.root();
        let catalogue = System::new(Some(root), "Catalogue", Position::default());
        let paiement = System::new(Some(root), "Paiement", Position::default());
        let ids = (catalogue.id, paiement.id);
        add(&mut project, catalogue);
        add(&mut project, paiement);
        for (system, name) in [(ids.0, "Produit"), (ids.0, "Prix"), (ids.1, "Prix")] {
            add(&mut project, Class::new(system, name, Position::default()));
        }
        Fixture {
            project,
            catalogue: ids.0,
            paiement: ids.1,
        }
    }

    fn class(f: &Fixture, system: SystemId, name: &str) -> TypeRef {
        let mut classes = f.project.classes_of(system);
        TypeRef::Class(classes.find(|c| c.name == name).unwrap().id)
    }

    #[test]
    fn text_is_read_as_class_external_or_unspecified() {
        let f = fixture();
        let labels = ClassLabels::new(&f.project, Lang::Fr);
        let parse = |t| labels.parse(t, f.paiement);
        assert_eq!(parse("  "), TypeRef::Unspecified);
        assert_eq!(parse(" Vec<u8> "), TypeRef::External("Vec<u8>".into()));
        let produit = class(&f, f.catalogue, "Produit");
        assert_eq!(parse("Catalogue / Produit"), produit);
        assert_eq!(parse("Produit"), produit, "only one class has this name");
        assert_eq!(parse("Prix"), class(&f, f.paiement, "Prix"), "nearest wins");
        let elsewhere = labels.parse("Prix", f.project.root());
        assert_eq!(elsewhere, TypeRef::External("Prix".into()), "ambiguous");
    }

    #[test]
    fn displayed_text_reads_back_as_the_same_type() {
        let mut f = fixture();
        let (root, catalogue) = (f.project.root(), f.catalogue);
        // Homonymes : même système, même nom de système ailleurs, nom vide.
        add(
            &mut f.project,
            Class::new(catalogue, "Prix", Position::default()),
        );
        let twin = System::new(Some(f.paiement), "Catalogue", Position::default());
        let twin_id = twin.id;
        add(&mut f.project, twin);
        add(
            &mut f.project,
            Class::new(twin_id, "Prix", Position::default()),
        );
        add(&mut f.project, Class::new(root, "", Position::default()));
        let labels = ClassLabels::new(&f.project, Lang::Fr);
        for class in f.project.classes() {
            for from in f.project.systems() {
                let ty = TypeRef::Class(class.id);
                let text = labels.display(&f.project, &ty, from.id);
                assert_eq!(labels.parse(&text, from.id), ty, "{text}");
            }
        }
        let local = class(&f, f.catalogue, "Produit");
        assert_eq!(labels.display(&f.project, &local, f.catalogue), "Produit");
    }

    #[test]
    fn suggestions_are_ranked() {
        let f = fixture();
        let labels = ClassLabels::new(&f.project, Lang::Fr);
        let texts = |q| -> Vec<_> {
            let found = labels.suggestions(q, 10);
            found.into_iter().map(|(_, l)| l.to_owned()).collect()
        };
        assert_eq!(texts("produit"), ["Catalogue / Produit"]);
        assert_eq!(texts("pri")[..2], ["Catalogue / Prix", "Paiement / Prix"]);
        assert_eq!(texts("").len(), 3);
        assert!(texts("String").is_empty());
    }
}
