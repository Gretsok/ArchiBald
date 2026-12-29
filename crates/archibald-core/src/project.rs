use crate::index::Index;
use crate::shared::Table;
use crate::*;
use std::collections::HashSet;

/// Niveaux de systèmes imbriqués, racine comprise. Les parcours récursifs (specs, vues) peuvent donc
/// compter sur une pile bornée.
pub const MAX_DEPTH: usize = 64;

/// Photo complète d'un projet en mémoire. Lecture libre ; écriture par [`Workspace`] ou
/// [`Project::apply`]. Une copie est immédiate : elle partage avec l'original tout ce que ni l'un ni
/// l'autre n'a changé depuis.
#[derive(Clone, Debug)]
pub struct Project {
    root: SystemId,
    systems: Table<SystemId, System>,
    metadata_fields: Table<MetadataFieldId, MetadataField>,
    metadata_values: Table<(SystemId, MetadataFieldId), MetadataValue>,
    dependencies: Table<DependencyId, Dependency>,
    classes: Table<ClassId, Class>,
    attributes: Table<AttributeId, Attribute>,
    methods: Table<MethodId, Method>,
    parameters: Table<ParameterId, Parameter>,
    return_values: Table<MethodId, ReturnValue>,
    io_values: Table<IoValueId, IoValue>,
    index: Index,
}

/// L'index est déduit des entités : il ne compte pas dans l'égalité. La déstructuration oblige à
/// trancher pour tout nouveau champ.
impl PartialEq for Project {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            root,
            systems,
            metadata_fields,
            metadata_values,
            dependencies,
            classes,
            attributes,
            methods,
            parameters,
            return_values,
            io_values,
            index: _,
        } = self;
        *root == other.root
            && *systems == other.systems
            && *metadata_fields == other.metadata_fields
            && *metadata_values == other.metadata_values
            && *dependencies == other.dependencies
            && *classes == other.classes
            && *attributes == other.attributes
            && *methods == other.methods
            && *parameters == other.parameters
            && *return_values == other.return_values
            && *io_values == other.io_values
    }
}

impl Project {
    /// Projet vide : seulement le système racine, qui porte le nom du projet.
    pub fn new(name: impl Into<String>) -> Self {
        Self::with_root(System::new(None, name, Position::default()))
    }

    fn with_root(root: System) -> Self {
        let mut systems = Table::default();
        let id = root.id;
        systems.insert(id, root);
        Self {
            root: id,
            systems,
            metadata_fields: Table::default(),
            metadata_values: Table::default(),
            dependencies: Table::default(),
            classes: Table::default(),
            attributes: Table::default(),
            methods: Table::default(),
            parameters: Table::default(),
            return_values: Table::default(),
            io_values: Table::default(),
            index: Index::default(),
        }
    }

    /// Reconstruit un projet lu en base. `None` s'il n'y a pas exactement un système racine, ou si
    /// le résultat n'est pas [valide](Project::is_valid).
    pub fn from_entities(entities: impl IntoIterator<Item = Entity>) -> Option<Self> {
        let entities: Vec<_> = entities.into_iter().collect();
        let mut roots = entities.iter().filter_map(|e| match e {
            Entity::System(s) if s.parent.is_none() => Some(s.clone()),
            _ => None,
        });
        let root = roots.next()?;
        if roots.next().is_some() {
            return None;
        }
        let mut project = Self::with_root(root);
        entities
            .into_iter()
            .for_each(|e| project.insert_or_replace(e));
        project.is_valid().then_some(project)
    }

    /// Vrai si l'on peut parcourir ce projet sans risque : tous les systèmes descendent de la racine,
    /// à [`MAX_DEPTH`] niveaux au plus, rien ne vise une entité absente (cible d'une référence
    /// comprise), aucun type n'est imbriqué sur plus de [`MAX_TYPE_DEPTH`] niveaux, et chaque valeur
    /// de métadonnée convient à un champ qui s'applique. À vérifier après [`Project::apply`] quand
    /// les changements viennent d'ailleurs que de [`Workspace`] ou de [`merge`].
    ///
    /// Les règles de genre (ce qu'un système peut contenir) n'en font pas partie : les enfreindre
    /// ne rend aucun parcours dangereux, et un projet relu doit pouvoir s'ouvrir.
    pub fn is_valid(&self) -> bool {
        self.hierarchy_is_valid()
            && self.references_are_valid()
            && self.types_are_bounded()
            && self.metadata_is_valid()
    }

