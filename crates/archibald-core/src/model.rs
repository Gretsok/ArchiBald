use crate::id::*;
use serde::{Deserialize, Serialize};

/// Position du coin haut-gauche d'un nœud, en unités du graphe.
///
/// Relue, elle est toujours finie et bornée (voir [`Position::sanitized`]) : JSON ne sait pas écrire
/// l'infini, et un projet peut venir de n'importe où.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "StoredPosition")]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

impl Position {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Non fini → 0 ; borné à ±1 000 000.
    #[must_use]
    pub fn sanitized(self) -> Self {
        let bounded = |v: f32| match v.is_finite() {
            true => v.clamp(-1.0e6, 1.0e6),
            false => 0.0,
        };
        Self::new(bounded(self.x), bounded(self.y))
    }
}

/// `null` est ce que JSON garde d'un nombre non fini.
#[derive(Deserialize)]
struct StoredPosition {
    x: Option<f32>,
    y: Option<f32>,
}

impl From<StoredPosition> for Position {
    fn from(p: StoredPosition) -> Self {
        Self::new(p.x.unwrap_or(0.0), p.y.unwrap_or(0.0)).sanitized()
    }
}

/// Profondeur d'imbrication maximale d'un type (`List<Map<K, V>>` vaut 3), contrôlée à la
/// validation et à la relecture : les parcours récursifs d'un type restent bornés.
pub const MAX_TYPE_DEPTH: usize = 8;

/// Genre d'un nœud système. Les systèmes classiques restent les plus simples.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum SystemKind {
    #[default]
    Standard,
    /// Un tout qui tourne en un seul exécutable.
    Application,
    /// Système hors du projet (service tiers, API d'un partenaire…). Ne contient que des actions.
    External,
    /// Opération offerte par son système parent : entrée, sortie. Feuille.
    Action,
    /// Point d'entrée : tâche prévue et/ou répétée (façon tâche planifiée, sans OS). Feuille.
    Task,
    /// Point d'entrée : requête HTTP (méthode + route). Feuille.
    HttpEndpoint,
    /// Point de sortie : appel HTTP vers l'extérieur (méthode + adresse). Le seul point de sortie
    /// qui reçoit une réponse. Feuille.
    HttpCall,
    /// Point de sortie : fichier écrit (`System::destination` : son chemin ou son nom). Feuille.
    File,
    /// Point de sortie : message publié pour un autre programme (file, événement, webhook ;
    /// `System::destination` : le canal). Feuille.
    Message,
    /// Point de sortie : quelqu'un est prévenu (e-mail, SMS, push ; `System::destination` : le
    /// moyen et le destinataire). Feuille.
    Notification,
    /// Renvoi vers un système d'un autre graphe (`System::target`). Feuille, sans dépendance propre.
    Reference,
}

impl SystemKind {
    pub fn is_entry_point(self) -> bool {
        matches!(self, Self::Task | Self::HttpEndpoint)
    }

    /// Là où le programme agit vers l'extérieur.
    pub fn is_exit_point(self) -> bool {
        matches!(
            self,
            Self::HttpCall | Self::File | Self::Message | Self::Notification
        )
    }

    /// Méthode et adresse : `System::http_method`, `System::route`.
    pub fn has_route(self) -> bool {
        matches!(self, Self::HttpEndpoint | Self::HttpCall)
    }

    /// `System::destination`.
    pub fn has_destination(self) -> bool {
        self.is_exit_point() && self != Self::HttpCall
    }

    /// Feuilles : ni sous-système ni classe.
    pub fn is_leaf(self) -> bool {
        matches!(self, Self::Action | Self::Reference)
            || self.is_entry_point()
            || self.is_exit_point()
    }

    /// Ce genre peut-il contenir un enfant de genre `child` ? (classes : `accepts_classes`)
    pub fn accepts_child(self, child: SystemKind) -> bool {
        match self {
            Self::Standard | Self::Application => true,
            // Un système externe ne se décrit que par ce qu'il offre.
            Self::External => child == Self::Action,
            _ => false,
        }
    }

    pub fn accepts_classes(self) -> bool {
        matches!(self, Self::Standard | Self::Application)
    }

