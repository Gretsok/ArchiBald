//! Projet de démonstration « normal » : l'architecture d'ArchiBald lui-même, avec un historique,
//! des transactions de chaque état et un conflit.

use crate::build::{Builder, Res};
use archibald_core::{
    ChangeSet, Command, Entity, EntityId, MetadataKind, MetadataOption, MetadataOptionId, NodeId,
    Position, Resolutions, merge,
};
use archibald_store::{Location, Signature, Store, TransactionId};
use std::path::Path;

fn human(message: &str) -> Signature {
    Signature {
        author: "Camille".into(),
        by_ai: false,
        message: message.into(),
    }
}

fn ai(message: &str) -> Signature {
    Signature {
        author: "Claude".into(),
        by_ai: true,
        message: message.into(),
    }
}

/// Description d'une classe : système, nom, rôle, listes closes, attributs, méthodes.
struct C {
    system: &'static str,
    name: &'static str,
    description: &'static str,
    attrs_closed: bool,
    methods_closed: bool,
    attrs: &'static [&'static str],
    methods: &'static [&'static str],
}

/// Crée toutes les classes avant leurs membres : un type peut viser une classe déclarée plus bas.
fn classes(b: &mut Builder, list: &[C]) -> Res<()> {
    for c in list {
        b.class(
            c.system,
            c.name,
            c.description,
            c.attrs_closed,
            c.methods_closed,
        )?;
    }
    for c in list {
        for a in c.attrs {
            b.attribute(c.name, a)?;
        }
        for m in c.methods {
            b.method(c.name, m)?;
        }
    }
    Ok(())
}

/// Écrit le travail accumulé comme un commit de la version principale.
fn commit(store: &mut Store, b: &mut Builder, who: &Signature) -> Res<()> {
    let changes = b.take();
    store.commit_signed(None, &changes, who)?;
    Ok(())
}

pub fn create(path: &Path) -> Res<()> {
    let mut b = Builder::new("ArchiBald");
    let (mut store, _) = Store::create(&Location::Sqlite(path.into()), b.ws.project())?;

    foundations(&mut b)?;
    commit(
        &mut store,
        &mut b,
        &human("Cadrage : racine, couches et responsables"),
    )?;
    crates(&mut b)?;
    commit(
        &mut store,
        &mut b,
        &human("Les huit crates et leurs dépendances"),
    )?;
    core_modules(&mut b)?;
    commit(
        &mut store,
        &mut b,
        &human("archibald-core : modules et invariants"),
    )?;
    core_classes(&mut b)?;
    commit(
        &mut store,
        &mut b,
        &human("archibald-core : modèle, commandes, changements"),
    )?;
    store_system(&mut b)?;
    commit(
        &mut store,
        &mut b,
        &human("archibald-store : dépôt, historique et transactions"),
    )?;
    export_i18n(&mut b)?;
    commit(
        &mut store,
        &mut b,
        &human("archibald-i18n et archibald-export"),
    )?;
    canvas(&mut b)?;
    commit(
        &mut store,
        &mut b,
        &human("archibald-canvas : thème et graphe nodal"),
    )?;
    interfaces(&mut b)?;
    commit(&mut store, &mut b, &human("archibald-cli et archibald-mcp"))?;
    app(&mut b)?;
    commit(
        &mut store,
        &mut b,
        &human("archibald-app : écrans, inspecteur, session"),
    )?;
    layout(&mut b)?;
    commit(
        &mut store,
        &mut b,
        &human("Mise en page de tous les graphes"),
    )?;

    // Une transaction de l'IA, appliquée sans conflit.
    let (id, mut t) = begin(&mut store, &b, &ai("Documenter les formats d'export"))?;
    t.update_system("archibald-export/markdown", |s| {
        s.description = "Rend les specs en Markdown compact : ce qui est imposé est séparé de ce qui est laissé libre.".into();
    })?;
    t.update_system("archibald-export/json", |s| {
        s.description =
            "Rend les mêmes specs en JSON stable, imbriqué et indépendant de la langue.".into();
    })?;
    let mut commits = tx_commit(&mut store, id, &mut t, 0, &ai("Préciser les deux formats"))?;
    t.attribute(
        "Specs",
        "JSON_FORMAT_VERSION: u32 // Incrémenté à tout changement incompatible",
    )?;
    commits = tx_commit(
        &mut store,
        id,
        &mut t,
        commits,
        &ai("Exposer la version du format JSON"),
    )?;
    store.submit(id)?;
    apply(&mut store, id, commits, &human(""))?;
    b.reload(store.load()?.project);

    // Un essai abandonné.
    let (id, mut t) = begin(
        &mut store,
        &b,
        &ai("Essai : renommer archibald-i18n en archibald-locales"),
    )?;
    t.update_system("archibald-i18n", |s| s.name = "archibald-locales".into())?;
    tx_commit(&mut store, id, &mut t, 0, &ai("Renommer le crate"))?;
    store.discard(id)?;

    // Une transaction de l'utilisateur, encore ouverte.
    let (id, mut t) = begin(&mut store, &b, &human("Ajouter la couche Infrastructure"))?;
    add_layer(&mut t, "Infrastructure")?;
    tx_commit(
        &mut store,
        id,
        &mut t,
        0,
        &human("Nouvelle option de couche"),
    )?;

    // La proposition de l'IA qui entrera en conflit.
    let (id, mut t) = begin(
        &mut store,
        &b,
        &ai("Ajouter le suivi de synchronisation du dépôt"),
    )?;
    sync_module(&mut t)?;
    let mut commits = tx_commit(&mut store, id, &mut t, 0, &ai("Créer le module sync"))?;
    t.update_system("archibald-store/repo", |s| {
        s.description = "Traduit chaque ChangeSet en requêtes SQL et relit le projet, sans jamais décider de la révision.".into();
    })?;
    t.update_class("Revision", |c| {
        c.description =
            "Position dans la suite des écritures ; sert à détecter une version locale périmée."
                .into();
    })?;
    commits = tx_commit(
        &mut store,
        id,
        &mut t,
        commits,
        &ai("Préciser le dépôt et la révision"),
    )?;
    let failure = t.class_id("Failure")?;
    t.exec(Command::Delete(vec![EntityId::Class(failure)]))?;
    tx_commit(
        &mut store,
        id,
        &mut t,
        commits,
        &ai("Retirer Failure, doublon de StoreError"),
    )?;
    store.submit(id)?;

    // La version principale avance sur le même champ, après la proposition.
    b.update_system("archibald-store/repo", |s| {
        s.description =
            "Lit et écrit les entités en base ; verrouille la révision avant chaque écriture."
                .into();
    })?;
    commit(&mut store, &mut b, &human("Préciser le rôle du dépôt"))?;
    b.method(
        "Store",
        "pulse(&mut self) -> Pulse // Les deux compteurs, en une requête",
    )?;
    commit(
        &mut store,
        &mut b,
        &human("Store::pulse pour surveiller la base"),
    )?;
    b.update_system("archibald-mcp", |s| s.strict_dependencies = true)?;
    commit(&mut store, &mut b, &human("archibald-mcp devient strict"))?;
    Ok(())
}

// --- Transactions ---

fn begin(store: &mut Store, main: &Builder, who: &Signature) -> Res<(TransactionId, Builder)> {
    let snapshot = store.begin(who)?;
    let t = Builder::resume(snapshot.project, main.names.clone());
    Ok((snapshot.transaction.id, t))
}

/// Écrit dans la transaction ce que le constructeur a accumulé ; renvoie son nombre de commits.
fn tx_commit(
    store: &mut Store,
    id: TransactionId,
    t: &mut Builder,
    expected: i64,
    who: &Signature,
) -> Res<i64> {
    let changes: ChangeSet = t.take();
    Ok(store.commit_to(id, expected, &changes, who)?.commits)
}