    /// Une boucle est hors d'atteinte depuis la racine : la descente se termine toujours.
    fn hierarchy_is_valid(&self) -> bool {
        if self.system(self.root).is_none_or(|s| s.parent.is_some()) {
            return false;
        }
        let mut level = vec![self.root];
        let mut reached = 0;
        for _ in 0..MAX_DEPTH {
            reached += level.len();
            let children = |id| self.index.child_systems.of(id);
            level = level.into_iter().flat_map(children).collect();
        }
        level.is_empty() && reached == self.system_count()
    }

    fn references_are_valid(&self) -> bool {
        let system = |id| self.systems.contains_key(&id);
        let class = |id| self.classes.contains_key(&id);
        let method = |id| self.methods.contains_key(&id);
        // Une cible ne mène nulle part plus loin : `resolve` ne fait qu'un pas.
        let target = |id| system(id) && !self.is_reference(id);
        (self.systems.values()).all(|s| s.target.is_none_or(target))
            && self.metadata_fields.values().all(|f| system(f.owner))
            && (self.dependencies.values()).all(|d| system(d.from) && system(d.to))
            && self.classes.values().all(|c| system(c.system))
            && self.attributes.values().all(|a| class(a.class))
            && self.methods.values().all(|m| class(m.class))
            && self.parameters.values().all(|p| method(p.method))
            && self.return_values.values().all(|r| method(r.method))
            && self.io_values.values().all(|v| system(v.owner))
            && (self.types()).all(|ty| ty.classes().into_iter().all(class))
            && (self.dependencies.values()).all(|d| {
                let mut linked = d.linked.iter();
                linked.all(|id| Dependency::accepts_link_to(*id) && self.contains(*id))
            })
            && self.implementations_have_no_loop()
    }

    fn types_are_bounded(&self) -> bool {
        self.types().all(|ty| ty.depth() <= MAX_TYPE_DEPTH)
    }

    fn types(&self) -> impl Iterator<Item = &TypeRef> {
        let attributes = self.attributes.values().map(|a| &a.spec.ty);
        let parameters = self.parameters.values().map(|p| &p.spec.ty);
        let returns = self.return_values.values().map(|r| &r.spec.ty);
        let io_values = self.io_values.values().map(|v| &v.spec.ty);
        let implemented = self.classes.values().flat_map(|c| &c.implements);
        (attributes.chain(parameters).chain(returns).chain(io_values)).chain(implemented)
    }

    /// Suppose la hiérarchie valide.
    fn metadata_is_valid(&self) -> bool {
        let mut options = HashSet::new();
        let unique = self.metadata_fields.values().all(|f| match &f.kind {
            MetadataKind::Enumeration(list) => list.iter().all(|o| options.insert(o.id)),
            MetadataKind::FreeText => true,
        });
        unique
            && self.metadata_values.values().all(|v| {
                self.metadata_field(v.field)
                    .is_some_and(|f| f.kind.accepts(&v.content) && self.field_applies(f, v.system))
            })
    }

