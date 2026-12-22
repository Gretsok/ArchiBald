//! Désigner une entité : identifiant, alias temporaire ou chemin « Parent/Enfant ».

use crate::text::{SHORT, is_named, one_line};
use archibald_core::*;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    System,
    Class,
    Attribute,
    Method,
    Parameter,
    MetadataField,
    Dependency,
    IoValue,
}

impl Kind {
    pub const ALL: [Self; 8] = [
        Self::System,
        Self::Class,
        Self::Attribute,
        Self::Method,
        Self::Parameter,
        Self::MetadataField,
        Self::Dependency,
        Self::IoValue,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Class => "class",
            Self::Attribute => "attribute",
            Self::Method => "method",
            Self::Parameter => "parameter",
            Self::MetadataField => "metadata field",
            Self::Dependency => "dependency",
            Self::IoValue => "io value",
        }
    }

    /// `None` : valeurs et retours, désignés par leur propriétaire.
    fn of(id: EntityId) -> Option<Self> {
        Some(match id {
            EntityId::System(_) => Self::System,
            EntityId::Class(_) => Self::Class,
            EntityId::Attribute(_) => Self::Attribute,
            EntityId::Method(_) => Self::Method,
            EntityId::Parameter(_) => Self::Parameter,
            EntityId::MetadataField(_) => Self::MetadataField,
            EntityId::Dependency(_) => Self::Dependency,
            EntityId::IoValue(_) => Self::IoValue,
            EntityId::MetadataValue(..) | EntityId::ReturnValue(_) => return None,
        })
    }
}

pub fn kind_label(id: EntityId) -> &'static str {
    match id {
        EntityId::MetadataValue(..) => "metadata value",
        EntityId::ReturnValue(_) => "return value",
        _ => Kind::of(id).map_or("element", Kind::label),
    }
}

pub fn system_kind_label(kind: SystemKind) -> &'static str {
    match kind {
        SystemKind::Standard => "system",
        SystemKind::Application => "application",
        SystemKind::External => "external system",
        SystemKind::Action => "action",
        SystemKind::Task => "task",
        SystemKind::HttpEndpoint => "HTTP endpoint",
        SystemKind::HttpCall => "HTTP call",
        SystemKind::File => "file",
        SystemKind::Message => "message",
        SystemKind::Notification => "notification",
        SystemKind::Reference => "reference",
    }
}

pub fn class_kind_label(kind: ClassKind) -> &'static str {
    match kind {
        ClassKind::Class => "class",
        ClassKind::Struct => "struct",
        ClassKind::Enumeration => "enumeration",
    }
}

/// Le genre le plus précis connu du projet : « task » plutôt que « system », « variant » plutôt
/// qu'« attribute ». L'IA voit ainsi ce qu'est chaque nœud sans relire ses specs.
pub fn precise_label(project: &Project, id: EntityId) -> &'static str {
    match id {
        EntityId::System(i) => project
            .system(i)
            .map_or("system", |s| system_kind_label(s.kind)),
        EntityId::Class(i) => project
            .class(i)
            .map_or("class", |c| class_kind_label(c.kind)),
        EntityId::Attribute(i) => {
            let class = project.attribute(i).and_then(|a| project.class(a.class));
            match class.map(|c| c.kind) {
                Some(ClassKind::Enumeration) => "variant",
                _ => "attribute",
            }
        }
        EntityId::IoValue(i) => match project.io_value(i).map(|v| v.direction) {
            Some(IoDirection::Input) => "input",
            Some(IoDirection::Output) => "output",
            None => kind_label(id),
        },
        _ => kind_label(id),
    }
}

/// Identifiant à redonner à l'IA. Une valeur ou un retour n'en a pas en propre.
pub fn uuid_of(id: EntityId) -> Option<Uuid> {
    Some(match id {
        EntityId::System(i) => i.0,
        EntityId::Class(i) => i.0,
        EntityId::Attribute(i) => i.0,
        EntityId::Method(i) => i.0,
        EntityId::Parameter(i) => i.0,
        EntityId::MetadataField(i) => i.0,
        EntityId::Dependency(i) => i.0,
        EntityId::IoValue(i) => i.0,
        EntityId::MetadataValue(..) | EntityId::ReturnValue(_) => return None,
    })
}