fn apply(store: &mut Store, id: TransactionId, commits: i64, by: &Signature) -> Res<()> {
    let snapshot = store.transaction(id)?;
    let main = store.load()?;
    let merged = merge(&main.project, &snapshot.changes, &Resolutions::new())
        .map_err(|conflicts| format!("{} conflit(s) inattendu(s)", conflicts.len()))?;
    store.apply(id, commits, main.revision, &merged, by)?;
    Ok(())
}

fn add_layer(t: &mut Builder, label: &str) -> Res<()> {
    let id = *t.names.fields.get("Couche").ok_or("champ Couche absent")?;
    let mut field =
        t.ws.project()
            .metadata_field(id)
            .cloned()
            .ok_or("champ disparu")?;
    if let MetadataKind::Enumeration(options) = &mut field.kind {
        options.push(MetadataOption {
            id: MetadataOptionId::new(),
            label: label.into(),
        });
    }
    t.exec(Command::Update(Entity::MetadataField(field)))
}

fn sync_module(t: &mut Builder) -> Res<()> {
    let id = t.system(
        "archibald-store/sync",
        "Surveille la révision en base et prévient l'application quand sa version locale est périmée.",
        false,
    )?;
    t.dep(
        "archibald-store/sync",
        "archibald-store/log",
        "Lit les compteurs de révision et de transactions.",
    )?;
    classes(
        t,
        &[C {
            system: "archibald-store/sync",
            name: "SyncMonitor",
            description: "Interroge la base à intervalle régulier, sans jamais charger le projet.",
            attrs_closed: false,
            methods_closed: false,
            attrs: &[
                "last: Pulse // Dernier état connu",
                "interval_ms: u64 // Délai entre deux lectures",
            ],
            methods: &[
                "poll(&mut self) -> Pulse // Renvoie l'état courant et retient le précédent",
            ],
        }],
    )?;
    let at = t.below("archibald-store")?;
    t.place(NodeId::System(id), at)?;
    let class = t.class_id("SyncMonitor")?;
    t.place(NodeId::Class(class), Position::new(at.x + 368.0, at.y))
}

// --- Contenu ---

fn foundations(b: &mut Builder) -> Res<()> {
    let root = b.ws.project().root();
    let mut system =
        b.ws.project()
            .system(root)
            .cloned()
            .ok_or("racine absente")?;
    system.description = "Application de bureau qui dessine l'architecture d'un projet sous forme de graphes et en tire des specs pour une IA.".into();
    b.exec(Command::Update(system.into()))?;
    b.field(
        "",
        "Couche",
        "Rôle du système dans l'architecture.",
        &[
            "Domaine",
            "Persistance",
            "Présentation",
            "Interface IA",
            "Outillage",
        ],
        true,
    )?;
    b.field(
        "",
        "Responsable",
        "Équipe qui répond du système.",
        &[],
        false,
    )?;
    Ok(())
}

fn crates(b: &mut Builder) -> Res<()> {
    b.krate(
        "archibald-core",
        "Modèle du projet, commandes annulables et diagnostics ; aucune entrée-sortie.",
        true,
        "Domaine",
        "Équipe noyau",
    )?;
    b.krate(
        "archibald-i18n",
        "Traductions françaises et anglaises embarquées dans le binaire.",
        true,
        "Outillage",
        "Équipe interface",
    )?;
    b.krate(
        "archibald-store",
        "Lit et écrit le projet dans SQLite ou PostgreSQL, avec historique et transactions.",
        true,
        "Persistance",
        "Équipe plateforme",
    )?;
    b.krate(
        "archibald-export",
        "Produit les specs Markdown et JSON destinées à une IA.",
        true,
        "Interface IA",
        "Équipe IA",
    )?;
    b.krate(
        "archibald-canvas",
        "Thème et graphe nodal : placement, tracé, interaction et accessibilité.",
        false,
        "Présentation",
        "Équipe interface",
    )?;
    b.krate(
        "archibald-app",
        "Application de bureau : écrans, inspecteur et fil de persistance.",
        false,
        "Présentation",
        "Équipe interface",
    )?;
    b.krate(
        "archibald-cli",
        "Exporte, contrôle et fusionne un projet sans interface graphique.",
        false,
        "Outillage",
        "Équipe plateforme",
    )?;
    b.krate(
        "archibald-mcp",
        "Serveur MCP : une IA lit le projet et le modifie par les mêmes commandes.",
        false,
        "Interface IA",
        "Équipe IA",
    )?;
    b.dep(
        "archibald-store",
        "archibald-core",
        "Lit et écrit les entités et les ChangeSet du noyau.",
    )?;
    b.dep(
        "archibald-export",
        "archibald-core",
        "Parcourt le projet pour décrire systèmes, classes et changements.",
    )?;
    // Volontairement sans description : export est strict, c'est un diagnostic attendu.
    b.dep("archibald-export", "archibald-i18n", "")?;
    b.dep(
        "archibald-canvas",
        "archibald-core",
        "Dessine le modèle et émet des commandes.",
    )?;
    b.dep(
        "archibald-canvas",
        "archibald-i18n",
        "Libellés et noms accessibles traduits.",
    )?;
    b.dep(
        "archibald-app",
        "archibald-core",
        "Exécute les commandes sur le projet ouvert.",
    )?;
    b.dep(
        "archibald-app",
        "archibald-i18n",
        "Tous les textes de l'interface.",
    )?;
    b.dep(
        "archibald-app",
        "archibald-store",
        "Ouvre, écrit et surveille la base du projet.",
    )?;
    b.dep(
        "archibald-app",
        "archibald-export",
        "Exporte les specs et décrit l'historique.",
    )?;
    b.dep(
        "archibald-app",
        "archibald-canvas",
        "Affiche le graphe de chaque système.",
    )?;
    b.dep(
        "archibald-cli",
        "archibald-core",
        "Fusionne les transactions et vérifie les diagnostics.",
    )?;
    b.dep(
        "archibald-cli",
        "archibald-store",
        "Ouvre le projet et lit son historique.",
    )?;
    b.dep(
        "archibald-cli",
        "archibald-export",
        "Écrit les specs et le compte rendu des changements.",
    )?;
    b.dep(
        "archibald-cli",
        "archibald-i18n",
        "Messages dans la langue de l'utilisateur.",
    )?;
    b.dep(
        "archibald-mcp",
        "archibald-core",
        "Valide les opérations de l'IA par Workspace::execute.",
    )?;
    b.dep(
        "archibald-mcp",
        "archibald-store",
        "Écrit dans une transaction, jamais sur la version principale.",
    )?;
    b.dep(
        "archibald-mcp",
        "archibald-export",
        "Donne à l'IA les specs du projet.",
    )?;
    b.dep(
        "archibald-mcp",
        "archibald-i18n",
        "Réponses dans la langue demandée.",
    )?;
    Ok(())
}

