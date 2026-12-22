//! Projet de démonstration « normal » : l'architecture d'ArchiBald lui-même (`architecture.txt`),
//! avec un historique, des transactions de chaque état et un conflit.

use crate::builder::{Builder, DemoResult, metadata_option};
use crate::outline;
use archibald_core::{Command, EntityId, MetadataKind, NodeId, Position, Resolutions, merge};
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

/// Écrit le travail accumulé comme un commit de la version principale.
fn commit(store: &mut Store, builder: &mut Builder, message: &str) -> DemoResult<()> {
    store.commit_signed(None, &builder.take_changes(), &human(message))?;
    Ok(())
}

/// Une transaction ouverte, et de quoi y travailler.
struct Draft {
    id: TransactionId,
    builder: Builder,
    commit_count: i64,
}

impl Draft {
    fn begin(store: &mut Store, main: &Builder, signature: &Signature) -> DemoResult<Self> {
        let snapshot = store.begin_transaction(signature)?;
        Ok(Self {
            id: snapshot.transaction.id,
            builder: Builder::resume(snapshot.project, main.names().clone()),
            commit_count: 0,
        })
    }

    fn commit(&mut self, store: &mut Store, signature: &Signature) -> DemoResult<()> {
        let changes = self.builder.take_changes();
        let transaction =
            store.commit_to_transaction(self.id, self.commit_count, &changes, signature)?;
        self.commit_count = transaction.commits;
        Ok(())
    }
}

pub fn create(path: &Path) -> DemoResult<()> {
    let mut main = Builder::new("ArchiBald");
    let (mut store, _) = Store::create(&Location::Sqlite(path.into()), main.project())?;
    for (message, lines) in outline::commits(include_str!("architecture.txt")) {
        outline::build(&mut main, &lines)?;
        commit(&mut store, &mut main, message)?;
    }

    apply_export_documentation(&mut store, &main)?;
    main = Builder::resume(store.read_project()?.project, main.names().clone());
    discard_crate_renaming(&mut store, &main)?;
    leave_new_layer_open(&mut store, &main)?;
    submit_sync_module(&mut store, &main)?;

    // La version principale avance sur le même champ, après la proposition : un conflit.
    main.update_system("archibald-store/repo", |s| {
        s.description =
            "Lit et écrit les entités en base ; verrouille la révision avant chaque écriture."
                .into();
    })?;
    commit(&mut store, &mut main, "Préciser le rôle du dépôt")?;
    main.create_member(
        "Store",
        "pulse(&mut self) -> Pulse // Les deux compteurs, en une requête",
    )?;
    commit(
        &mut store,
        &mut main,
        "Store::pulse pour surveiller la base",
    )?;
    main.update_system("archibald-mcp", |s| s.strict_dependencies = true)?;
    commit(&mut store, &mut main, "archibald-mcp devient strict")
}

/// Une transaction de l'IA, appliquée sans conflit.
fn apply_export_documentation(store: &mut Store, main: &Builder) -> DemoResult<()> {
    let mut draft = Draft::begin(store, main, &ai("Documenter les formats d'export"))?;
    draft.builder.update_system("archibald-export/markdown", |s| {
        s.description = "Rend les specs en Markdown compact : ce qui est imposé est séparé de ce qui est laissé libre.".into();
    })?;
    draft.builder.update_system("archibald-export/json", |s| {
        s.description =
            "Rend les mêmes specs en JSON stable, imbriqué et indépendant de la langue.".into();
    })?;
    draft.commit(store, &ai("Préciser les deux formats"))?;
    draft.builder.create_member(
        "Specs",
        "JSON_FORMAT_VERSION: u32 // Incrémenté à tout changement incompatible",
    )?;
    draft.commit(store, &ai("Exposer la version du format JSON"))?;
    store.submit_transaction(draft.id)?;

    let changes = store.read_transaction(draft.id)?.changes;
    let current = store.read_project()?;
    let merged = merge(&current.project, &changes, &Resolutions::new())
        .map_err(|conflicts| format!("{} conflit(s) inattendu(s)", conflicts.len()))?;
    store.apply_transaction(
        draft.id,
        draft.commit_count,
        current.revision,
        &merged,
        &human(""),
    )?;
    Ok(())
}

/// Un essai abandonné.
fn discard_crate_renaming(store: &mut Store, main: &Builder) -> DemoResult<()> {
    let title = ai("Essai : renommer archibald-i18n en archibald-locales");
    let mut draft = Draft::begin(store, main, &title)?;
    draft.builder.update_system("archibald-i18n", |s| {
        s.name = "archibald-locales".into();
    })?;
    draft.commit(store, &ai("Renommer le crate"))?;
    store.discard_transaction(draft.id)?;
    Ok(())
}

/// Une transaction de l'utilisateur, encore ouverte.
fn leave_new_layer_open(store: &mut Store, main: &Builder) -> DemoResult<()> {
    let mut draft = Draft::begin(store, main, &human("Ajouter la couche Infrastructure"))?;
    let mut field = draft.builder.field("Couche")?.clone();
    if let MetadataKind::Enumeration(options) = &mut field.kind {
        options.push(metadata_option("Infrastructure"));
    }
    draft.builder.execute(Command::Update(field.into()))?;
    draft.commit(store, &human("Nouvelle option de couche"))
}

/// La proposition de l'IA qui entrera en conflit.
fn submit_sync_module(store: &mut Store, main: &Builder) -> DemoResult<()> {
    let title = ai("Ajouter le suivi de synchronisation du dépôt");
    let mut draft = Draft::begin(store, main, &title)?;
    create_sync_module(&mut draft.builder)?;
    draft.commit(store, &ai("Créer le module sync"))?;
    draft.builder.update_system("archibald-store/repo", |s| {
        s.description = "Traduit chaque ChangeSet en requêtes SQL et relit le projet, sans jamais décider de la révision.".into();
    })?;
    draft.builder.update_class("Revision", |c| {
        c.description =
            "Position dans la suite des écritures ; sert à détecter une version locale périmée."
                .into();
    })?;
    draft.commit(store, &ai("Préciser le dépôt et la révision"))?;
    let failure = draft.builder.class_id("Failure")?;
    draft
        .builder
        .execute(Command::Delete(vec![EntityId::Class(failure)]))?;
    draft.commit(store, &ai("Retirer Failure, doublon de StoreError"))?;
    store.submit_transaction(draft.id)?;
    Ok(())
}

fn create_sync_module(builder: &mut Builder) -> DemoResult<()> {
    let system = builder.create_system(
        "archibald-store/sync",
        "Surveille la révision en base et prévient l'application quand sa version locale est périmée.",
        false,
    )?;
    outline::build(
        builder,
        &[
            "[archibald-store]",
            "sync -> log // Lit les compteurs de révision et de transactions.",
            "[archibald-store/sync]",
            "class SyncMonitor // Interroge la base à intervalle régulier, sans jamais charger le projet.",
            "    last: Pulse // Dernier état connu",
            "    interval_ms: u64 // Délai entre deux lectures",
            "    poll(&mut self) -> Pulse // Renvoie l'état courant et retient le précédent",
        ],
    )?;
    let class = builder.class_id("SyncMonitor")?;
    let at = builder.free_position_below("archibald-store")?;
    builder.execute(Command::MoveNodes(vec![(NodeId::System(system), at)]))?;
    let beside = Position::new(at.x + 368.0, at.y);
    builder.execute(Command::MoveNodes(vec![(NodeId::Class(class), beside)]))
}