    /// Toutes les entités, parents avant enfants et cibles avant leurs références (ordre
    /// insérable en base).
    pub fn entities(&self) -> Vec<Entity> {
        let mut out = Vec::new();
        let mut references = Vec::new();
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            match self.systems.get(&id) {
                // Une référence est une feuille : la remettre à plus tard ne prive aucun enfant
                // de son parent.
                Some(s) if s.kind == SystemKind::Reference => references.push(s.clone().into()),
                Some(s) => out.push(s.clone().into()),
                None => {}
            }
            stack.extend(self.child_systems(id).map(|s| s.id));
        }
        out.append(&mut references);
        out.extend(self.metadata_fields.values().cloned().map(Entity::from));
        out.extend(self.metadata_values.values().cloned().map(Entity::from));
        out.extend(self.dependencies.values().cloned().map(Entity::from));
        out.extend(self.classes.values().cloned().map(Entity::from));
        out.extend(self.attributes.values().cloned().map(Entity::from));
        out.extend(self.methods.values().cloned().map(Entity::from));
        out.extend(self.parameters.values().cloned().map(Entity::from));
        out.extend(self.return_values.values().cloned().map(Entity::from));
        out.extend(self.io_values.values().cloned().map(Entity::from));
        out
    }

    /// Applique des changements déjà validés, sans contrôle.
    pub fn apply(&mut self, changes: &ChangeSet) {
        changes.0.iter().for_each(|c| self.apply_change(c));
    }

    pub(crate) fn apply_change(&mut self, change: &Change) {
        match (&change.before, &change.after) {
            (_, Some(entity)) => self.insert_or_replace(entity.clone()),
            (Some(entity), None) => drop(self.remove(entity.id())),
            (None, None) => {}
        }
    }

    fn insert_or_replace(&mut self, entity: Entity) {
        // Retirer d'abord : l'index oublie les liens de l'ancienne version.
        self.remove(entity.id());
        self.index.add(&entity);
        match entity {
            Entity::System(e) => self.systems.insert(e.id, e),
            Entity::MetadataField(e) => self.metadata_fields.insert(e.id, e),
            Entity::MetadataValue(e) => self.metadata_values.insert((e.system, e.field), e),
            Entity::Dependency(e) => self.dependencies.insert(e.id, e),
            Entity::Class(e) => self.classes.insert(e.id, e),
            Entity::Attribute(e) => self.attributes.insert(e.id, e),
            Entity::Method(e) => self.methods.insert(e.id, e),
            Entity::Parameter(e) => self.parameters.insert(e.id, e),
            Entity::ReturnValue(e) => self.return_values.insert(e.method, e),
            Entity::IoValue(e) => self.io_values.insert(e.id, e),
        }
    }

    fn remove(&mut self, id: EntityId) -> Option<Entity> {
        let removed = match id {
            EntityId::System(id) => self.systems.remove(&id).map(Entity::from),
            EntityId::MetadataField(id) => self.metadata_fields.remove(&id).map(Entity::from),
            EntityId::MetadataValue(s, f) => self.metadata_values.remove(&(s, f)).map(Entity::from),
            EntityId::Dependency(id) => self.dependencies.remove(&id).map(Entity::from),
            EntityId::Class(id) => self.classes.remove(&id).map(Entity::from),
            EntityId::Attribute(id) => self.attributes.remove(&id).map(Entity::from),
            EntityId::Method(id) => self.methods.remove(&id).map(Entity::from),
            EntityId::Parameter(id) => self.parameters.remove(&id).map(Entity::from),
            EntityId::ReturnValue(id) => self.return_values.remove(&id).map(Entity::from),
            EntityId::IoValue(id) => self.io_values.remove(&id).map(Entity::from),
        }?;
        self.index.remove(&removed);
        Some(removed)
    }

    // --- Accès direct ---

    pub fn root(&self) -> SystemId {
        self.root
    }

    /// Nom du projet, porté par le système racine.
    pub fn name(&self) -> &str {
        self.systems.get(&self.root).map_or("", |s| &s.name)
    }

    /// Comme [`Project::entity`], sans rien copier.
    pub fn contains(&self, id: EntityId) -> bool {
        match id {
            EntityId::System(id) => self.systems.contains_key(&id),
            EntityId::MetadataField(id) => self.metadata_fields.contains_key(&id),
            EntityId::MetadataValue(s, f) => self.metadata_values.contains_key(&(s, f)),
            EntityId::Dependency(id) => self.dependencies.contains_key(&id),
            EntityId::Class(id) => self.classes.contains_key(&id),
            EntityId::Attribute(id) => self.attributes.contains_key(&id),
            EntityId::Method(id) => self.methods.contains_key(&id),
            EntityId::Parameter(id) => self.parameters.contains_key(&id),
            EntityId::ReturnValue(id) => self.return_values.contains_key(&id),
            EntityId::IoValue(id) => self.io_values.contains_key(&id),
        }
    }

    pub fn entity(&self, id: EntityId) -> Option<Entity> {
        match id {
            EntityId::System(id) => self.system(id).cloned().map(Entity::from),
            EntityId::MetadataField(id) => self.metadata_field(id).cloned().map(Entity::from),
            EntityId::MetadataValue(s, f) => self.metadata_value(s, f).cloned().map(Entity::from),
            EntityId::Dependency(id) => self.dependency(id).cloned().map(Entity::from),
            EntityId::Class(id) => self.class(id).cloned().map(Entity::from),
            EntityId::Attribute(id) => self.attribute(id).cloned().map(Entity::from),
            EntityId::Method(id) => self.method(id).cloned().map(Entity::from),
            EntityId::Parameter(id) => self.parameter(id).cloned().map(Entity::from),
            EntityId::ReturnValue(id) => self.return_value(id).cloned().map(Entity::from),
            EntityId::IoValue(id) => self.io_value(id).cloned().map(Entity::from),
        }
    }

    pub fn system(&self, id: SystemId) -> Option<&System> {
        self.systems.get(&id)
    }
    pub fn class(&self, id: ClassId) -> Option<&Class> {
        self.classes.get(&id)
    }
    pub fn dependency(&self, id: DependencyId) -> Option<&Dependency> {
        self.dependencies.get(&id)
    }
    pub fn metadata_field(&self, id: MetadataFieldId) -> Option<&MetadataField> {
        self.metadata_fields.get(&id)
    }
    pub fn metadata_value(&self, s: SystemId, f: MetadataFieldId) -> Option<&MetadataValue> {
        self.metadata_values.get(&(s, f))
    }
    pub fn attribute(&self, id: AttributeId) -> Option<&Attribute> {
        self.attributes.get(&id)
    }
    pub fn method(&self, id: MethodId) -> Option<&Method> {
        self.methods.get(&id)
    }
    pub fn parameter(&self, id: ParameterId) -> Option<&Parameter> {
        self.parameters.get(&id)
    }
    pub fn return_value(&self, id: MethodId) -> Option<&ReturnValue> {
        self.return_values.get(&id)
    }
    pub fn io_value(&self, id: IoValueId) -> Option<&IoValue> {
        self.io_values.get(&id)
    }

    pub fn systems(&self) -> impl Iterator<Item = &System> {
        self.systems.values()
    }
    pub fn classes(&self) -> impl Iterator<Item = &Class> {
        self.classes.values()
    }
    pub fn dependencies(&self) -> impl Iterator<Item = &Dependency> {
        self.dependencies.values()
    }
    pub fn metadata_fields(&self) -> impl Iterator<Item = &MetadataField> {
        self.metadata_fields.values()
    }
    pub fn metadata_values(&self) -> impl Iterator<Item = &MetadataValue> {
        self.metadata_values.values()
    }
    pub fn attributes(&self) -> impl Iterator<Item = &Attribute> {
        self.attributes.values()
    }
    pub fn methods(&self) -> impl Iterator<Item = &Method> {
        self.methods.values()
    }
    pub fn parameters(&self) -> impl Iterator<Item = &Parameter> {
        self.parameters.values()
    }
    pub fn return_values(&self) -> impl Iterator<Item = &ReturnValue> {
        self.return_values.values()
    }
    /// Toutes les entrées et sorties du projet ; celles d'un système : [`Project::io_values`].
    pub fn all_io_values(&self) -> impl Iterator<Item = &IoValue> {
        self.io_values.values()
    }

    // --- Requêtes ---

    pub fn child_systems(&self, parent: SystemId) -> impl Iterator<Item = &System> {
        let ids = self.index.child_systems.of(parent);
        ids.filter_map(|id| self.system(id))
    }

    pub fn classes_of(&self, system: SystemId) -> impl Iterator<Item = &Class> {
        let ids = self.index.classes.of(system);
        ids.filter_map(|id| self.class(id))
    }

    pub fn attributes_of(&self, class: ClassId) -> Vec<&Attribute> {
        let ids = self.index.attributes.of(class);
        let mut v: Vec<_> = ids.filter_map(|id| self.attribute(id)).collect();
        v.sort_by_key(|a| (a.order, a.id));
        v
    }

    pub fn methods_of(&self, class: ClassId) -> Vec<&Method> {
        let ids = self.index.methods.of(class);
        let mut v: Vec<_> = ids.filter_map(|id| self.method(id)).collect();
        v.sort_by_key(|m| (m.order, m.id));
        v
    }

    pub fn parameters_of(&self, method: MethodId) -> Vec<&Parameter> {
        let ids = self.index.parameters.of(method);
        let mut v: Vec<_> = ids.filter_map(|id| self.parameter(id)).collect();
        v.sort_by_key(|p| (p.order, p.id));
        v
    }

    /// Entrées ou sorties de `owner`, triées par `order`.
    pub fn io_values(&self, owner: SystemId, direction: IoDirection) -> Vec<&IoValue> {
        let ids = self.index.io_values.of(owner);
        let values = ids.filter_map(|id| self.io_value(id));
        let mut v: Vec<_> = values.filter(|v| v.direction == direction).collect();
        v.sort_by_key(|v| (v.order, v.id));
        v
    }

    /// Références qui visent `system`, triées par identifiant.
    pub fn references_to(&self, system: SystemId) -> Vec<SystemId> {
        self.index.references.of(system).collect()
    }

    /// Cible d'une référence ; tout autre système (ou un identifiant inconnu) est rendu tel quel.
    pub fn reference_target_or_self(&self, system: SystemId) -> SystemId {
        match self.system(system) {
            Some(System {
                kind: SystemKind::Reference,
                target: Some(target),
                ..
            }) => *target,
            _ => system,
        }
    }

    /// Points d'entrée (tâches, requêtes HTTP) dans l'ordre hiérarchique : parcours en profondeur,
    /// frères par ordre de nom sans tenir compte de la casse. Pour la fenêtre de recherche.
    pub fn entry_points(&self) -> Vec<SystemId> {
        self.in_hierarchical_order(SystemKind::is_entry_point)
    }

    /// Points de sortie, dans le même ordre que [`Project::entry_points`].
    pub fn exit_points(&self) -> Vec<SystemId> {
        self.in_hierarchical_order(SystemKind::is_exit_point)
    }

    /// Les systèmes d'un genre retenu : parcours en profondeur, frères par ordre de nom.
    pub fn in_hierarchical_order(&self, keep: impl Fn(SystemKind) -> bool) -> Vec<SystemId> {
        let mut out = Vec::new();
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            if self.system(id).is_some_and(|s| keep(s.kind)) {
                out.push(id);
            }
            let mut children: Vec<_> = self
                .child_systems(id)
                .map(|s| (crate::fold_case_and_accents(&s.name), s.id))
                .collect();
            children.sort();
            // À l'envers : le premier nom sort le premier de la pile.
            stack.extend(children.into_iter().rev().map(|(_, id)| id));
        }
        out
    }

    /// Système qui utilise le type porté par `id` : celui de la classe d'un attribut, paramètre ou
    /// retour, ou le propriétaire d'une entrée / sortie.
    pub fn system_using_type(&self, id: EntityId) -> Option<SystemId> {
        match id {
            EntityId::IoValue(id) => self.io_value(id).map(|v| v.owner),
            _ => self
                .owning_class(id)
                .and_then(|c| self.class(c))
                .map(|c| c.system),
        }
    }

    /// Du système lui-même jusqu'à la racine. Se termine même sur des changements non vérifiés qui
    /// décriraient une boucle.
    pub fn ancestors_or_self(&self, id: SystemId) -> impl Iterator<Item = &System> {
        std::iter::successors(self.system(id), |s| s.parent.and_then(|p| self.system(p)))
            .take(MAX_DEPTH)
    }

    pub fn is_ancestor_or_self(&self, ancestor: SystemId, id: SystemId) -> bool {
        self.ancestors_or_self(id).any(|s| s.id == ancestor)
    }

    /// Champs de `owner` d'une portée donnée, dans l'ordre de leur liste.
    pub fn fields_with_scope(&self, owner: SystemId, scope: MetadataScope) -> Vec<&MetadataField> {
        let ids = self.index.fields.of(owner);
        let fields = ids.filter_map(|id| self.metadata_field(id));
        let mut v: Vec<_> = fields.filter(|f| f.scope == scope).collect();
        v.sort_by_key(|f| (f.order, f.id));
        v
    }

    /// Champs définis par `owner` pour ses descendants : ceux qu'il leur transmet.
    pub fn fields_transmitted_by(&self, owner: SystemId) -> Vec<&MetadataField> {
        self.fields_with_scope(owner, MetadataScope::Descendants)
    }

    /// Champs propres à `system` : lui seul les renseigne, ils ne se transmettent pas.
    pub fn own_fields(&self, system: SystemId) -> Vec<&MetadataField> {
        self.fields_with_scope(system, MetadataScope::Own)
    }

    pub fn is_reference(&self, system: SystemId) -> bool {
        self.system(system)
            .is_some_and(|s| s.kind == SystemKind::Reference)
    }

    /// Champs que `system` hérite de tous ses ancêtres, racine en premier. Aucun pour une
    /// référence.
    pub fn fields_inherited_by(&self, system: SystemId) -> Vec<&MetadataField> {
        if self.is_reference(system) {
            return Vec::new();
        }
        let mut owners: Vec<_> = self
            .ancestors_or_self(system)
            .skip(1)
            .map(|s| s.id)
            .collect();
        owners.reverse();
        owners
            .into_iter()
            .flat_map(|o| self.fields_transmitted_by(o))
            .collect()
    }

    /// Champs que `system` peut renseigner : ceux qu'il hérite, puis les siens.
    pub fn fields_applicable_to(&self, system: SystemId) -> Vec<&MetadataField> {
        let mut fields = self.fields_inherited_by(system);
        fields.extend(self.own_fields(system));
        fields
    }

    /// Vrai si `system` peut renseigner `field`. Jamais pour une référence : elle n'est qu'un
    /// renvoi.
    pub fn field_applies(&self, field: &MetadataField, system: SystemId) -> bool {
        if self.is_reference(system) {
            return false;
        }
        match field.scope {
            MetadataScope::Own => field.owner == system,
            MetadataScope::Descendants => {
                field.owner != system && self.is_ancestor_or_self(field.owner, system)
            }
        }
    }

    /// Le nœud visible dans le graphe de `graph` qui représente `system` (lui-même ou son
    /// ancêtre enfant direct de `graph`). `None` si `system` est hors de `graph` ou est `graph`.
    pub fn node_representing(&self, graph: SystemId, system: SystemId) -> Option<SystemId> {
        self.ancestors_or_self(system)
            .find(|s| s.parent == Some(graph))
            .map(|s| s.id)
    }

    /// Classe qui possède l'attribut, la méthode, le paramètre ou le retour.
    pub fn owning_class(&self, id: EntityId) -> Option<ClassId> {
        match id {
            EntityId::Class(id) => Some(id),
            EntityId::Attribute(id) => self.attribute(id).map(|a| a.class),
            EntityId::Method(id) | EntityId::ReturnValue(id) => self.method(id).map(|m| m.class),
            EntityId::Parameter(id) => self
                .parameter(id)
                .and_then(|p| self.method(p.method))
                .map(|m| m.class),
            _ => None,
        }
    }

    /// Tous les endroits d'une classe dont le type vise une classe du projet : (attribut,
    /// paramètre ou retour ; classe qui le possède ; classe visée). La classe elle-même pour ce
    /// qu'elle implémente. Une collection donne une ligne par classe visée. Les entrées et sorties, qui n'appartiennent à aucune classe :
    /// [`Project::type_uses`].
    pub fn class_member_type_uses(
        &self,
    ) -> impl Iterator<Item = (EntityId, ClassId, ClassId)> + '_ {
        let each = |id, owner: Option<ClassId>, spec: &TypeSpec| {
            let targets = owner.map(|_| spec.classes()).unwrap_or_default();
            targets
                .into_iter()
                .filter_map(move |t| Some((id, owner?, t)))
        };
        let attributes = (self.attributes.values())
            .flat_map(move |a| each(EntityId::Attribute(a.id), Some(a.class), &a.spec));
        let parameters = self.parameters.values().flat_map(move |p| {
            let owner = self.method(p.method).map(|m| m.class);
            each(EntityId::Parameter(p.id), owner, &p.spec)
        });
        let returns = self.return_values.values().flat_map(move |r| {
            let owner = self.method(r.method).map(|m| m.class);
            each(EntityId::ReturnValue(r.method), owner, &r.spec)
        });
        let implementations = self.classes.values().flat_map(|c| {
            let targets = c.implements.iter().flat_map(TypeRef::classes);
            targets.map(move |target| (EntityId::Class(c.id), c.id, target))
        });
        attributes
            .chain(parameters)
            .chain(returns)
            .chain(implementations)
    }

    /// Classes qui implémentent (ou étendent) `contract`, triées par identifiant.
    pub fn implementations_of(&self, contract: ClassId) -> impl Iterator<Item = &Class> {
        self.typed_by(contract).filter_map(|id| match id {
            EntityId::Class(id) => self.class(id),
            _ => None,
        })
    }

    /// Tous les endroits dont le type vise une classe du projet, entrées et sorties comprises :
    /// (élément typé ; système qui l'utilise ; classe visée).
    pub fn type_uses(&self) -> impl Iterator<Item = (EntityId, SystemId, ClassId)> + '_ {
        let classes = self
            .class_member_type_uses()
            .filter_map(move |(id, owner, target)| Some((id, self.class(owner)?.system, target)));
        let io = self.io_values.values().flat_map(|v| {
            let targets = v.spec.classes().into_iter();
            targets.map(move |t| (EntityId::IoValue(v.id), v.owner, t))
        });
        classes.chain(io)
    }

    /// Vrai si `from` a le droit d'utiliser un type de `to` : même système, l'un contient l'autre,
    /// ou une dépendance relie `from` (ou un ancêtre) à `to` (ou un ancêtre).
    pub fn can_use_types_of(&self, from: SystemId, to: SystemId) -> bool {
        if self.is_ancestor_or_self(from, to) || self.is_ancestor_or_self(to, from) {
            return true;
        }
        let targets: HashSet<_> = self.ancestors_or_self(to).map(|s| s.id).collect();
        self.ancestors_or_self(from)
            .flat_map(|s| self.index.outgoing.of(s.id))
            .any(|(to, _)| targets.contains(&to))
    }

    // --- Parcours internes, pour les commandes ---

    /// Système dont le graphe montre ce nœud ; `None` pour la racine ou un nœud absent.
    pub(crate) fn graph_of_node(&self, node: NodeId) -> Option<SystemId> {
        match node {
            NodeId::System(id) => self.system(id)?.parent,
            NodeId::Class(id) => Some(self.class(id)?.system),
        }
    }

    pub(crate) fn system_count(&self) -> usize {
        self.systems.len()
    }

    /// Une autre dépendance que `except` relie déjà ce couple orienté.
    pub(crate) fn has_other_dependency(&self, except: &Dependency) -> bool {
        let mut outgoing = self.index.outgoing.of(except.from);
        outgoing.any(|(to, id)| to == except.to && id != except.id)
    }

    /// Dépendances qui partent de `system` ou y arrivent.
    pub(crate) fn dependencies_touching(
        &self,
        system: SystemId,
    ) -> impl Iterator<Item = &Dependency> {
        let outgoing = self.index.outgoing.of(system).map(|(_, id)| id);
        let ids = outgoing.chain(self.index.incoming.of(system));
        ids.filter_map(|id| self.dependency(id))
    }

    pub(crate) fn values_of_system(
        &self,
        system: SystemId,
    ) -> impl Iterator<Item = &MetadataValue> {
        let ids = self.index.values_by_system.of(system);
        ids.filter_map(move |field| self.metadata_value(system, field))
    }

    pub(crate) fn values_of_field(
        &self,
        field: MetadataFieldId,
    ) -> impl Iterator<Item = &MetadataValue> {
        let ids = self.index.values_by_field.of(field);
        ids.filter_map(move |system| self.metadata_value(system, field))
    }

    pub(crate) fn io_value_ids(&self, owner: SystemId) -> impl Iterator<Item = IoValueId> {
        self.index.io_values.of(owner)
    }

    /// Dépendances auxquelles `element` est lié à la main.
    pub(crate) fn linked_by(&self, element: EntityId) -> impl Iterator<Item = DependencyId> {
        self.index.linked_by.of(element)
    }

    /// Attributs, paramètres, retours et entrées / sorties dont le type vise `class`, et classes
    /// qui l'implémentent.
    pub(crate) fn typed_by(&self, class: ClassId) -> impl Iterator<Item = EntityId> {
        self.index.typed_by.of(class)
    }

    /// Classes visées par les attributs, paramètres et retours de `class`, et celles qu'elle
    /// implémente.
    pub(crate) fn types_used_by(&self, class: ClassId) -> Vec<ClassId> {
        let attributes = self.index.attributes.of(class);
        let mut specs: Vec<_> = attributes
            .filter_map(|id| self.attribute(id))
            .map(|a| &a.spec)
            .collect();
        for method in self.index.methods.of(class) {
            let parameters = self.index.parameters.of(method);
            specs.extend(
                parameters
                    .filter_map(|id| self.parameter(id))
                    .map(|p| &p.spec),
            );
            specs.extend(self.return_value(method).map(|r| &r.spec));
        }
        let implemented = self.class(class).map_or(&[][..], |c| &c.implements);
        let implemented = implemented.iter().flat_map(TypeRef::classes);
        let members = specs.into_iter().flat_map(TypeSpec::classes);
        members.chain(implemented).collect()
    }

    /// `system` et tous ses descendants, parents avant enfants.
    pub fn subtree(&self, system: SystemId) -> Vec<SystemId> {
        let mut out = vec![system];
        let mut next = 0;
        while let Some(id) = out.get(next).copied() {
            out.extend(self.index.child_systems.of(id));
            next += 1;
        }
        out
    }

    /// Ce qui disparaît directement avec `id`. Les types qui visent une classe n'en font pas
    /// partie : ils lui survivent.
    pub(crate) fn owned_by(&self, id: EntityId) -> Vec<EntityId> {
        let index = &self.index;
        let mut out = Vec::new();
        match id {
            EntityId::System(id) => {
                out.extend(index.child_systems.of(id).map(EntityId::System));
                out.extend(index.classes.of(id).map(EntityId::Class));
                out.extend(index.fields.of(id).map(EntityId::MetadataField));
                let values = index.values_by_system.of(id);
                out.extend(values.map(|f| EntityId::MetadataValue(id, f)));
                let links = self.dependencies_touching(id);
                out.extend(links.map(|d| EntityId::Dependency(d.id)));
                out.extend(index.io_values.of(id).map(EntityId::IoValue));
                // Une référence ne survit pas à sa cible.
                out.extend(index.references.of(id).map(EntityId::System));
            }
            EntityId::MetadataField(id) => {
                let values = index.values_by_field.of(id);
                out.extend(values.map(|s| EntityId::MetadataValue(s, id)));
            }
            EntityId::Class(id) => {
                out.extend(index.attributes.of(id).map(EntityId::Attribute));
                out.extend(index.methods.of(id).map(EntityId::Method));
            }
            EntityId::Method(id) => {
                out.extend(index.parameters.of(id).map(EntityId::Parameter));
                out.extend(self.return_value(id).map(|_| EntityId::ReturnValue(id)));
            }
            EntityId::MetadataValue(..)
            | EntityId::Dependency(_)
            | EntityId::Attribute(_)
            | EntityId::Parameter(_)
            | EntityId::ReturnValue(_)
            | EntityId::IoValue(_) => {}
        }
        out
    }
}