    /// Entrée / sortie (texte libre + [`IoValue`]) : actions, points d'entrée et de sortie.
    ///
    /// L'entrée d'un point de sortie est ce qu'il envoie ; sa sortie, la réponse reçue.
    pub fn has_io(self) -> bool {
        self == Self::Action || self.is_entry_point() || self.is_exit_point()
    }

    /// Un fichier, un message ou une notification partent sans réponse : pas de sortie.
    pub fn accepts_io(self, direction: IoDirection) -> bool {
        self.has_io() && (direction == IoDirection::Input || !self.has_destination())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HttpMethod {
    #[default]
    Unspecified,
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
}

impl HttpMethod {
    /// Telle qu'elle s'écrit dans une requête ; `None` si elle n'est pas précisée.
    pub fn verb(self) -> Option<&'static str> {
        Some(match self {
            Self::Unspecified => return None,
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Head => "HEAD",
            Self::Options => "OPTIONS",
        })
    }
}

/// Lien de contexte (« prise de référence ») : de quoi en savoir plus sur un nœud.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextLink {
    pub id: ContextLinkId,
    pub kind: LinkKind,
    /// URL, ou chemin relatif au dossier du fichier de projet.
    pub target: String,
    /// Facultatif : texte affiché à la place de la cible.
    #[serde(default)]
    pub label: String,
}

/// Où mène un lien de contexte. Un projet reçu d'ailleurs, ou écrit par une IA, peut cacher
/// n'importe quoi derrière un libellé anodin : c'est la cible qui décide, jamais le libellé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkReach {
    /// Page web, adresse de courriel ou fichier du dossier du projet.
    Expected,
    /// Adresse `file:` : un fichier de cette machine ou du réseau. S'ouvre, avec un avertissement.
    LocalFile,
    /// Chemin local absolu ou qui sort du dossier du projet. S'ouvre, avec un avertissement.
    OutsideProject,
    /// Tout autre protocole, ou aucun : il pourrait lancer un programme, on ne l'ouvre jamais.
    Unsupported,
}

impl ContextLink {
    pub fn reach(&self) -> LinkReach {
        let target = self.target.trim();
        match self.kind {
            LinkKind::LocalPath if leaves_folder(target) => LinkReach::OutsideProject,
            LinkKind::LocalPath => LinkReach::Expected,
            LinkKind::Url => {
                let (scheme, rest) = target.split_once(':').unwrap_or(("", target));
                match scheme.to_ascii_lowercase().as_str() {
                    "http" | "https" if rest.starts_with("//") => LinkReach::Expected,
                    "mailto" => LinkReach::Expected,
                    "file" => LinkReach::LocalFile,
                    _ => LinkReach::Unsupported,
                }
            }
        }
    }
}

/// Chemin absolu (`/x`, `\\serveur`, `C:`) ou qui remonte au-dessus de son dossier.
fn leaves_folder(path: &str) -> bool {
    let drive = path.as_bytes().get(1) == Some(&b':');
    path.starts_with(['/', '\\']) || drive || path.split(['/', '\\']).any(|part| part == "..")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LinkKind {
    #[default]
    Url,
    /// Chemin relatif au dossier du fichier de projet (projets SQLite seulement).
    LocalPath,
}

/// Groupe sémantique avec une responsabilité. La racine (`parent == None`) est le projet.
///
/// Les champs propres à un genre (`target`, `input`, `schedule`…) sont vides pour les autres : la
/// validation les y ramène.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct System {
    pub id: SystemId,
    pub parent: Option<SystemId>,
    pub name: String,
    /// Responsabilité du système, en quelques mots.
    pub description: String,
    /// Si vrai, l'implémentation ne doit utiliser aucune dépendance non déclarée depuis ce
    /// système.
    pub strict_dependencies: bool,
    pub position: Position,
    // Absents des historiques écrits avant les genres de nœuds : tous des systèmes classiques.
    #[serde(default)]
    pub kind: SystemKind,
    /// Notes libres en langage naturel pour l'IA, plus longues que la description.
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub links: Vec<ContextLink>,
    /// Système visé par une [`SystemKind::Reference`], et seulement par elle.
    #[serde(default)]
    pub target: Option<SystemId>,
    /// Entrée en langage naturel ([`SystemKind::has_io`]).
    #[serde(default)]
    pub input: String,
    /// Sortie en langage naturel ([`SystemKind::has_io`]).
    #[serde(default)]
    pub output: String,
    /// [`SystemKind::Task`] : quand elle se lance (« chaque nuit à 3 h », « au démarrage »).
    #[serde(default)]
    pub schedule: String,
    /// [`SystemKind::Task`] : répétition (« toutes les 5 min ») ; vide si elle ne se répète pas.
    #[serde(default)]
    pub recurrence: String,
    /// [`SystemKind::has_route`].
    #[serde(default)]
    pub http_method: HttpMethod,
    /// [`SystemKind::has_route`] : `/commandes/{id}`, ou l'adresse appelée
    /// (`https://api.stripe.com/v1/charges`).
    #[serde(default)]
    pub route: String,
    /// [`SystemKind::has_destination`] : où va ce qui sort (`factures/{mois}.pdf`,
    /// `commandes.payees`, « e-mail au client »).
    #[serde(default)]
    pub destination: String,
}