fn core_modules(b: &mut Builder) -> Res<()> {
    b.field(
        "archibald-core",
        "Invariant",
        "Règle que le module garantit.",
        &[],
        false,
    )?;
    let modules: &[(&str, &str)] = &[
        (
            "workspace",
            "Projet ouvert et historique d'annulation ; point d'entrée unique des modifications.",
        ),
        (
            "transaction",
            "Valide chaque commande, l'applique et en déduit le ChangeSet.",
        ),
        (
            "merge",
            "Fusion à trois voies d'un ChangeSet sur un projet plus récent, champ par champ.",
        ),
        (
            "diagnostics",
            "Contrôle la cohérence des specs ; informe sans jamais bloquer.",
        ),
        (
            "project",
            "État complet du projet : entités indexées, parcours et règle de dépendance.",
        ),
        (
            "change",
            "Changement d'une entité (avant et après), ChangeSet et son inverse.",
        ),
        (
            "command",
            "Intentions de l'utilisateur et erreurs de validation.",
        ),
        (
            "model",
            "Entités du domaine : système, classe, dépendance, membres typés.",
        ),
    ];
    for (name, description) in modules {
        b.system(
            &format!("archibald-core/{name}"),
            description,
            *name == "model",
        )?;
    }
    b.system(
        "archibald-core/merge/engine",
        "Parcourt les changements, détecte les désaccords et ordonne le résultat.",
        false,
    )?;
    b.system(
        "archibald-core/merge/fields",
        "Compare et recombine deux versions d'une entité champ par champ.",
        false,
    )?;
    b.dep(
        "archibald-core/merge/engine",
        "archibald-core/merge/fields",
        "Délègue la comparaison de chaque entité.",
    )?;
    let deps: &[(&str, &str, &str)] = &[
        (
            "workspace",
            "transaction",
            "Délègue la validation et l'application d'une commande.",
        ),
        (
            "workspace",
            "change",
            "Garde les ChangeSet pour annuler et rétablir.",
        ),
        ("workspace", "project", "Possède le projet courant."),
        ("workspace", "command", "Reçoit les commandes à exécuter."),
        (
            "transaction",
            "project",
            "Lit l'état et le modifie, étape par étape.",
        ),
        (
            "transaction",
            "command",
            "Interprète chaque variante de commande.",
        ),
        (
            "transaction",
            "change",
            "Produit le ChangeSet de la commande.",
        ),
        (
            "merge",
            "project",
            "Fusionne sur la version principale du moment.",
        ),
        ("merge", "change", "Lit les changements à intégrer."),
        (
            "diagnostics",
            "project",
            "Parcourt les entités à contrôler.",
        ),
        (
            "project",
            "change",
            "Applique des changements déjà validés.",
        ),
        ("project", "model", "Stocke et indexe les entités."),
        (
            "change",
            "model",
            "Porte l'état avant et après de chaque entité.",
        ),
        (
            "command",
            "model",
            "Transporte les entités à créer ou remplacer.",
        ),
    ];
    for (from, to, description) in deps {
        b.dep(
            &format!("archibald-core/{from}"),
            &format!("archibald-core/{to}"),
            description,
        )?;
    }
    b.set(
        "archibald-core/workspace",
        "Invariant",
        "Une commande refusée ne change ni le projet ni l'historique.",
    )?;
    b.set(
        "archibald-core/transaction",
        "Invariant",
        "Un ChangeSet s'applique tel quel : parents avant enfants.",
    )?;
    b.set(
        "archibald-core/merge",
        "Invariant",
        "Seuls les vrais désaccords sont renvoyés, tous à la fois.",
    )?;
    b.set(
        "archibald-core/project",
        "Invariant",
        "Aucune règle n'est contrôlée ici : les changements sont déjà validés.",
    )?;
    Ok(())
}

fn core_classes(b: &mut Builder) -> Res<()> {
    classes(
        b,
        &[
            C {
                system: "archibald-core/model",
                name: "System",
                description: "Groupe sémantique avec une responsabilité ; la racine est le projet.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &[
                    "id: SystemId",
                    "parent: Option<SystemId> // Absent pour la racine",
                    "name: String",
                    "description: String // Responsabilité en quelques mots",
                    "strict_dependencies: bool // Interdit toute dépendance non déclarée",
                    "position: Position",
                ],
                methods: &[
                    "new(parent: Option<SystemId>, name: String, position: Position) -> Self",
                ],
            },
            C {
                system: "archibald-core/model",
                name: "Position",
                description: "Coin haut-gauche d'un nœud, en unités du graphe.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["x: f32", "y: f32"],
                methods: &["new(x: f32, y: f32) -> Self"],
            },
            C {
                system: "archibald-core/model",
                name: "Class",
                description: "Nœud non ouvrable : attributs et méthodes, listes closes ou non.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &[
                    "id: ClassId",
                    "system: SystemId",
                    "name: String",
                    "description: String",
                    "attributes_exhaustive: bool // Vrai : l'IA ne doit rien ajouter",
                    "methods_exhaustive: bool",
                    "position: Position",
                ],
                methods: &["new(system: SystemId, name: String, position: Position) -> Self"],
            },
            C {
                system: "archibald-core/model",
                name: "MetadataField",
                description: "Champ défini par un système pour tous ses descendants.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "id: MetadataFieldId",
                    "owner: SystemId",
                    "name: String",
                    "kind: MetadataKind // Texte libre ou énumération",
                    "required: bool",
                    "order: i32",
                ],
                methods: &[],
            },
            C {
                system: "archibald-core/model",
                name: "Dependency",
                description: "Le système `from` fait appel au système `to`.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &[
                    "id: DependencyId",
                    "from: SystemId",
                    "to: SystemId",
                    "description: String // Exigée si `from` est strict",
                ],
                methods: &[],
            },
            C {
                system: "archibald-core/model",
                name: "Attribute",
                description: "Encart imbriqué d'une classe, typé.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "id: AttributeId",
                    "class: ClassId",
                    "name: String",
                    "spec: TypeSpec",
                    "order: i32",
                ],
                methods: &[],
            },
            C {
                system: "archibald-core/model",
                name: "Method",
                description: "Encart imbriqué d'une classe ; porte paramètres et retour.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "id: MethodId",
                    "class: ClassId",
                    "name: String",
                    "description: String",
                    "order: i32",
                ],
                methods: &[],
            },
            C {
                system: "archibald-core/model",
                name: "Parameter",
                description: "Paramètre d'une méthode, typé comme un attribut.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "id: ParameterId",
                    "method: MethodId",
                    "name: String",
                    "spec: TypeSpec",
                    "order: i32",
                ],
                methods: &[],
            },
            C {
                system: "archibald-core/model",
                name: "TypeSpec",
                description: "Type d'un attribut, d'un paramètre ou d'un retour, et façon de le transmettre.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "ty: TypeRef // Non précisé, extérieur ou classe du projet",
                    "passing: Passing // Copie, référence ou non précisé",
                ],
                methods: &[
                    "class(&self) -> Option<ClassId> // Classe du projet visée, s'il y en a une",
                ],
            },
            C {
                system: "archibald-core/command",
                name: "Command",
                description: "Intention de l'utilisateur ; l'appelant fournit les identifiants créés.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "Create: Entity",
                    "Update: Entity // Changer le parent déplace",
                    "Delete: Vec<EntityId> // Avec tout ce qui en dépend",
                    "MoveNodes: Vec<(NodeId, Position)>",
                    "SetMetadata: MetadataContent // Aucun contenu : efface",
                    "Batch: Vec<Command> // Une seule étape d'annulation",
                ],
                methods: &[],
            },
            C {
                system: "archibald-core/command",
                name: "CommandError",
                description: "Raison pour laquelle une commande est refusée.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "NotFound: EntityId",
                    "AlreadyExists: EntityId",
                    "RootIsFixed",
                    "CyclicHierarchy",
                    "SelfDependency",
                    "DependencyAcrossHierarchy",
                    "DuplicateDependency",
                    "MetadataNotApplicable",
                    "MetadataTypeMismatch",
                    "OwnerIsFixed",
                ],
                methods: &[],
            },
            C {
                system: "archibald-core/change",
                name: "Change",
                description: "État d'une entité avant et après ; création ou suppression si l'un manque.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["before: Option<Entity>", "after: Option<Entity>"],
                methods: &[
                    "created(entity: Entity) -> Self",
                    "deleted(entity: Entity) -> Self",
                    "updated(before: Entity, after: Entity) -> Self",
                ],
            },
            C {
                system: "archibald-core/change",
                name: "ChangeSet",
                description: "Suite indivisible de changements : unité d'annulation, de persistance et de fusion.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &["changes: Vec<Change> // Applicable tel quel : parents avant enfants"],
                methods: &[
                    "is_empty(&self) -> bool",
                    "net(&self) -> Self // Un changement par entité touchée",
                    "inverse(&self) -> Self // Pour annuler",
                ],
            },
            C {
                system: "archibald-core/project",
                name: "Project",
                description: "Toutes les entités d'un projet, indexées pour les parcours.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "root: SystemId",
                    "systems: BTreeMap<SystemId, System>",
                    "dependencies: BTreeMap<DependencyId, Dependency>",
                ],
                methods: &[
                    "new(name: String) -> Self // Seulement la racine",
                    "apply(&mut self, changes: &ChangeSet) // Sans contrôle : déjà validés",
                    "entities(&self) -> Vec<Entity> // Parents avant enfants",
                    "root_system(&self) -> System",
                    "dependency_satisfied(&self, from: SystemId, to: SystemId) -> bool // Même système, contenant ou dépendance déclarée",
                    "fields_applicable_to(&self, system: SystemId) -> Vec<MetadataField>",
                ],
            },
            C {
                system: "archibald-core/workspace",
                name: "Workspace",
                description: "Projet ouvert et pile d'annulation (500 étapes au plus).",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "project: Project",
                    "undo: VecDeque<ChangeSet>",
                    "redo: Vec<ChangeSet>",
                ],
                methods: &[
                    "execute(&mut self, command: Command) -> Result<ChangeSet, CommandError> // Valide, applique, renvoie ce qu'il faut persister",
                    "undo(&mut self) -> Option<ChangeSet>",
                    "redo(&mut self) -> Option<ChangeSet>",
                    "can_undo(&self) -> bool",
                    "replace(&mut self, project: Project) // Vide l'historique",
                ],
            },
            C {
                system: "archibald-core/diagnostics",
                name: "Diagnostic",
                description: "Un constat sur les specs, du plus grave au moins grave.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &[
                    "severity: Severity",
                    "target: EntityId",
                    "kind: DiagnosticKind // Nom vide, dépendance manquante, cycle…",
                ],
                methods: &["diagnose(project: &Project) -> Vec<Self> // Informe, ne bloque jamais"],
            },
            C {
                system: "archibald-core/diagnostics",
                name: "Severity",
                description: "Gravité d'un diagnostic.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["Info", "Warning", "Error"],
                methods: &[],
            },
            C {
                system: "archibald-core/diagnostics",
                name: "DiagnosticKind",
                description: "Nature du constat.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &[
                    "MissingName",
                    "DuplicateName",
                    "MissingDescription",
                    "MissingMetadata: String",
                    "MissingDependency",
                    "UndescribedDependency",
                    "DependencyCycle",
                ],
                methods: &[],
            },
            C {
                system: "archibald-core/merge",
                name: "Merge",
                description: "Point d'entrée de la fusion (fonction libre `merge`).",
                attrs_closed: true,
                methods_closed: false,
                attrs: &[],
                methods: &[
                    "merge(target: &Project, changes: &ChangeSet, resolutions: &Resolution) -> Result<ChangeSet, Vec<Conflict>> // Ne modifie jamais `target`",
                ],
            },
            C {
                system: "archibald-core/merge",
                name: "Conflict",
                description: "Un vrai désaccord entre le projet et les changements à intégrer.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "entity: EntityId",
                    "kind: ConflictKind",
                    "base: Option<Entity>",
                    "target: Option<Entity>",
                    "incoming: Option<Entity>",
                ],
                methods: &[],
            },
            C {
                system: "archibald-core/merge",
                name: "ConflictKind",
                description: "Nature du désaccord.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "BothChanged: Vec<Field>",
                    "DeletedInTarget",
                    "DeletedInChanges",
                    "Invalid: CommandError",
                ],
                methods: &[],
            },
            C {
                system: "archibald-core/merge",
                name: "Resolution",
                description: "Quel côté garder pour une entité en conflit.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["KeepTarget", "TakeIncoming"],
                methods: &[],
            },
        ],
    )
}

