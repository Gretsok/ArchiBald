//! Ce qu'une IA ou un autre poste écrit dans le projet ouvert, sans passer par l'application.

use super::App;
use archibald_core::{
    Attribute, AttributeId, Change, ChangeSet, Class, Command, Dependency, DependencyId, EntityId,
    Position, Project, System, SystemId, TypeRef, TypeSpec, Workspace,
};
use archibald_store::{Location, Signature, Store, TransactionId};

pub fn store(app: &App) -> Store {
    let path = app.dir.path().join("Boutique.archibald");
    Store::open(&Location::Sqlite(path)).unwrap().0
}

pub fn system(project: &Project, name: &str) -> System {
    project.systems().find(|s| s.name == name).unwrap().clone()
}

pub fn rename(project: &Project, name: &str, new: &str) -> ChangeSet {
    let before = system(project, name);
    let after = System {
        name: new.into(),
        ..before.clone()
    };
    ChangeSet(vec![Change::updated(before, after)])
}

pub fn delete(project: &Project, name: &str) -> ChangeSet {
    let id = system(project, name).id;
    let mut workspace = Workspace::new(project.clone());
    let delete = Command::Delete(vec![EntityId::System(id)]);
    workspace.execute(delete).unwrap()
}

/// Change le projet principal, comme un autre poste.
pub fn edit_main(app: &App, edit: impl FnOnce(&Project) -> ChangeSet) {
    let mut store = store(app);
    let project = store.read_project().unwrap().project;
    let by = Signature {
        author: "Noé".into(),
        ..Signature::default()
    };
    store.commit_signed(None, &edit(&project), &by).unwrap();
}

fn returns(project: &Project) -> Vec<Command> {
    let root = project.root();
    let mut system_returns = System::new(Some(root), "Retours", Position::new(0.0, 260.0));
    system_returns.description = "Accepte un retour et déclenche le remboursement.".into();
    let returns: SystemId = system_returns.id;
    let class = Class::new(returns, "Retour", Position::default());
    let attribute = Attribute {
        id: AttributeId::new(),
        class: class.id,
        name: "motif".into(),
        description: String::new(),
        spec: TypeSpec {
            ty: TypeRef::External("String".into()),
            ..TypeSpec::default()
        },
        order: 0,
        comment: String::new(),
    };
    let link = Dependency {
        id: DependencyId::new(),
        from: returns,
        to: system(project, "Commandes").id,
        description: "Retrouver la commande d'origine".into(),
        linked: Vec::new(),
    };
    let mut payment = system(project, "Paiement");
    payment.name = "Paiement et remboursement".into();
    payment.description = "Encaisse, rembourse et garde la trace des deux.".into();
    vec![
        Command::Create(system_returns.into()),
        Command::Create(class.into()),
        Command::Create(attribute.into()),
        Command::Create(link.into()),
        Command::Update(payment.into()),
        Command::Delete(vec![EntityId::System(system(project, "Notifications").id)]),
    ]
}

/// Transaction de Claude : un système en plus, un modifié, un supprimé ; soumise à relecture.
pub fn submit_returns(app: &App) -> TransactionId {
    let mut store = store(app);
    let by = Signature {
        author: "Claude".into(),
        by_ai: true,
        message: "Ajouter les retours de produits".into(),
    };
    let snapshot = store.begin_transaction(&by).unwrap();
    let id = snapshot.transaction.id;
    let mut workspace = Workspace::new(snapshot.project);
    for (count, command) in (0..).zip(returns(&snapshot.base)) {
        let changes = workspace.execute(command).unwrap();
        store
            .commit_to_transaction(id, count, &changes, &by)
            .unwrap();
    }
    store.submit_transaction(id).unwrap();
    id
}