fn name_of(project: &Project, id: EntityId) -> Option<&str> {
    Some(match id {
        EntityId::System(i) => &project.system(i)?.name,
        EntityId::Class(i) => &project.class(i)?.name,
        EntityId::Attribute(i) => &project.attribute(i)?.name,
        EntityId::Method(i) => &project.method(i)?.name,
        EntityId::Parameter(i) => &project.parameter(i)?.name,
        EntityId::MetadataField(i) => &project.metadata_field(i)?.name,
        EntityId::IoValue(i) => &project.io_value(i)?.name,
        EntityId::Dependency(_) | EntityId::MetadataValue(..) | EntityId::ReturnValue(_) => {
            return None;
        }
    })
}

/// Ce qui contient l'entité, `None` pour la racine et les entités absentes.
pub fn owner_of(project: &Project, id: EntityId) -> Option<EntityId> {
    Some(match id {
        EntityId::System(i) => EntityId::System(project.system(i)?.parent?),
        EntityId::Class(i) => EntityId::System(project.class(i)?.system),
        EntityId::Attribute(i) => EntityId::Class(project.attribute(i)?.class),
        EntityId::Method(i) => EntityId::Class(project.method(i)?.class),
        EntityId::Parameter(i) => EntityId::Method(project.parameter(i)?.method),
        EntityId::ReturnValue(i) => EntityId::Class(project.method(i)?.class),
        EntityId::MetadataField(i) => EntityId::System(project.metadata_field(i)?.owner),
        EntityId::MetadataValue(s, _) => EntityId::System(s),
        EntityId::Dependency(i) => EntityId::System(project.dependency(i)?.from),
        EntityId::IoValue(i) => EntityId::System(project.io_value(i)?.owner),
    })
}

/// Système auquel l'entité appartient (lui-même pour un système).
pub fn system_of(project: &Project, id: EntityId) -> Option<SystemId> {
    let mut current = id;
    loop {
        match current {
            EntityId::System(s) => return Some(s),
            other => current = owner_of(project, other)?,
        }
    }
}

/// Nom tel qu'il apparaît dans un chemin : sur une ligne, et sans pouvoir sortir des guillemets.
fn segment(name: &str) -> String {
    one_line(name, SHORT)
        .replace('\\', "\\\\")
        .replace('/', "\\/")
        .replace('"', "\\\"")
}

/// Chemin lisible, accepté en retour par [`resolve`] sauf pour les valeurs et les retours.
pub fn path_of(project: &Project, id: EntityId) -> String {
    match id {
        EntityId::System(s) if s == project.root() => return "/".into(),
        EntityId::Dependency(d) => {
            return project.dependency(d).map_or_else(String::new, |d| {
                let path = |s| path_of(project, EntityId::System(s));
                format!("{} -> {}", path(d.from), path(d.to))
            });
        }
        EntityId::MetadataValue(s, f) => {
            let field = project
                .metadata_field(f)
                .map_or("?".into(), |f| segment(&f.name));
            return format!("{} [{field}]", path_of(project, EntityId::System(s)));
        }
        EntityId::ReturnValue(m) => {
            return format!("{} [return]", path_of(project, EntityId::Method(m)));
        }
        _ => {}
    }
    let mut names = Vec::new();
    let mut current = Some(id);
    while let Some(id) = current.filter(|&id| id != EntityId::System(project.root())) {
        names.push(segment(name_of(project, id).unwrap_or("?")));
        current = owner_of(project, id);
    }
    names.reverse();
    names.join("/")
}