fn store_system(b: &mut Builder) -> Res<()> {
    b.system(
        "archibald-store/log",
        "Historique des commits et transactions isolées, à la manière de Git.",
        false,
    )?;
    b.system(
        "archibald-store/repo",
        "Traduit chaque changement en requêtes et relit le projet.",
        false,
    )?;
    b.system(
        "archibald-store/schema",
        "Crée et migre les tables ; refuse un schéma plus récent.",
        false,
    )?;
    b.system(
        "archibald-store/sql",
        "Une seule connexion pour SQLite et PostgreSQL, avec ses transactions.",
        false,
    )?;
    b.dep(
        "archibald-store/log",
        "archibald-store/repo",
        "Écrit ses commits dans la même transaction que les entités.",
    )?;
    b.dep(
        "archibald-store/repo",
        "archibald-store/schema",
        "Initialise les tables au premier projet.",
    )?;
    b.dep(
        "archibald-store/repo",
        "archibald-store/sql",
        "Exécute les requêtes via la connexion unifiée.",
    )?;
    b.dep(
        "archibald-store/schema",
        "archibald-store/sql",
        "Exécute les migrations.",
    )?;
    classes(
        b,
        &[
            C {
                system: "archibald-store",
                name: "Store",
                description: "Connexion à la base d'un projet ; envoyable vers le fil dédié.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["conn: Conn"],
                methods: &[
                    "create(location: &Location, project: &Project) -> Result<(Self, Revision), StoreError> // Refuse d'écraser un fichier",
                    "open(location: &Location) -> Result<(Self, Snapshot), StoreError> // Migre le schéma si besoin",
                    "load(&mut self) -> Snapshot // Projet et révision d'une même lecture",
                    "revision(&mut self) -> Revision // Lecture légère pour détecter une version périmée",
                    "commit(&mut self, changes: &ChangeSet) -> Commit // Tout ou rien",
                    "commit_signed(&mut self, changes: &ChangeSet, signature: &Signature) -> Commit",
                    "history(&mut self, before: Option<i64>, limit: usize) -> Vec<LoggedCommit>",
                    "begin(&mut self, signature: &Signature) -> TransactionSnapshot",
                    "commit_to(&mut self, id: TransactionId, expected: i64, changes: &ChangeSet) -> Transaction",
                    "submit(&mut self, id: TransactionId) -> Transaction",
                    "discard(&mut self, id: TransactionId) -> Transaction",
                    "apply(&mut self, id: TransactionId, merged: &ChangeSet) -> Commit // Fusion déjà calculée",
                ],
            },
            C {
                system: "archibald-store",
                name: "Location",
                description: "Où vit la base : fichier SQLite ou serveur PostgreSQL.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &["Sqlite: PathBuf", "Postgres: PostgresConfig"],
                methods: &["display_name(&self) -> String // Sans le mot de passe"],
            },
            C {
                system: "archibald-store",
                name: "PostgresConfig",
                description: "Paramètres de connexion à un serveur.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &[
                    "host: String",
                    "port: u16",
                    "database: String",
                    "user: String",
                    "password: String // Jamais écrit dans un journal",
                    "tls: bool",
                ],
                methods: &["from_url(url: &str) -> Result<Self, StoreError>"],
            },
            C {
                system: "archibald-store",
                name: "Revision",
                description: "Compteur de synchronisation.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "number: i64 // Augmente de 1 à chaque écriture validée",
                    "updated_at_ms: i64",
                ],
                methods: &[],
            },
            C {
                system: "archibald-store",
                name: "Snapshot",
                description: "Le projet et sa révision, lus ensemble.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["project: Project", "revision: Revision"],
                methods: &[],
            },
            C {
                system: "archibald-store",
                name: "Commit",
                description: "Résultat d'une écriture.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "before: Revision",
                    "after: Revision // Différente de `before` : un autre poste a écrit",
                ],
                methods: &[],
            },
            C {
                system: "archibald-store",
                name: "StoreError",
                description: "Échecs de persistance.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &[
                    "AlreadyExists",
                    "NotAProject",
                    "Conflict: String",
                    "Stale: Revision",
                    "TransactionClosed",
                    "InvalidLocation: String",
                ],
                methods: &[],
            },
            C {
                system: "archibald-store/log",
                name: "Signature",
                description: "Qui écrit, et pourquoi.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "author: String // « Claude », nom de session…",
                    "by_ai: bool",
                    "message: String // Titre d'une transaction",
                ],
                methods: &[],
            },
            C {
                system: "archibald-store/log",
                name: "TransactionStatus",
                description: "Étape de la vie d'une transaction.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["Open", "Submitted", "Applied", "Discarded"],
                methods: &[],
            },
            C {
                system: "archibald-store/log",
                name: "Transaction",
                description: "Copie isolée du projet qui accumule ses propres commits.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &[
                    "id: TransactionId",
                    "signature: Signature",
                    "status: TransactionStatus",
                    "base: Revision // Version principale d'origine",
                    "commits: i64 // Sert aussi de numéro de version",
                ],
                methods: &[],
            },
            C {
                system: "archibald-store/log",
                name: "LoggedCommit",
                description: "Un commit de l'historique, avec ses changements.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "signature: Signature",
                    "revision: Option<i64>",
                    "transaction: Option<TransactionId>",
                    "changes: ChangeSet",
                ],
                methods: &[],
            },
            C {
                system: "archibald-store/log",
                name: "TransactionSnapshot",
                description: "Contenu d'une transaction : base + changements = projet.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "transaction: Transaction",
                    "base: Project",
                    "project: Project",
                    "changes: ChangeSet // Effet net, à donner à `merge`",
                ],
                methods: &[],
            },
            C {
                system: "archibald-store/log",
                name: "Pulse",
                description: "Les deux compteurs à surveiller.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "revision: Revision",
                    "transactions: i64 // Augmente à chaque évolution d'une transaction",
                ],
                methods: &[],
            },
            C {
                system: "archibald-store/repo",
                name: "Repository",
                description: "Fonctions de lecture et d'écriture des entités (module sans état).",
                attrs_closed: true,
                methods_closed: false,
                attrs: &[],
                methods: &[
                    "read_project(conn: &mut Conn) -> Result<Project, StoreError>",
                    "apply_change(conn: &mut Conn, change: &Change) -> Result<(), StoreError>",
                    "lock_revision(conn: &mut Conn) -> Result<Revision, StoreError> // Un seul écrivain à la fois",
                ],
            },
            C {
                system: "archibald-store/schema",
                name: "Migrations",
                description: "Versions successives du schéma.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["CURRENT_VERSION: i64", "MIGRATIONS: &[&str]"],
                methods: &[
                    "migrate(conn: &mut Conn) -> Result<(), StoreError>",
                    "check_version(conn: &mut Conn) -> Result<i64, StoreError>",
                ],
            },
            C {
                system: "archibald-store/sql",
                name: "Conn",
                description: "Connexion SQLite ou PostgreSQL derrière la même interface.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["dialect: Dialect"],
                methods: &[
                    "open_sqlite(path: &Path, create: bool) -> Result<Self, StoreError>",
                    "connect_postgres(config: &PostgresConfig) -> Result<Self, StoreError>",
                    "transaction(&mut self, mode: TxMode) -> Result<(), StoreError>",
                    "ensure_alive(&mut self) -> Result<(), StoreError> // Reconnecte une fois",
                ],
            },
            C {
                system: "archibald-store/sql",
                name: "Dialect",
                description: "Moteur de la connexion.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["Sqlite", "Postgres"],
                methods: &[],
            },
            C {
                system: "archibald-store/sql",
                name: "TxMode",
                description: "Lecture seule ou écriture (verrou pris).",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["Read", "Write"],
                methods: &[],
            },
            C {
                system: "archibald-store/sql",
                name: "Value",
                description: "Valeur liée à une requête.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["Int: i64", "Text: String", "Bool: bool"],
                methods: &[],
            },
        ],
    )
}

