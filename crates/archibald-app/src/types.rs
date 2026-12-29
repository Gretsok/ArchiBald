//! Écriture et lecture des types dans un champ de texte.
//!
//! Chaque classe du projet a un libellé unique, qualifié par son système (`Paiement / Carte`).
//! Choisir ce libellé désigne la classe ; tout autre texte est un type externe au projet.
//!
//! Les collections s'écrivent `List<T>` et `Map<K, V>`, imbriquées à volonté (jusqu'à
//! [`MAX_TYPE_DEPTH`]) ; chaque type contenu se lit comme un type simple.

use crate::rank::rank;
use archibald_core::{ClassId, MAX_TYPE_DEPTH, Method, Project, SystemId, TypeRef, TypeSpec};
use archibald_export::{display_name, path_label};
use archibald_i18n::Lang;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default)]
pub struct ClassLabels {
    labels: BTreeMap<ClassId, String>,
    by_label: HashMap<String, ClassId>,
    by_name: HashMap<String, Vec<(SystemId, ClassId)>>,
    /// Interfaces et traits, proposés d'abord quand on choisit ce qu'une classe implémente.
    contracts: HashSet<ClassId>,
}

/// Classes proposées pendant la frappe d'un type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestedClasses {
    All,
    /// Ce que cette classe peut implémenter : interfaces et traits d'abord, jamais elle-même.
    ToImplement(ClassId),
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
            if class.kind.is_contract() {
                out.contracts.insert(class.id);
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

    /// `(ligne: LigneCommande) → Montant`.
    pub fn signature(&self, project: &Project, lang: Lang, method: &Method) -> String {
        let from = project.class(method.class).map(|c| c.system);
        let from = from.unwrap_or_else(|| project.root());
        let typed = |spec: &TypeSpec| {
            let text = self.display(project, &spec.ty, from);
            // Seul le nom compte ici : le chemin complet se lit sur la classe elle-même.
            text.rsplit(" / ").next().unwrap_or_default().to_owned()
        };
        let parameters = project.parameters_of(method.id);
        let parameters: Vec<_> = parameters
            .iter()
            .map(|p| match typed(&p.spec) {
                ty if ty.is_empty() => display_name(lang, &p.name),
                ty => format!("{}: {ty}", display_name(lang, &p.name)),
            })
            .collect();
        let mut text = format!("({})", parameters.join(", "));
        if let Some(value) = project.return_value(method.id) {
            let ty = typed(&value.spec);
            text.push_str(" → ");
            text.push_str(if ty.is_empty() { "?" } else { &ty });
        }
        text
    }

    /// Le nom seul d'une classe est accepté s'il ne laisse aucun doute : classe du même système,
    /// ou seule de ce nom dans le projet.
    pub fn parse(&self, text: &str, from: SystemId) -> TypeRef {
        let text = text.trim();
        match self.parse_nested(text, from, 1) {
            // Trop profond pour le projet : gardé tel quel plutôt que refusé à l'écriture.
            Some(ty) if ty.depth() <= MAX_TYPE_DEPTH => ty,
            _ => TypeRef::External(text.to_owned()),
        }
    }

    /// `None` : collection mal formée ou trop profonde, le texte entier sera un type externe.
    fn parse_nested(&self, text: &str, from: SystemId, depth: usize) -> Option<TypeRef> {
        let text = text.trim();
        if depth > MAX_TYPE_DEPTH {
            return None;
        }
        if text.is_empty() {
            return Some(TypeRef::Unspecified);
        }
        // Une classe nommée comme une collection reste la classe.
        if let Some(class) = self.by_label.get(text) {
            return Some(TypeRef::Class(*class));
        }
        if let Some(inner) = collection_content(text, LIST) {
            let item = self.parse_nested(trimmed_non_empty(inner)?, from, depth + 1)?;
            return Some(TypeRef::List(Box::new(item)));
        }
        if let Some(inner) = collection_content(text, MAP) {
            let (key, value) = split_key_and_value(inner)?;
            let key = self.parse_nested(trimmed_non_empty(key)?, from, depth + 1)?;
            let value = self.parse_nested(trimmed_non_empty(value)?, from, depth + 1)?;
            return Some(TypeRef::Map(Box::new(key), Box::new(value)));
        }
        if text.contains(['<', '>', ',']) && starts_like_collection(text) {
            // `List<A` ou `Map<A>` : à moitié écrit, mieux vaut ne rien deviner.
            return None;
        }
        Some(self.parse_class_name(text, from))
    }

    /// Classe désignée par son seul nom, ou type externe si ce nom laisse un doute.
    fn parse_class_name(&self, text: &str, from: SystemId) -> TypeRef {
        let candidates = self.by_name.get(text).map_or(&[][..], Vec::as_slice);
        let mut local = candidates.iter().filter(|(system, _)| *system == from);
        match (local.next(), local.next(), candidates) {
            (Some((_, class)), None, _) | (None, None, [(_, class)]) => TypeRef::Class(*class),
            _ => TypeRef::External(text.to_owned()),
        }
    }

    /// Classes qui correspondent au texte, les plus proches d'abord.
    pub fn suggestions(
        &self,
        text: &str,
        among: SuggestedClasses,
        limit: usize,
    ) -> Vec<(ClassId, &str)> {
        let mut found: Vec<_> = self
            .labels
            .iter()
            .filter(|(id, _)| among != SuggestedClasses::ToImplement(**id))
            .filter_map(|(id, label)| {
                let name = label.rsplit(" / ").next().unwrap_or(label);
                let by_name = rank(text, name);
                let by_label = rank(text, label).map(|r| r + 50);
                let best = by_name.into_iter().chain(by_label).min()?;
                let comes_after = among != SuggestedClasses::All && !self.contracts.contains(id);
                Some((comes_after, best, label.as_str(), *id))
            })
            .collect();
        found.sort();
        found.truncate(limit);
        found.into_iter().map(|(_, _, l, id)| (id, l)).collect()
    }
}