pub fn describe_entity(project: &Project, id: EntityId) -> String {
    let path = path_of(project, id);
    match uuid_of(id) {
        Some(uuid) => format!("{} \"{path}\" ({uuid})", precise_label(project, id)),
        None => format!("{} \"{path}\"", precise_label(project, id)),
    }
}

pub type Aliases = BTreeMap<String, EntityId>;

/// Trouve l'unique entité d'un des genres attendus. L'erreur dit quoi faire.
pub fn resolve(
    project: &Project,
    aliases: &Aliases,
    reference: &str,
    expected: &[Kind],
) -> Result<EntityId, String> {
    let text = reference.trim();
    let wanted = expected
        .iter()
        .map(|k| k.label())
        .collect::<Vec<_>>()
        .join(" or ");
    let fits = |id: EntityId| Kind::of(id).is_some_and(|k| expected.contains(&k));
    let checked = |id: EntityId| {
        if project.get(id).is_none() {
            Err(format!(
                "\"{text}\" was removed by an earlier operation of this call."
            ))
        } else if !fits(id) {
            let found = describe_entity(project, id);
            Err(format!("\"{text}\" is the {found}; expected a {wanted}."))
        } else {
            Ok(id)
        }
    };

    if let Some(alias) = text.strip_prefix('$') {
        return match aliases.get(alias) {
            Some(&id) => checked(id),
            None => Err(format!(
                "no alias \"${alias}\" here. An alias is declared with \"ref\" by an earlier \
                 operation of the same call and does not survive it; use an id or a path instead."
            )),
        };
    }
    if let Ok(uuid) = Uuid::parse_str(text) {
        return match by_uuid(project, uuid) {
            Some(id) => checked(id),
            None => Err(format!(
                "no element has the id {uuid}; it may have been deleted. Call get_overview or \
                 search for current ids."
            )),
        };
    }

    let mut found = by_path(project, aliases, text, expected);
    if let Some(&id) = aliases.get(text)
        && fits(id)
        && project.get(id).is_some()
        && !found.contains(&id)
    {
        found.push(id);
    }
    match found[..] {
        [id] => Ok(id),
        [] if let Some(other) = of_another_kind(project, aliases, text, expected) => checked(other),
        [] => Err(format!(
            "no {wanted} matches \"{text}\".{} Paths look like \"System/Subsystem/Class\" and are \
             case-sensitive.",
            suggestions(project, text, expected)
        )),
        _ => Err(format!(
            "\"{text}\" is ambiguous: {}. Use an id or a longer path.",
            list(project, &found)
        )),
    }
}

/// L'unique élément ainsi désigné, mais d'un autre genre : le dire évite une recherche.
fn of_another_kind(
    project: &Project,
    aliases: &Aliases,
    text: &str,
    expected: &[Kind],
) -> Option<EntityId> {
    let others = Kind::ALL.into_iter().filter(|k| !expected.contains(k));
    match by_path(project, aliases, text, &others.collect::<Vec<_>>())[..] {
        [id] => Some(id),
        _ => None,
    }
}

fn list(project: &Project, ids: &[EntityId]) -> String {
    const SHOWN: usize = 8;
    let mut out = ids
        .iter()
        .take(SHOWN)
        .map(|&id| describe_entity(project, id))
        .collect::<Vec<_>>()
        .join(", ");
    if ids.len() > SHOWN {
        out += &format!(" and {} more", ids.len() - SHOWN);
    }
    out
}

fn by_uuid(project: &Project, uuid: Uuid) -> Option<EntityId> {
    [
        EntityId::System(SystemId(uuid)),
        EntityId::Class(ClassId(uuid)),
        EntityId::Attribute(AttributeId(uuid)),
        EntityId::Method(MethodId(uuid)),
        EntityId::Parameter(ParameterId(uuid)),
        EntityId::MetadataField(MetadataFieldId(uuid)),
        EntityId::Dependency(DependencyId(uuid)),
        EntityId::IoValue(IoValueId(uuid)),
    ]
    .into_iter()
    .find(|&id| project.get(id).is_some())
}