fn export_i18n(b: &mut Builder) -> Res<()> {
    b.system(
        "archibald-i18n/locales",
        "Un fichier TOML par langue et par domaine : commun, canevas, application, export.",
        false,
    )?;
    classes(
        b,
        &[C {
            system: "archibald-i18n",
            name: "Lang",
            description: "Langue de l'interface et des specs ; les tests exigent les mêmes clés partout.",
            attrs_closed: false,
            methods_closed: false,
            attrs: &["Fr", "En"],
            methods: &[
                "code(self) -> &str",
                "native_name(self) -> &str // Dans sa propre langue",
                "from_locale(locale: &str) -> Option<Self> // fr, fr-FR, en_US…",
                "tr(self, key: &str) -> &str",
                "tr_with(self, key: &str, args: &[(&str, &str)]) -> String",
            ],
        }],
    )?;
    for (name, description) in [
        ("view", "Ordre et noms d'affichage des systèmes."),
        ("markdown", "Rend les specs en Markdown."),
        ("json", "Rend les specs en JSON."),
        (
            "changes",
            "Décrit un ChangeSet ligne à ligne, champ par champ.",
        ),
        ("conflict", "Met un conflit de fusion en phrases."),
    ] {
        b.system(&format!("archibald-export/{name}"), description, false)?;
    }
    b.dep(
        "archibald-export/markdown",
        "archibald-export/view",
        "Ordonne les enfants et nomme les systèmes.",
    )?;
    b.dep(
        "archibald-export/json",
        "archibald-export/view",
        "Mêmes ordre et noms que le Markdown.",
    )?;
    b.dep(
        "archibald-export/changes",
        "archibald-export/view",
        "Situe chaque changement par son chemin.",
    )?;
    b.dep(
        "archibald-export/conflict",
        "archibald-export/changes",
        "Réutilise les libellés des champs.",
    )?;
    classes(
        b,
        &[
            C {
                system: "archibald-export",
                name: "Specs",
                description: "Façade d'export : fonctions libres `to_markdown` et `to_json`.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &[],
                methods: &[
                    "to_markdown(project: &Project, scope: SystemId, lang: Lang) -> String // Le système et ses descendants",
                    "to_json(project: &Project, scope: SystemId) -> String // Indépendant de la langue",
                ],
            },
            C {
                system: "archibald-export/changes",
                name: "ChangeLine",
                description: "Une ligne du compte rendu d'un commit.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &[
                    "action: ChangeAction",
                    "entity: EntityId",
                    "label: String",
                    "fields: Vec<FieldChange>",
                ],
                methods: &[
                    "describe_changes(before: &Project, after: &Project, changes: &ChangeSet, lang: Lang) -> Vec<Self>",
                ],
            },
            C {
                system: "archibald-export/changes",
                name: "ChangeAction",
                description: "Ce qui est arrivé à l'entité.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["Added", "Removed", "Modified"],
                methods: &[],
            },
            C {
                system: "archibald-export/changes",
                name: "FieldChange",
                description: "Un champ modifié, avant et après.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["field: String", "before: String", "after: String"],
                methods: &[],
            },
            C {
                system: "archibald-export/conflict",
                name: "ConflictText",
                description: "Un conflit expliqué à l'utilisateur.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["title: String", "detail: String"],
                methods: &[
                    "describe_conflict(project: &Project, conflict: &Conflict, lang: Lang) -> Self",
                ],
            },
        ],
    )
}