const LIST: &str = "List";
const MAP: &str = "Map";

/// Contenu de `Nom<…>`, si le texte est exactement cela.
fn collection_content<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    let inner = text.strip_prefix(name)?.trim_start().strip_prefix('<')?;
    let inner = inner.strip_suffix('>')?;
    // `List<A> > B<C>` : le dernier chevron doit fermer le premier.
    has_balanced_brackets(inner).then_some(inner)
}

fn starts_like_collection(text: &str) -> bool {
    [LIST, MAP].iter().any(|name| {
        text.strip_prefix(name)
            .is_some_and(|rest| rest.trim_start().starts_with('<'))
    })
}

fn trimmed_non_empty(text: &str) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty()).then_some(text)
}

/// Chevrons équilibrés, sans jamais en fermer plus qu'on n'en a ouvert.
fn has_balanced_brackets(text: &str) -> bool {
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '<' => depth += 1,
            '>' => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => return false,
            },
            _ => {}
        }
    }
    depth == 0
}

/// Coupe `K, V` à son unique virgule de premier niveau : `Map<A, B, C>` n'est pas un dictionnaire.
fn split_key_and_value(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    let mut commas = text.char_indices().filter(|(_, c)| {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ => {}
        }
        *c == ',' && depth == 0
    });
    match (commas.next(), commas.next()) {
        (Some((index, _)), None) => Some((&text[..index], &text[index + 1..])),
        _ => None,
    }
}

/// Le texte, avec les chevrons encore ouverts refermés : choisir une classe dans `List<Comm`
/// donne un type complet.
pub fn close_brackets(text: &str) -> String {
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    let mut out = text.to_owned();
    out.extend(std::iter::repeat_n('>', depth));
    out
}