fn by_path(project: &Project, aliases: &Aliases, text: &str, kinds: &[Kind]) -> Vec<EntityId> {
    let mut found = Vec::new();
    if kinds.contains(&Kind::Dependency)
        && let Some((from, to)) = text.split_once("->")
    {
        let system = |t: &str| resolve(project, aliases, t, &[Kind::System]);
        if let (Ok(EntityId::System(from)), Ok(EntityId::System(to))) = (system(from), system(to)) {
            // Une référence n'est qu'un renvoi : la dépendance relie sa cible.
            let (from, to) = (project.resolve(from), project.resolve(to));
            found.extend(
                project
                    .dependencies()
                    .filter(|d| d.from == from && d.to == to)
                    .map(|d| EntityId::Dependency(d.id)),
            );
        }
    }
    let Some(segments) = split_path(text) else {
        if kinds.contains(&Kind::System) {
            found.push(EntityId::System(project.root()));
        }
        return found;
    };
    let matches = path_matches(project, &segments, kinds);
    // Un chemin complet l'emporte sur une fin de chemin identique ailleurs.
    let complete = matches.iter().any(|m| m.1);
    found.extend(matches.iter().filter(|m| m.1 == complete).map(|m| m.0));
    found
}

/// `None` pour la racine (`/`). `\/` est une barre à l'intérieur d'un nom.
fn split_path(text: &str) -> Option<Vec<String>> {
    let mut segments = vec![String::new()];
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let last = segments.last_mut()?;
        match c {
            '\\' => last.extend(chars.next()),
            '/' => segments.push(String::new()),
            c => last.push(c),
        }
    }
    let segments: Vec<_> = segments
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    (!segments.is_empty() || !text.contains('/')).then_some(segments)
}

/// Entités dont le chemin finit par `segments` ; vrai si c'est le chemin complet.
fn path_matches(project: &Project, segments: &[String], kinds: &[Kind]) -> Vec<(EntityId, bool)> {
    let Some((last, owners)) = segments.split_last() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut check = |id: EntityId| {
        if name_of(project, id).is_some_and(|n| is_named(n, last))
            && let Some(complete) = owners_match(project, id, owners)
        {
            out.push((id, complete));
        }
    };
    if kinds.contains(&Kind::System) {
        project
            .systems()
            .for_each(|s| check(EntityId::System(s.id)));
    }
    if kinds.contains(&Kind::Class) {
        project.classes().for_each(|c| check(EntityId::Class(c.id)));
    }
    if kinds.contains(&Kind::MetadataField) {
        project
            .metadata_fields()
            .for_each(|f| check(EntityId::MetadataField(f.id)));
    }
    // Un membre se cherche dans sa classe : son nom seul n'est presque jamais unique, et
    // parcourir toutes les classes serait lent.
    if kinds.contains(&Kind::Attribute) || kinds.contains(&Kind::Method) {
        for (class, complete) in path_matches(project, owners, &[Kind::Class]) {
            let EntityId::Class(class) = class else {
                continue;
            };
            let attributes = project.attributes_of(class).into_iter();
            let methods = project.methods_of(class).into_iter();
            if kinds.contains(&Kind::Attribute) {
                let same = attributes.filter(|a| is_named(&a.name, last));
                out.extend(same.map(|a| (EntityId::Attribute(a.id), complete)));
            }
            if kinds.contains(&Kind::Method) {
                let same = methods.filter(|m| is_named(&m.name, last));
                out.extend(same.map(|m| (EntityId::Method(m.id), complete)));
            }
        }
    }
    if kinds.contains(&Kind::Parameter) {
        for (method, complete) in path_matches(project, owners, &[Kind::Method]) {
            let EntityId::Method(method) = method else {
                continue;
            };
            let same = project.parameters_of(method).into_iter();
            let same = same.filter(|p| is_named(&p.name, last));
            out.extend(same.map(|p| (EntityId::Parameter(p.id), complete)));
        }
    }
    if kinds.contains(&Kind::IoValue) {
        for (owner, complete) in path_matches(project, owners, &[Kind::System]) {
            let EntityId::System(owner) = owner else {
                continue;
            };
            for direction in [IoDirection::Input, IoDirection::Output] {
                let same = project.io_values(owner, direction).into_iter();
                let same = same.filter(|v| is_named(&v.name, last));
                out.extend(same.map(|v| (EntityId::IoValue(v.id), complete)));
            }
        }
    }
    out
}