fn canvas(b: &mut Builder) -> Res<()> {
    let modules: &[(&str, &str)] = &[
        (
            "theme",
            "Palettes claire et foncée, polices ; seul endroit où vivent des couleurs.",
        ),
        ("content", "Ce que chaque nœud affiche, extrait du projet."),
        (
            "layout",
            "Taille et lignes de texte d'un nœud, à l'échelle 1.",
        ),
        (
            "routing",
            "Tracé des flèches autour des nœuds, sans croisement inutile.",
        ),
        (
            "scene",
            "Mémorise mises en page et tracés entre deux images.",
        ),
        ("paint", "Dessine nœuds et flèches avec egui."),
        (
            "interaction",
            "Sélection, déplacement, création de liens, clavier.",
        ),
        (
            "accessibility",
            "Un nœud AccessKit nommé pour chaque élément interactif.",
        ),
    ];
    for (name, description) in modules {
        b.system(&format!("archibald-canvas/{name}"), description, false)?;
    }
    b.system(
        "archibald-canvas/routing/ports",
        "Répartit les points d'accroche d'une flèche sur chaque côté.",
        false,
    )?;
    b.system(
        "archibald-canvas/routing/detour",
        "Contourne les nœuds qui barrent le chemin direct.",
        false,
    )?;
    // Sans description, volontairement : module en chantier, signalé par un diagnostic.
    b.system("archibald-canvas/routing/spacing", "", false)?;
    b.dep(
        "archibald-canvas/routing/detour",
        "archibald-canvas/routing/ports",
        "Part des ports déjà choisis.",
    )?;
    b.dep(
        "archibald-canvas/routing/ports",
        "archibald-canvas/routing/spacing",
        "Écarte les flèches voisines.",
    )?;
    let deps: &[(&str, &str, &str)] = &[
        ("interaction", "scene", "Retrouve le nœud sous le curseur."),
        ("paint", "scene", "Dessine ce que la scène a mémorisé."),
        (
            "paint",
            "theme",
            "Toutes les couleurs viennent de la palette.",
        ),
        ("accessibility", "scene", "Décrit les nœuds visibles."),
        ("scene", "routing", "Demande le tracé des flèches."),
        ("scene", "layout", "Mesure chaque nœud."),
        ("scene", "content", "Part du contenu à afficher."),
        ("layout", "content", "Met en page le contenu d'un nœud."),
    ];
    for (from, to, description) in deps {
        b.dep(
            &format!("archibald-canvas/{from}"),
            &format!("archibald-canvas/{to}"),
            description,
        )?;
    }
    classes(
        b,
        &[
            C {
                system: "archibald-canvas",
                name: "CanvasEvent",
                description: "Ce que l'utilisateur a demandé pendant cette image.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "Execute: Command // Le graphe ne modifie jamais le projet",
                    "OpenSystem: SystemId",
                    "OpenParent",
                    "Rename: EntityId",
                ],
                methods: &[],
            },
            C {
                system: "archibald-canvas",
                name: "Selection",
                description: "Nœuds et dépendance sélectionnés.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &[
                    "nodes: BTreeSet<NodeId>",
                    "dependency: Option<DependencyId>",
                ],
                methods: &[],
            },
            C {
                system: "archibald-canvas/theme",
                name: "Palette",
                description: "Jeu de couleurs d'un thème.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["ink: Color32", "paper: Color32", "accent: Color32"],
                methods: &[
                    "light() -> Self",
                    "dark() -> Self",
                    "install(ctx: &Context) // Polices et styles",
                ],
            },
            C {
                system: "archibald-canvas/content",
                name: "Content",
                description: "Nœuds et liens d'un graphe, prêts à mettre en page.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["nodes: Vec<NodeContent>", "edges: Vec<EdgeContent>"],
                methods: &["of(project: &Project, graph: SystemId, lang: Lang) -> Self"],
            },
            C {
                system: "archibald-canvas/content",
                name: "NodeContent",
                description: "Texte, métadonnées et membres d'un nœud.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["id: NodeId", "name: String", "description: String"],
                methods: &[],
            },
            C {
                system: "archibald-canvas/content",
                name: "EdgeContent",
                description: "Une dépendance ou un lien de type.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["from: NodeId", "to: NodeId", "description: String"],
                methods: &[],
            },
            C {
                system: "archibald-canvas/layout",
                name: "NodeLayout",
                description: "Taille et lignes d'un nœud, identiques à tous les zooms.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "size: Vec2",
                    "lines: Vec<Line>",
                    "header: f32",
                    "footer: f32",
                ],
                methods: &["of(node: &NodeContent, lang: Lang, measure: &mut Measure) -> Self"],
            },
            C {
                system: "archibald-canvas/layout",
                name: "Measure",
                description: "Largeur des caractères, fournie par les polices ou par les tests.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[],
                methods: &["advance(&mut self, face: Face, c: char) -> f32"],
            },
            C {
                system: "archibald-canvas/routing",
                name: "Router",
                description: "Calcule le tracé de toutes les flèches d'un graphe.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["clearance: f32"],
                methods: &["route(&mut self, link: &Link) -> Route"],
            },
            C {
                system: "archibald-canvas/routing",
                name: "Link",
                description: "Une flèche à tracer, entre deux nœuds.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["from: NodeId", "to: NodeId"],
                methods: &[],
            },
            C {
                system: "archibald-canvas/routing",
                name: "Route",
                description: "Points d'un tracé.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["link: Link", "points: Vec<Pos2>"],
                methods: &[],
            },
            C {
                system: "archibald-canvas/scene",
                name: "Scene",
                description: "Cache des mises en page et des tracés.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["layouts: HashMap<NodeId, NodeLayout>"],
                methods: &[
                    "update(&mut self, content: &Content, measure: &mut Measure)",
                    "reroute(&mut self, router: &mut Router)",
                ],
            },
            C {
                system: "archibald-canvas/paint",
                name: "Pencil",
                description: "Pinceau d'un nœud ou d'une flèche.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["palette: Palette", "highlight: Highlight"],
                methods: &["draw(&mut self, scene: &Scene)"],
            },
            C {
                system: "archibald-canvas/paint",
                name: "Highlight",
                description: "Ce qui est mis en avant : sélection, survol, cible d'un lien.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["selected: Selection", "hovered: Option<NodeId>"],
                methods: &[],
            },
            C {
                system: "archibald-canvas/interaction",
                name: "Gesture",
                description: "Geste en cours.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &["Idle", "Panning", "Dragging", "Linking", "Selecting"],
                methods: &[
                    "update(&mut self, scene: &Scene, input: &InputState) -> Option<CanvasEvent>",
                ],
            },
            C {
                system: "archibald-canvas/accessibility",
                name: "Item",
                description: "Élément exposé aux lecteurs d'écran.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["role: String", "label: String", "bounds: Rect"],
                methods: &["tree(scene: &Scene, lang: Lang) -> Vec<Self>"],
            },
        ],
    )
}