/// Partie du texte en cours d'écriture dans un type : ce qui suit le dernier `<` ou `,`.
/// Renvoie l'octet où elle commence, espaces de tête exclus, et elle-même.
pub fn type_being_typed(text: &str) -> (usize, &str) {
    let start = text.rfind(['<', ',']).map_or(0, |i| i + 1);
    let part = &text[start..];
    let trimmed = part.trim_start();
    (start + part.len() - trimmed.len(), trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, ChangeSet, Class, ClassKind, Position, System};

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
            let found = labels.suggestions(q, SuggestedClasses::All, 10);
            found.into_iter().map(|(_, l)| l.to_owned()).collect()
        };
        assert_eq!(texts("produit"), ["Catalogue / Produit"]);
        assert_eq!(texts("pri")[..2], ["Catalogue / Prix", "Paiement / Prix"]);
        assert_eq!(texts("").len(), 3);
        assert!(texts("String").is_empty());
    }

    #[test]
    fn interfaces_come_first_among_what_a_class_can_implement() {
        let mut f = fixture();
        let mut payable = Class::new(f.paiement, "Produit payable", Position::default());
        payable.kind = ClassKind::Interface;
        add(&mut f.project, payable);
        let labels = ClassLabels::new(&f.project, Lang::Fr);
        let TypeRef::Class(produit) = class(&f, f.catalogue, "Produit") else {
            unreachable!()
        };
        let texts = |q, among| -> Vec<_> {
            let found = labels.suggestions(q, among, 10);
            found.into_iter().map(|(_, l)| l.to_owned()).collect()
        };
        assert_eq!(
            texts("produit", SuggestedClasses::All),
            ["Catalogue / Produit", "Paiement / Produit payable"]
        );
        let among = SuggestedClasses::ToImplement(produit);
        assert_eq!(texts("produit", among), ["Paiement / Produit payable"]);
        assert_eq!(texts("", among)[0], "Paiement / Produit payable");
        assert_eq!(texts("", among).len(), 3, "everything but itself");
    }

    #[test]
    fn collections_are_read_at_any_depth() {
        let f = fixture();
        let labels = ClassLabels::new(&f.project, Lang::Fr);
        let parse = |t| labels.parse(t, f.paiement);
        let produit = class(&f, f.catalogue, "Produit");
        let list = |t: TypeRef| TypeRef::List(Box::new(t));
        let map = |k: TypeRef, v: TypeRef| TypeRef::Map(Box::new(k), Box::new(v));
        let external = |t: &str| TypeRef::External(t.into());
        assert_eq!(parse("List<Produit>"), list(produit.clone()));
        assert_eq!(parse(" List < u32 > "), list(external("u32")));
        assert_eq!(
            parse("Map<String, List<Catalogue / Produit>>"),
            map(external("String"), list(produit.clone()))
        );
        assert_eq!(
            parse("Map<Map<A, B>, Produit>"),
            map(map(external("A"), external("B")), produit)
        );
        // Ce qui n'est pas une collection bien formée reste un type externe, tel quel.
        for text in [
            "Vec<u8>",
            "List<>",
            "List<A",
            "Map<A>",
            "Map<A, B, C>",
            "List<A> > B<C>",
        ] {
            assert_eq!(parse(text), external(text), "{text}");
        }
        let deep = format!("{}u8{}", "List<".repeat(8), ">".repeat(8));
        assert_eq!(
            parse(&deep),
            external(&deep),
            "deeper than the project allows"
        );
        let deepest = format!("{}u8{}", "List<".repeat(7), ">".repeat(7));
        assert_eq!(parse(&deepest).depth(), 8);
    }

    #[test]
    fn collections_read_back_as_the_same_type() {
        let f = fixture();
        let labels = ClassLabels::new(&f.project, Lang::Fr);
        let prix = class(&f, f.paiement, "Prix");
        let ty = TypeRef::Map(
            Box::new(TypeRef::External("String".into())),
            Box::new(TypeRef::List(Box::new(prix))),
        );
        for from in [f.paiement, f.catalogue, f.project.root()] {
            let text = labels.display(&f.project, &ty, from);
            assert_eq!(labels.parse(&text, from), ty, "{text}");
        }
        assert_eq!(
            labels.display(&f.project, &ty, f.paiement),
            "Map<String, List<Prix>>"
        );
    }

    #[test]
    fn the_part_being_typed_is_after_the_last_opening() {
        assert_eq!(type_being_typed("Comm"), (0, "Comm"));
        assert_eq!(type_being_typed("List<Comm"), (5, "Comm"));
        assert_eq!(type_being_typed("Map<String, Comm"), (12, "Comm"));
        assert_eq!(
            close_brackets("Map<String, List<Commande"),
            "Map<String, List<Commande>>"
        );
        assert_eq!(close_brackets("List<A>"), "List<A>");
    }
}