/// `Some(chemin complet ?)` si les propriétaires de `id` portent ces noms, du plus proche au plus
/// lointain. Le nom du projet peut commencer un chemin ou être omis.
fn owners_match(project: &Project, id: EntityId, owners: &[String]) -> Option<bool> {
    let root = EntityId::System(project.root());
    let mut current = id;
    for owner in owners.iter().rev() {
        current = owner_of(project, current)?;
        if !name_of(project, current).is_some_and(|n| is_named(n, owner)) {
            return None;
        }
    }
    Some(current == root || owner_of(project, current) == Some(root))
}

fn suggestions(project: &Project, text: &str, kinds: &[Kind]) -> String {
    let Some(last) = split_path(text).and_then(|s| s.last().map(|s| s.to_lowercase())) else {
        return String::new();
    };
    let systems = project.systems().map(|s| EntityId::System(s.id));
    let classes = project.classes().map(|c| EntityId::Class(c.id));
    let fields = project
        .metadata_fields()
        .map(|f| EntityId::MetadataField(f.id));
    let close: Vec<_> = systems
        .chain(classes)
        .chain(fields)
        .filter(|&id| Kind::of(id).is_some_and(|k| kinds.contains(&k)))
        .filter(|&id| {
            let name = name_of(project, id).unwrap_or("").to_lowercase();
            !name.is_empty() && (name.contains(&last) || last.contains(&name))
        })
        .take(5)
        .collect();
    if close.is_empty() {
        " Call get_overview or search to find it.".into()
    } else {
        format!(" Did you mean {}?", list(project, &close))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Shop { Billing { Invoice(total, pay(amount)), Common }, Catalog { Common { Invoice } } }
    pub fn shop() -> Project {
        let at = Position::default();
        let root = System::new(None, "Shop", at);
        let billing = System::new(Some(root.id), "Billing", at);
        let catalog = System::new(Some(root.id), "Catalog", at);
        let common = System::new(Some(billing.id), "Common", at);
        let common2 = System::new(Some(catalog.id), "Common", at);
        let invoice = Class::new(billing.id, "Invoice", at);
        let total = Attribute {
            id: AttributeId::new(),
            class: invoice.id,
            name: "total".into(),
            description: String::new(),
            spec: TypeSpec::default(),
            order: 0,
            comment: String::new(),
        };
        let pay = Method {
            id: MethodId::new(),
            class: invoice.id,
            name: "pay".into(),
            description: String::new(),
            order: 0,
            comment: String::new(),
        };
        let amount = Parameter {
            id: ParameterId::new(),
            method: pay.id,
            name: "amount".into(),
            description: String::new(),
            spec: TypeSpec::default(),
            order: 0,
            comment: String::new(),
        };
        let layer = MetadataField {
            id: MetadataFieldId::new(),
            owner: root.id,
            name: "Layer".into(),
            description: String::new(),
            kind: MetadataKind::Enumeration(vec![
                MetadataOption {
                    id: MetadataOptionId::new(),
                    label: "Domain".into(),
                },
                MetadataOption {
                    id: MetadataOptionId::new(),
                    label: "Infra".into(),
                },
            ]),
            scope: MetadataScope::Descendants,
            required: false,
            order: 0,
        };
        let uses = Dependency {
            id: DependencyId::new(),
            from: billing.id,
            to: catalog.id,
            description: "prices".into(),
        };
        let other = Class::new(common2.id, "Price", at);
        let entities: Vec<Entity> = vec![
            root.into(),
            billing.into(),
            catalog.into(),
            common.into(),
            common2.into(),
            layer.into(),
            uses.into(),
            invoice.into(),
            other.into(),
            total.into(),
            pay.into(),
            amount.into(),
        ];
        Project::from_entities(entities).unwrap()
    }

    fn find(project: &Project, text: &str) -> Result<EntityId, String> {
        resolve(project, &Aliases::new(), text, &Kind::ALL)
    }

    #[test]
    fn every_path_leads_back_to_its_entity() {
        let project = shop();
        for id in project.entities().iter().map(Entity::id) {
            assert_eq!(find(&project, &path_of(&project, id)), Ok(id), "{id:?}");
            let uuid = uuid_of(id).unwrap().to_string();
            assert_eq!(find(&project, &uuid), Ok(id));
        }
    }

    #[test]
    fn short_and_full_paths() {
        let p = shop();
        let path = |text| find(&p, text).map(|id| path_of(&p, id));
        assert_eq!(path("Invoice").unwrap(), "Billing/Invoice");
        assert_eq!(path("Shop/Billing/Invoice").unwrap(), "Billing/Invoice");
        assert_eq!(
            path("Invoice/pay/amount").unwrap(),
            "Billing/Invoice/pay/amount"
        );
        assert_eq!(path("Billing->Catalog").unwrap(), "Billing -> Catalog");
        assert_eq!(path("Shop").unwrap(), "/");
        assert_eq!(path("Layer").unwrap(), "Layer");
    }

    #[test]
    fn ambiguity_lists_the_candidates() {
        let e = find(&shop(), "Common").unwrap_err();
        assert!(
            e.contains("Billing/Common") && e.contains("Catalog/Common"),
            "{e}"
        );
    }

    #[test]
    fn a_complete_path_wins_over_the_end_of_another() {
        let at = Position::default();
        let p = shop();
        let mut entities = p.entities();
        entities.push(System::new(Some(p.root()), "Common", at).into());
        let p = Project::from_entities(entities).unwrap();
        assert_eq!(path_of(&p, find(&p, "Common").unwrap()), "Common");
    }

    #[test]
    fn aliases_work_with_or_without_dollar() {
        let p = shop();
        let id = find(&p, "Catalog").unwrap();
        let aliases = Aliases::from([("cat".into(), id), ("Billing".into(), id)]);
        let get = |t| resolve(&p, &aliases, t, &[Kind::System]);
        assert_eq!(get("$cat"), Ok(id));
        assert_eq!(get("cat"), Ok(id));
        assert_eq!(get("$Billing"), Ok(id));
        assert!(get("Billing").unwrap_err().contains("ambiguous"));
        assert!(get("$nope").unwrap_err().contains("\"ref\""));
    }

    #[test]
    fn errors_help() {
        let p = shop();
        let class = |t: &str| resolve(&p, &Aliases::new(), t, &[Kind::Class]).unwrap_err();
        assert!(class("invoice").contains("Did you mean class \"Billing/Invoice\""));
        let billing = uuid_of(find(&p, "Billing").unwrap()).unwrap().to_string();
        assert!(class(&billing).contains("expected a class"));
        assert!(class(&Uuid::nil().to_string()).contains("no element has the id"));
        for odd in ["", " ", "/", "//", "\\", "->", "a -> ", "$", "é/\\", "\0"] {
            assert!(
                resolve(&p, &Aliases::new(), odd, &[Kind::Class]).is_err(),
                "{odd:?}"
            );
        }
    }

    #[test]
    fn slashes_in_names_are_escaped() {
        let mut entities = shop().entities();
        for e in &mut entities {
            if let Entity::Class(c) = e
                && c.name == "Invoice"
            {
                c.name = "In/Out\\".into();
            }
        }
        let p = Project::from_entities(entities).unwrap();
        let path = path_of(&p, find(&p, "In\\/Out\\\\").unwrap());
        assert_eq!(path, "Billing/In\\/Out\\\\");
    }
}