fn interfaces(b: &mut Builder) -> Res<()> {
    b.system(
        "archibald-cli/source",
        "Résout un fichier SQLite ou une URL PostgreSQL en emplacement.",
        false,
    )?;
    b.system(
        "archibald-cli/history",
        "Commandes `history`, `transaction` et `revert`.",
        false,
    )?;
    b.dep(
        "archibald-cli/history",
        "archibald-cli/source",
        "Ouvre le projet demandé.",
    )?;
    b.system(
        "archibald-mcp/server",
        "Déclare les outils MCP et applique les droits donnés à l'IA.",
        false,
    )?;
    b.system(
        "archibald-mcp/session",
        "Un projet ouvert et sa transaction courante, pour un appel à la fois.",
        false,
    )?;
    b.system(
        "archibald-mcp/plan",
        "Simule des opérations sur une copie avant d'écrire quoi que ce soit.",
        false,
    )?;
    b.system(
        "archibald-mcp/ops",
        "Vocabulaire des opérations que l'IA peut demander.",
        false,
    )?;
    b.system(
        "archibald-mcp/refs",
        "Désigne les entités par des références lisibles.",
        false,
    )?;
    b.system(
        "archibald-mcp/placement",
        "Choisit où poser un nœud créé par l'IA.",
        false,
    )?;
    for (from, to, description) in [
        ("server", "session", "Délègue chaque appel d'outil."),
        ("session", "plan", "Simule avant d'écrire."),
        ("session", "ops", "Lit les opérations demandées."),
        ("plan", "ops", "Exécute chaque opération sur la copie."),
        ("plan", "refs", "Rend compte des entités créées."),
        ("plan", "placement", "Positionne ce qui est créé."),
    ] {
        b.dep(
            &format!("archibald-mcp/{from}"),
            &format!("archibald-mcp/{to}"),
            description,
        )?;
    }
    classes(
        b,
        &[
            C {
                system: "archibald-cli",
                name: "Common",
                description: "Ce que toute commande reçoit : le projet et la langue.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "project: String // Fichier SQLite ou URL PostgreSQL",
                    "lang: Option<Lang>",
                ],
                methods: &[],
            },
            C {
                system: "archibald-cli",
                name: "Failure",
                description: "Erreur d'usage ou d'accès, avec son code de sortie.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["message: String", "code: i32"],
                methods: &[],
            },
            C {
                system: "archibald-cli/source",
                name: "Opened",
                description: "Projet ouvert pour une commande.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["store: Store", "snapshot: Snapshot"],
                methods: &["fail(&self, error: StoreError) -> Failure"],
            },
            C {
                system: "archibald-cli/history",
                name: "TxCommand",
                description: "Sous-commandes de `transaction`.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["List", "Show", "Apply", "Discard"],
                methods: &[],
            },
            C {
                system: "archibald-mcp/server",
                name: "Server",
                description: "Serveur MCP sur stdio.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["session: ToolSession", "access: Access"],
                methods: &[],
            },
            C {
                system: "archibald-mcp/server",
                name: "Access",
                description: "Ce que l'utilisateur permet à l'IA, au lancement.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[
                    "ReadOnly",
                    "Propose // Écrire dans des transactions",
                    "Apply // Les appliquer aussi",
                ],
                methods: &[],
            },
            C {
                system: "archibald-mcp/session",
                name: "ToolSession",
                description: "Projet ouvert, transaction courante et droits.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "store: Store",
                    "workspace: Workspace",
                    "transaction: Option<TransactionId>",
                ],
                methods: &[
                    "preview(&self, operation: &Operation) -> Plan // Simule sans écrire",
                    "commit(&mut self, operation: &Operation) -> ToolReply // Dans la transaction, jamais sur la version principale",
                    "submit(&mut self) -> ToolReply",
                ],
            },
            C {
                system: "archibald-mcp/session",
                name: "ToolReply",
                description: "Réponse renvoyée à l'IA.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["message: String", "changed: bool"],
                methods: &[],
            },
            C {
                system: "archibald-mcp/plan",
                name: "Plan",
                description: "Résultat d'une simulation : changements et entités créées.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["changes: ChangeSet", "created: Created"],
                methods: &[
                    "build(project: &Project, operation: &Operation) -> Result<Self, OpError>",
                    "place(&self, placement: &Placement) -> Position",
                ],
            },
            C {
                system: "archibald-mcp/plan",
                name: "Created",
                description: "Une entité créée, désignée par une référence.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["id: String", "kind: Kind"],
                methods: &[],
            },
            C {
                system: "archibald-mcp/ops",
                name: "Operation",
                description: "Une demande de l'IA ; chaque variante devient une Command.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "CreateSystem",
                    "UpdateSystem",
                    "DeleteEntity",
                    "CreateClass",
                    "CreateAttribute",
                    "CreateMethod",
                    "SetMetadata",
                ],
                methods: &[],
            },
            C {
                system: "archibald-mcp/ops",
                name: "OpError",
                description: "Pourquoi une opération est refusée, en termes que l'IA peut corriger.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["operation: String", "message: String"],
                methods: &[],
            },
            C {
                system: "archibald-mcp/refs",
                name: "Kind",
                description: "Nature d'une entité désignée.",
                attrs_closed: true,
                methods_closed: false,
                attrs: &[
                    "System",
                    "Class",
                    "Attribute",
                    "Method",
                    "Parameter",
                    "Dependency",
                    "Field",
                ],
                methods: &["label(&self) -> String"],
            },
            C {
                system: "archibald-mcp/placement",
                name: "Placement",
                description: "Cherche une place libre dans un graphe.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["margin: f32"],
                methods: &[
                    "free_slot(&self, project: &Project, graph: SystemId) -> Position // Évite les nœuds existants",
                ],
            },
        ],
    )
}

fn app(b: &mut Builder) -> Res<()> {
    for (name, description) in [
        ("screens", "Accueil et éditeur de graphe."),
        (
            "inspector",
            "Panneau de propriétés de la sélection, entièrement au clavier.",
        ),
        (
            "review",
            "Relecture d'une transaction et règlement des conflits.",
        ),
        (
            "draft",
            "Saisies en cours, transformées en commandes à la validation.",
        ),
        ("action", "Ce que l'affichage demande à l'application."),
        (
            "session",
            "Le projet ouvert et sa synchronisation avec la base.",
        ),
    ] {
        b.system(&format!("archibald-app/{name}"), description, false)?;
    }
    b.system(
        "archibald-app/session/worker",
        "Fil dédié : toute lecture et écriture de la base passe par lui.",
        false,
    )?;
    b.system(
        "archibald-app/session/backend",
        "Interface de la base, remplaçable par un double dans les tests.",
        false,
    )?;
    b.dep(
        "archibald-app/session/worker",
        "archibald-app/session/backend",
        "Parle à la base par ce seul trait.",
    )?;
    for (from, to, description) in [
        (
            "screens",
            "inspector",
            "Affiche l'inspecteur à côté du graphe.",
        ),
        ("screens", "review", "Ouvre la relecture d'une transaction."),
        ("screens", "session", "Lit le projet ouvert."),
        ("screens", "action", "Émet les demandes de l'utilisateur."),
        ("inspector", "draft", "Garde les saisies non validées."),
        ("inspector", "action", "Émet les modifications."),
    ] {
        b.dep(
            &format!("archibald-app/{from}"),
            &format!("archibald-app/{to}"),
            description,
        )?;
    }
    classes(
        b,
        &[
            C {
                system: "archibald-app/screens",
                name: "Editor",
                description: "Graphe du système ouvert, avec son inspecteur.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["open: SystemId", "selection: Selection"],
                methods: &["show(&mut self, ui: &mut Ui, session: &Session) -> Vec<Action>"],
            },
            C {
                system: "archibald-app/screens",
                name: "Home",
                description: "Projets récents, création et ouverture.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["recent: Vec<PathBuf>"],
                methods: &["show(&mut self, ui: &mut Ui) -> Vec<Action>"],
            },
            C {
                system: "archibald-app/inspector",
                name: "Inspector",
                description: "Propriétés de l'élément sélectionné.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["target: EntityId"],
                methods: &[
                    "show(&mut self, ui: &mut Ui, project: &Project, drafts: &mut Drafts) -> Vec<Action>",
                ],
            },
            C {
                system: "archibald-app/review",
                name: "Review",
                description: "Conflits d'une transaction et choix de l'utilisateur.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["conflicts: Vec<Conflict>", "resolutions: Resolution"],
                methods: &[
                    "resolve(&mut self, entity: EntityId, side: Resolution)",
                    "merged(&self, project: &Project, changes: &ChangeSet) -> Result<ChangeSet, Vec<Conflict>>",
                ],
            },
            C {
                system: "archibald-app/draft",
                name: "Drafts",
                description: "Toutes les saisies en cours.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &["current: Draft"],
                methods: &["command(project: &Project, draft: &Draft) -> Option<Command>"],
            },
            C {
                system: "archibald-app/draft",
                name: "Draft",
                description: "Une saisie, rattachée à un champ.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["slot: Slot", "text: String"],
                methods: &[],
            },
            C {
                system: "archibald-app/draft",
                name: "Slot",
                description: "Champ visé par une saisie.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["Name", "Description", "Type", "Metadata"],
                methods: &[],
            },
            C {
                system: "archibald-app/action",
                name: "Action",
                description: "Demande de l'affichage, traitée après chaque image.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "Execute: Command",
                    "Undo",
                    "Redo",
                    "OpenSystem: SystemId",
                    "Export",
                ],
                methods: &[],
            },
            C {
                system: "archibald-app/session",
                name: "Session",
                description: "Projet ouvert, révision connue et état de synchronisation.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[
                    "workspace: Workspace",
                    "revision: Revision",
                    "status: SyncStatus",
                ],
                methods: &["execute(&mut self, command: Command) // L'écriture part au fil dédié"],
            },
            C {
                system: "archibald-app/session",
                name: "SyncStatus",
                description: "Écart entre la version locale et la base.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["Synced", "Saving", "Behind", "Offline"],
                methods: &[],
            },
            C {
                system: "archibald-app/session/worker",
                name: "Request",
                description: "Ce que l'interface demande au fil de la base.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &[
                    "Commit: ChangeSet",
                    "Reload",
                    "Begin: Signature",
                    "Apply: TransactionId",
                ],
                methods: &[],
            },
            C {
                system: "archibald-app/session/worker",
                name: "WorkerReply",
                description: "Réponse du fil de la base.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["timing: Timing", "loaded: Snapshot"],
                methods: &[],
            },
            C {
                system: "archibald-app/session/worker",
                name: "Timing",
                description: "Durée d'une requête, pour repérer les lenteurs.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &["queued_ms: u64", "run_ms: u64"],
                methods: &[],
            },
            C {
                system: "archibald-app/session/backend",
                name: "Backend",
                description: "Opérations dont le fil de la base a besoin.",
                attrs_closed: false,
                methods_closed: false,
                attrs: &[],
                methods: &[
                    "load(&mut self) -> Result<Snapshot, DbFailure>",
                    "commit(&mut self, changes: &ChangeSet) -> Result<Revision, DbFailure>",
                    "failure(&self) -> DbFailure",
                ],
            },
            C {
                system: "archibald-app/session/backend",
                name: "Connector",
                description: "Ouvre une base à l'emplacement donné.",
                attrs_closed: true,
                methods_closed: true,
                attrs: &[],
                methods: &["connect(&self, location: &Location) -> Result<Backend, DbFailure>"],
            },
            C {
                system: "archibald-app/session/backend",
                name: "DbFailure",
                description: "Échec de la base, avec sa nature.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["kind: FailureKind", "message: String"],
                methods: &[],
            },
            C {
                system: "archibald-app/session/backend",
                name: "FailureKind",
                description: "Nature de l'échec.",
                attrs_closed: false,
                methods_closed: true,
                attrs: &["Stale", "Conflict", "Unreachable", "Corrupt"],
                methods: &[],
            },
        ],
    )
}