impl System {
    pub fn new(parent: Option<SystemId>, name: impl Into<String>, position: Position) -> Self {
        Self {
            id: SystemId::new(),
            parent,
            name: name.into(),
            description: String::new(),
            strict_dependencies: false,
            position,
            kind: SystemKind::Standard,
            comment: String::new(),
            links: Vec::new(),
            target: None,
            input: String::new(),
            output: String::new(),
            schedule: String::new(),
            recurrence: String::new(),
            http_method: HttpMethod::Unspecified,
            route: String::new(),
            destination: String::new(),
        }
    }

    /// Vide les champs propres à un autre genre que le sien. `target` est gardée : une cible
    /// hors d'une référence est une erreur, pas un oubli.
    pub fn clear_fields_of_other_kinds(&mut self) {
        if !self.kind.accepts_io(IoDirection::Input) {
            self.input.clear();
        }
        if !self.kind.accepts_io(IoDirection::Output) {
            self.output.clear();
        }
        if self.kind != SystemKind::Task {
            self.schedule.clear();
            self.recurrence.clear();
        }
        if !self.kind.has_route() {
            self.http_method = HttpMethod::Unspecified;
            self.route.clear();
        }
        if !self.kind.has_destination() {
            self.destination.clear();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataOption {
    pub id: MetadataOptionId,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetadataKind {
    FreeText,
    /// Choix dans une liste ordonnée.
    Enumeration(Vec<MetadataOption>),
}

impl MetadataKind {
    pub fn accepts(&self, content: &MetadataContent) -> bool {
        match (self, content) {
            (Self::FreeText, MetadataContent::Text(_)) => true,
            (Self::Enumeration(options), MetadataContent::Option(id)) => {
                options.iter().any(|o| o.id == *id)
            }
            _ => false,
        }
    }
}

/// À qui s'applique un champ de métadonnées.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MetadataScope {
    /// Tous les descendants du système qui le définit, jamais ce système lui-même.
    #[default]
    Descendants,
    /// Le système qui le définit, et lui seul : rien ne se transmet.
    Own,
}

/// Champ défini par `owner`, pour ses descendants ou pour lui seul selon `scope`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataField {
    pub id: MetadataFieldId,
    pub owner: SystemId,
    pub name: String,
    pub description: String,
    pub kind: MetadataKind,
    /// Absent des historiques écrits avant les métadonnées propres : tout s'y transmettait.
    #[serde(default)]
    pub scope: MetadataScope,
    /// Les systèmes concernés doivent renseigner ce champ (signalé par un diagnostic, jamais
    /// bloquant).
    pub required: bool,
    pub order: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetadataContent {
    Text(String),
    Option(MetadataOptionId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataValue {
    pub system: SystemId,
    pub field: MetadataFieldId,
    pub content: MetadataContent,
}

/// `from` fait appel à `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    pub id: DependencyId,
    pub from: SystemId,
    pub to: SystemId,
    pub description: String,
    /// Ce qu'elle fait intervenir d'un côté ou de l'autre, choisi à la main : actions et autres
    /// nœuds, attributs, méthodes. Ce qui se déduit du projet n'y est pas : voir
    /// [`Project::uses_behind`](crate::Project::uses_behind). Un élément supprimé en disparaît.
    #[serde(default)]
    pub linked: Vec<EntityId>,
}

impl Dependency {
    /// Ce qu'on peut lui lier.
    pub fn accepts_link_to(element: EntityId) -> bool {
        use EntityId::{Attribute, Method, System};
        matches!(element, System(_) | Attribute(_) | Method(_))
    }

    pub fn new(from: SystemId, to: SystemId) -> Self {
        Self {
            id: DependencyId::new(),
            from,
            to,
            description: String::new(),
            linked: Vec::new(),
        }
    }
}

/// Genre d'une structure de données.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum ClassKind {
    #[default]
    Class,
    /// Structure, enregistrement : des données sans comportement propre.
    Struct,
    /// Énumération : ses attributs sont ses variantes, leur type facultatif la donnée associée.
    Enumeration,
    /// Contrat que d'autres structures remplissent : ce qu'on peut leur demander, sans dire comment.
    Interface,
    /// Comportement partagé que d'autres structures reçoivent (trait, mixin, classe abstraite sans
    /// état) : il peut fournir le code de ses méthodes.
    Trait,
}

impl ClassKind {
    /// Fait pour être implémenté par d'autres.
    pub fn is_contract(self) -> bool {
        matches!(self, Self::Interface | Self::Trait)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Class {
    pub id: ClassId,
    pub system: SystemId,
    pub name: String,
    pub description: String,
    /// Vrai : la liste est complète (attributs, ou variantes d'une énumération), l'IA ne doit
    /// rien y ajouter.
    pub attributes_exhaustive: bool,
    pub methods_exhaustive: bool,
    pub position: Position,
    #[serde(default)]
    pub kind: ClassKind,
    /// Notes libres en langage naturel pour l'IA.
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub links: Vec<ContextLink>,
    /// Interfaces et traits qu'elle implémente (qu'elle étend, si elle en est un elle-même), du
    /// projet ou d'ailleurs. Visés comme des types : supprimés, ils laissent leur nom.
    #[serde(default)]
    pub implements: Vec<TypeRef>,
}

impl Class {
    pub fn new(system: SystemId, name: impl Into<String>, position: Position) -> Self {
        Self {
            id: ClassId::new(),
            system,
            name: name.into(),
            description: String::new(),
            attributes_exhaustive: false,
            methods_exhaustive: false,
            position,
            kind: ClassKind::Class,
            comment: String::new(),
            links: Vec::new(),
            implements: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypeRef {
    #[default]
    Unspecified,
    /// Type absent du projet, stocké tel quel (`String`, `Vec<u8>`…).
    External(String),
    /// Type défini dans le projet.
    Class(ClassId),
    /// Tableau, liste.
    List(Box<TypeRef>),
    /// Dictionnaire : clé → valeur.
    Map(Box<TypeRef>, Box<TypeRef>),
}

impl TypeRef {
    /// Classes du projet visées, à toute profondeur, dans l'ordre d'apparition et sans doublon.
    pub fn classes(&self) -> Vec<ClassId> {
        let mut out = Vec::new();
        // Pile explicite : un type venu d'ailleurs peut être très profond.
        let mut pending = vec![self];
        while let Some(ty) = pending.pop() {
            match ty {
                Self::Class(id) if !out.contains(id) => out.push(*id),
                Self::List(item) => pending.push(item),
                Self::Map(key, value) => pending.extend([&**value, &**key]),
                _ => {}
            }
        }
        out
    }

    /// Niveaux d'imbrication : 1 pour un type simple, `List<T>` ajoute un niveau à `T`.
    pub fn depth(&self) -> usize {
        let mut deepest = 0;
        let mut pending = vec![(self, 1)];
        while let Some((ty, depth)) = pending.pop() {
            deepest = deepest.max(depth);
            match ty {
                Self::List(item) => pending.push((item, depth + 1)),
                Self::Map(key, value) => {
                    pending.extend([(&**key, depth + 1), (&**value, depth + 1)])
                }
                _ => {}
            }
        }
        deepest
    }

    /// Le même type où `class`, à toute profondeur, devient `External(name)` : ce qu'il reste
    /// d'une classe supprimée.
    #[must_use]
    pub fn with_class_as_external(&self, class: ClassId, name: &str) -> TypeRef {
        match self {
            Self::Class(id) if *id == class => Self::External(name.to_owned()),
            Self::List(item) => Self::List(Box::new(item.with_class_as_external(class, name))),
            Self::Map(key, value) => Self::Map(
                Box::new(key.with_class_as_external(class, name)),
                Box::new(value.with_class_as_external(class, name)),
            ),
            other => other.clone(),
        }
    }
}

/// « Type de référence » : façon dont la valeur est tenue ou transmise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Passing {
    #[default]
    Unspecified,
    Copy,
    Reference,
}

/// Partie commune aux attributs, paramètres et valeurs de retour.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeSpec {
    pub ty: TypeRef,
    pub passing: Passing,
}

impl TypeSpec {
    /// Classes du projet visées par ce type, à toute profondeur.
    pub fn classes(&self) -> Vec<ClassId> {
        self.ty.classes()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attribute {
    pub id: AttributeId,
    pub class: ClassId,
    pub name: String,
    pub description: String,
    /// Notes libres en langage naturel pour l'IA.
    #[serde(default)]
    pub comment: String,
    pub spec: TypeSpec,
    pub order: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Method {
    pub id: MethodId,
    pub class: ClassId,
    pub name: String,
    pub description: String,
    /// Notes libres en langage naturel pour l'IA.
    #[serde(default)]
    pub comment: String,
    pub order: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    pub id: ParameterId,
    pub method: MethodId,
    pub name: String,
    pub description: String,
    /// Notes libres en langage naturel pour l'IA.
    #[serde(default)]
    pub comment: String,
    pub spec: TypeSpec,
    pub order: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReturnValue {
    pub method: MethodId,
    pub description: String,
    /// Notes libres en langage naturel pour l'IA.
    #[serde(default)]
    pub comment: String,
    pub spec: TypeSpec,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum IoDirection {
    #[default]
    Input,
    Output,
}

/// Valeur d'entrée ou de sortie d'une action ou d'un point d'entrée, comme un paramètre l'est
/// d'une méthode.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IoValue {
    pub id: IoValueId,
    pub owner: SystemId,
    pub direction: IoDirection,
    pub name: String,
    pub description: String,
    /// Notes libres en langage naturel pour l'IA.
    #[serde(default)]
    pub comment: String,
    pub spec: TypeSpec,
    pub order: i32,
}

/// Une entité complète, telle qu'elle circule dans les commandes et les changements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Entity {
    System(System),
    MetadataField(MetadataField),
    MetadataValue(MetadataValue),
    Dependency(Dependency),
    Class(Class),
    Attribute(Attribute),
    Method(Method),
    Parameter(Parameter),
    ReturnValue(ReturnValue),
    IoValue(IoValue),
}

impl Entity {
    pub fn id(&self) -> EntityId {
        match self {
            Self::System(e) => EntityId::System(e.id),
            Self::MetadataField(e) => EntityId::MetadataField(e.id),
            Self::MetadataValue(e) => EntityId::MetadataValue(e.system, e.field),
            Self::Dependency(e) => EntityId::Dependency(e.id),
            Self::Class(e) => EntityId::Class(e.id),
            Self::Attribute(e) => EntityId::Attribute(e.id),
            Self::Method(e) => EntityId::Method(e.id),
            Self::Parameter(e) => EntityId::Parameter(e.id),
            Self::ReturnValue(e) => EntityId::ReturnValue(e.method),
            Self::IoValue(e) => EntityId::IoValue(e.id),
        }
    }

    /// Nom saisi ; `None` pour une entité qui n'en porte pas (valeur, dépendance, retour).
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::System(e) => Some(&e.name),
            Self::MetadataField(e) => Some(&e.name),
            Self::Class(e) => Some(&e.name),
            Self::Attribute(e) => Some(&e.name),
            Self::Method(e) => Some(&e.name),
            Self::Parameter(e) => Some(&e.name),
            Self::IoValue(e) => Some(&e.name),
            Self::MetadataValue(_) | Self::Dependency(_) | Self::ReturnValue(_) => None,
        }
    }

    /// Place dans le graphe ; `None` pour ce qui n'est pas un nœud.
    pub fn position(&self) -> Option<Position> {
        match self {
            Self::System(e) => Some(e.position),
            Self::Class(e) => Some(e.position),
            _ => None,
        }
    }

    pub(crate) fn position_mut(&mut self) -> Option<&mut Position> {
        match self {
            Self::System(e) => Some(&mut e.position),
            Self::Class(e) => Some(&mut e.position),
            _ => None,
        }
    }

    /// Ce sans quoi l'entité ne peut pas exister : ce qui la contient, les deux bouts d'une
    /// dépendance, la cible d'une référence. Les classes visées par un type n'en font pas partie :
    /// supprimées, elles y laissent leur nom.
    pub(crate) fn required_entities(&self) -> Vec<EntityId> {
        match self {
            Self::System(e) => (e.parent.into_iter().chain(e.target))
                .map(EntityId::System)
                .collect(),
            Self::MetadataField(e) => vec![EntityId::System(e.owner)],
            Self::MetadataValue(e) => {
                vec![EntityId::System(e.system), EntityId::MetadataField(e.field)]
            }
            Self::Dependency(e) => vec![EntityId::System(e.from), EntityId::System(e.to)],
            Self::Class(e) => vec![EntityId::System(e.system)],
            Self::Attribute(e) => vec![EntityId::Class(e.class)],
            Self::Method(e) => vec![EntityId::Class(e.class)],
            Self::Parameter(e) => vec![EntityId::Method(e.method)],
            Self::ReturnValue(e) => vec![EntityId::Method(e.method)],
            Self::IoValue(e) => vec![EntityId::System(e.owner)],
        }
    }

    /// Classes du projet visées par le type de l'entité, ou par ce qu'une classe implémente, sans
    /// doublon ; vide si elle n'en porte pas.
    pub(crate) fn typed_classes(&self) -> Vec<ClassId> {
        let mut out: Vec<ClassId> = Vec::new();
        for class in self.types().iter().flat_map(TypeRef::classes) {
            if !out.contains(&class) {
                out.push(class);
            }
        }
        out
    }

    /// Le type d'un membre, ou tous ceux qu'une classe implémente.
    pub(crate) fn types(&self) -> &[TypeRef] {
        match self {
            Self::Class(class) => &class.implements,
            _ => (self.type_spec()).map_or(&[], |spec| std::slice::from_ref(&spec.ty)),
        }
    }

    pub(crate) fn types_mut(&mut self) -> &mut [TypeRef] {
        match self {
            Self::Class(class) => &mut class.implements,
            _ => (self.type_spec_mut()).map_or(&mut [], |spec| std::slice::from_mut(&mut spec.ty)),
        }
    }

    /// `class` disparaît : les types qui la visaient n'en gardent que le nom.
    pub(crate) fn detach_class(&mut self, class: ClassId, name: &str) {
        for ty in self.types_mut() {
            *ty = ty.with_class_as_external(class, name);
        }
    }

    /// Le type porté par un attribut, un paramètre, un retour ou une entrée / sortie.
    pub fn type_spec(&self) -> Option<&TypeSpec> {
        match self {
            Self::Attribute(e) => Some(&e.spec),
            Self::Parameter(e) => Some(&e.spec),
            Self::ReturnValue(e) => Some(&e.spec),
            Self::IoValue(e) => Some(&e.spec),
            _ => None,
        }
    }

    pub fn type_spec_mut(&mut self) -> Option<&mut TypeSpec> {
        match self {
            Self::Attribute(e) => Some(&mut e.spec),
            Self::Parameter(e) => Some(&mut e.spec),
            Self::ReturnValue(e) => Some(&mut e.spec),
            Self::IoValue(e) => Some(&mut e.spec),
            _ => None,
        }
    }
}

macro_rules! entity_from {
    ($($ty:ident),* $(,)?) => {$(
        impl From<$ty> for Entity {
            fn from(value: $ty) -> Self {
                Self::$ty(value)
            }
        }
    )*};
}
entity_from!(
    System,
    MetadataField,
    MetadataValue,
    Dependency,
    Class,
    Attribute,
    Method,
    Parameter,
    ReturnValue,
    IoValue,
);