fn layout(b: &mut Builder) -> Res<()> {
    b.arrange(
        "",
        &[
            &["archibald-app", "archibald-cli", "archibald-mcp"],
            &["archibald-canvas", "archibald-export", "archibald-store"],
            &["archibald-i18n", "archibald-core"],
        ],
    )?;
    b.arrange(
        "archibald-core",
        &[
            &["workspace", "merge", "diagnostics"],
            &["transaction"],
            &["command", "project"],
            &["change"],
            &["model"],
        ],
    )?;
    b.arrange(
        "archibald-core/model",
        &[
            &["System", "MetadataField", "Dependency"],
            &["Position", "Class"],
            &["Attribute", "Method"],
            &["Parameter", "TypeSpec"],
        ],
    )?;
    b.arrange("archibald-core/command", &[&["Command"], &["CommandError"]])?;
    b.arrange("archibald-core/change", &[&["ChangeSet"], &["Change"]])?;
    b.arrange("archibald-core/project", &[&["Project"]])?;
    b.arrange("archibald-core/workspace", &[&["Workspace"]])?;
    b.arrange(
        "archibald-core/diagnostics",
        &[&["Diagnostic"], &["Severity", "DiagnosticKind"]],
    )?;
    b.arrange(
        "archibald-core/merge",
        &[
            &["Merge", "engine"],
            &["Conflict", "Resolution", "fields"],
            &["ConflictKind"],
        ],
    )?;
    b.arrange(
        "archibald-store",
        &[
            &["Store", "log"],
            &["Snapshot", "Commit", "repo"],
            &["Revision", "Location", "schema"],
            &["PostgresConfig", "StoreError", "sql"],
        ],
    )?;
    b.arrange(
        "archibald-store/log",
        &[
            &["TransactionSnapshot", "LoggedCommit", "Pulse"],
            &["Transaction"],
            &["Signature", "TransactionStatus"],
        ],
    )?;
    b.arrange("archibald-store/repo", &[&["Repository"]])?;
    b.arrange("archibald-store/schema", &[&["Migrations"]])?;
    b.arrange(
        "archibald-store/sql",
        &[&["Conn"], &["Dialect", "TxMode"], &["Value"]],
    )?;
    b.arrange("archibald-i18n", &[&["Lang"], &["locales"]])?;
    b.arrange(
        "archibald-export",
        &[
            &["Specs"],
            &["markdown", "json", "conflict"],
            &["changes"],
            &["view"],
        ],
    )?;
    b.arrange(
        "archibald-export/changes",
        &[&["ChangeLine"], &["ChangeAction", "FieldChange"]],
    )?;
    b.arrange("archibald-export/conflict", &[&["ConflictText"]])?;
    b.arrange(
        "archibald-canvas",
        &[
            &["interaction", "paint", "accessibility"],
            &["scene", "theme"],
            &["routing", "layout"],
            &["content"],
            &["CanvasEvent", "Selection"],
        ],
    )?;
    b.arrange("archibald-canvas/theme", &[&["Palette"]])?;
    b.arrange(
        "archibald-canvas/content",
        &[&["Content"], &["NodeContent", "EdgeContent"]],
    )?;
    b.arrange("archibald-canvas/layout", &[&["NodeLayout"], &["Measure"]])?;
    b.arrange(
        "archibald-canvas/routing",
        &[
            &["Router", "detour"],
            &["Link", "Route", "ports"],
            &["spacing"],
        ],
    )?;
    b.arrange("archibald-canvas/scene", &[&["Scene"]])?;
    b.arrange("archibald-canvas/paint", &[&["Pencil"], &["Highlight"]])?;
    b.arrange("archibald-canvas/interaction", &[&["Gesture"]])?;
    b.arrange("archibald-canvas/accessibility", &[&["Item"]])?;
    b.arrange(
        "archibald-cli",
        &[&["Common", "Failure"], &["history"], &["source"]],
    )?;
    b.arrange("archibald-cli/source", &[&["Opened"]])?;
    b.arrange("archibald-cli/history", &[&["TxCommand"]])?;
    b.arrange(
        "archibald-mcp",
        &[
            &["server"],
            &["session"],
            &["plan"],
            &["ops", "refs", "placement"],
        ],
    )?;
    b.arrange("archibald-mcp/server", &[&["Server"], &["Access"]])?;
    b.arrange("archibald-mcp/session", &[&["ToolSession"], &["ToolReply"]])?;
    b.arrange("archibald-mcp/plan", &[&["Plan"], &["Created"]])?;
    b.arrange("archibald-mcp/ops", &[&["Operation"], &["OpError"]])?;
    b.arrange("archibald-mcp/refs", &[&["Kind"]])?;
    b.arrange("archibald-mcp/placement", &[&["Placement"]])?;
    b.arrange(
        "archibald-app",
        &[
            &["screens"],
            &["inspector", "review"],
            &["draft", "action"],
            &["session"],
        ],
    )?;
    b.arrange("archibald-app/screens", &[&["Editor", "Home"]])?;
    b.arrange("archibald-app/inspector", &[&["Inspector"]])?;
    b.arrange("archibald-app/review", &[&["Review"]])?;
    b.arrange("archibald-app/draft", &[&["Drafts"], &["Draft"], &["Slot"]])?;
    b.arrange("archibald-app/action", &[&["Action"]])?;
    b.arrange(
        "archibald-app/session",
        &[&["Session"], &["SyncStatus", "worker"], &["backend"]],
    )?;
    b.arrange(
        "archibald-app/session/worker",
        &[&["Request", "WorkerReply"], &["Timing"]],
    )?;
    b.arrange(
        "archibald-app/session/backend",
        &[&["Backend", "Connector"], &["DbFailure"], &["FailureKind"]],
    )?;
    Ok(())
}
