//! Projet d'exemple et petite application hôte pour les tests du graphe.
#![allow(dead_code)]

mod gpu;

use archibald_canvas::{
    CanvasEvent, CanvasInput, CanvasState, ChangeMark, WheelMode,
    theme::{self, Palette},
};
use archibald_core::*;
use archibald_i18n::Lang;
use egui::Theme;
use egui_kittest::{Harness, SnapshotOptions};
use std::collections::{HashMap, HashSet};

/// Boutique en ligne : six systèmes, trois classes, des dépendances plus profondes que le graphe.
pub struct Shop {
    pub entities: Vec<Entity>,
    pub root: SystemId,
}

impl Shop {
    pub fn empty(name: &str) -> Self {
        let root = System::new(None, name, Position::default());
        Self {
            root: root.id,
            entities: vec![root.into()],
        }
    }

    pub fn system(&mut self, parent: SystemId, name: &str, text: &str, at: (f32, f32)) -> SystemId {
        let mut s = System::new(Some(parent), name, Position::new(at.0, at.1));
        s.description = text.into();
        let id = s.id;
        self.entities.push(s.into());
        id
    }

    pub fn strict(&mut self, system: SystemId) {
        for e in &mut self.entities {
            if let Entity::System(s) = e
                && s.id == system
            {
                s.strict_dependencies = true;
            }
        }
    }

    pub fn link(&mut self, from: SystemId, to: SystemId, text: &str) -> DependencyId {
        let id = DependencyId::new();
        let dependency = Dependency {
            id,
            from,
            to,
            description: text.into(),
            linked: Vec::new(),
        };
        self.entities.push(dependency.into());
        id
    }

    pub fn class(&mut self, system: SystemId, name: &str, at: (f32, f32), closed: bool) -> ClassId {
        let mut c = Class::new(system, name, Position::new(at.0, at.1));
        c.attributes_exhaustive = closed;
        let id = c.id;
        self.entities.push(c.into());
        id
    }

    pub fn attribute(&mut self, class: ClassId, name: &str, ty: TypeRef, passing: Passing) {
        let order = self.entities.len() as i32;
        self.entities.push(
            Attribute {
                id: AttributeId::new(),
                class,
                name: name.into(),
                description: String::new(),
                spec: TypeSpec { ty, passing },
                order,
                comment: String::new(),
            }
            .into(),
        );
    }

    pub fn method(&mut self, class: ClassId, name: &str, params: &[(&str, TypeRef)], ret: TypeRef) {
        let order = self.entities.len() as i32;
        let method = MethodId::new();
        self.entities.push(
            Method {
                id: method,
                class,
                name: name.into(),
                description: String::new(),
                order,
                comment: String::new(),
            }
            .into(),
        );
        for (i, (name, ty)) in params.iter().enumerate() {
            self.entities.push(
                Parameter {
                    id: ParameterId::new(),
                    method,
                    name: (*name).into(),
                    description: String::new(),
                    spec: TypeSpec {
                        ty: ty.clone(),
                        passing: Passing::Reference,
                    },
                    order: i as i32,
                    comment: String::new(),
                }
                .into(),
            );
        }
        if ret != TypeRef::Unspecified {
            self.entities.push(
                ReturnValue {
                    method,
                    description: String::new(),
                    spec: TypeSpec {
                        ty: ret,
                        passing: Passing::Unspecified,
                    },
                    comment: String::new(),
                }
                .into(),
            );
        }
    }

    pub fn project(self) -> Project {
        Project::from_entities(self.entities).expect("exactly one root")
    }

    fn system_mut(&mut self, id: SystemId) -> &mut System {
        let found = self.entities.iter_mut().find_map(|e| match e {
            Entity::System(s) if s.id == id => Some(s),
            _ => None,
        });
        found.expect("système connu")
    }

    pub fn kind(
        &mut self,
        parent: SystemId,
        kind: SystemKind,
        name: &str,
        at: (f32, f32),
    ) -> SystemId {
        let id = self.system(parent, name, "", at);
        self.system_mut(id).kind = kind;
        id
    }

    pub fn edit(&mut self, id: SystemId, change: impl FnOnce(&mut System)) {
        change(self.system_mut(id));
    }

    pub fn reference(&mut self, parent: SystemId, target: SystemId, at: (f32, f32)) -> SystemId {
        let id = self.kind(parent, SystemKind::Reference, "", at);
        self.system_mut(id).target = Some(target);
        id
    }

    pub fn class_kind(&mut self, class: ClassId, kind: ClassKind, comment: &str) {
        for e in &mut self.entities {
            if let Entity::Class(c) = e
                && c.id == class
            {
                c.kind = kind;
                c.comment = comment.into();
            }
        }
    }

    pub fn implements(&mut self, class: ClassId, types: Vec<TypeRef>) {
        for e in &mut self.entities {
            if let Entity::Class(c) = e
                && c.id == class
            {
                c.implements.clone_from(&types);
            }
        }
    }

    pub fn io(&mut self, owner: SystemId, direction: IoDirection, name: &str, ty: TypeRef) {
        let order = self.entities.len() as i32;
        self.entities.push(
            IoValue {
                id: IoValueId::new(),
                owner,
                direction,
                name: name.into(),
                description: String::new(),
                comment: String::new(),
                spec: TypeSpec {
                    ty,
                    passing: Passing::Unspecified,
                },
                order,
            }
            .into(),
        );
    }
}

fn link(target: &str) -> ContextLink {
    ContextLink {
        id: ContextLinkId::new(),
        kind: LinkKind::Url,
        target: target.into(),
        label: String::new(),
    }
}

pub struct GalleryIds {
    pub root: SystemId,
    pub application: SystemId,
    pub orders: SystemId,
    pub bank: SystemId,
    pub action: SystemId,
    pub task: SystemId,
    pub endpoint: SystemId,
    pub reference: SystemId,
    pub accounting: SystemId,
    pub back_office: SystemId,
}

pub struct ExitIds {
    pub root: SystemId,
    pub action: SystemId,
    pub call: SystemId,
    pub file: SystemId,
    pub message: SystemId,
    pub notification: SystemId,
}

/// Une entrée, une action et les quatre genres de sortie, dans l'ordre où le flux se lit.
pub fn exits() -> (Project, ExitIds) {
    let mut s = Shop::empty("Boutique");
    let root = s.root;
    let endpoint = s.kind(
        root,
        SystemKind::HttpEndpoint,
        "Passer une commande",
        (0.0, 240.0),
    );
    s.edit(endpoint, |e| {
        e.http_method = HttpMethod::Post;
        e.route = "/commandes".into();
    });
    let action = s.kind(root, SystemKind::Action, "Encaisser", (360.0, 232.0));
    s.edit(action, |a| {
        a.description = "Débite puis envoie la facture.".into();
        a.input = "la commande".into();
        a.output = "le reçu".into();
    });
    let call = s.kind(root, SystemKind::HttpCall, "Débiter la carte", (720.0, 0.0));
    s.edit(call, |c| {
        c.http_method = HttpMethod::Post;
        c.route = "https://api.stripe.com/charges".into();
        c.output = "Payé, ou refusé.".into();
    });
    let file = s.kind(root, SystemKind::File, "Écrire la facture", (720.0, 200.0));
    s.edit(file, |f| {
        f.destination = "comptabilite/factures/{annee}/{mois}/facture-{numero}.pdf".into();
        f.comment = "Gardées dix ans.".into();
        f.links = vec![link("https://exemple.fr/factures")];
    });
    let message = s.kind(
        root,
        SystemKind::Message,
        "Annoncer le paiement",
        (720.0, 408.0),
    );
    s.edit(message, |m| m.destination = "commandes.payees".into());
    let notification = s.kind(root, SystemKind::Notification, "Confirmer", (720.0, 560.0));
    s.edit(notification, |n| n.input = "Numéro et montant.".into());
    let worker = s.kind(root, SystemKind::Application, "Expédition", (0.0, 432.0));
    let labels = s.system(worker, "Étiquettes", "", (0.0, 0.0));
    s.kind(worker, SystemKind::Task, "Relever", (0.0, 0.0));
    s.kind(worker, SystemKind::Message, "Annoncer", (0.0, 0.0));
    s.kind(labels, SystemKind::File, "Imprimer", (0.0, 0.0));
    let payment = s.class(root, "Paiement", (1120.0, 0.0), true);
    s.attribute(payment, "montant", external("u64"), Passing::Unspecified);
    s.io(
        call,
        IoDirection::Input,
        "paiement",
        TypeRef::Class(payment),
    );
    s.io(
        message,
        IoDirection::Input,
        "commande",
        external("Commande"),
    );

    s.link(endpoint, action, "");
    s.link(action, call, "débite");
    s.link(action, file, "");
    s.link(action, message, "");
    s.link(action, notification, "");
    let ids = ExitIds {
        root,
        action,
        call,
        file,
        message,
        notification,
    };
    (s.project(), ids)
}

/// Tous les genres de nœuds dans un même graphe : la planche des captures.
pub fn gallery() -> (Project, GalleryIds) {
    let mut s = Shop::empty("Boutique");
    let root = s.root;
    let application = s.kind(
        root,
        SystemKind::Application,
        "Serveur boutique",
        (0.0, 0.0),
    );
    s.edit(application, |a| {
        a.description = "Tout ce qui tourne côté serveur.".into()
    });
    let api = s.system(application, "API", "", (0.0, 0.0));
    s.kind(api, SystemKind::HttpEndpoint, "Lister", (0.0, 0.0));
    s.kind(api, SystemKind::HttpEndpoint, "Détailler", (0.0, 0.0));
    s.kind(application, SystemKind::Task, "Réindexer", (0.0, 0.0));
    s.system(application, "Catalogue", "", (0.0, 0.0));

    let orders = s.system(
        root,
        "Commandes",
        "Transforme un panier en commande.",
        (380.0, 0.0),
    );
    for name in ["Valider le panier", "Annuler", "Rembourser", "Exporter"] {
        s.kind(orders, SystemKind::Action, name, (0.0, 0.0));
    }
    s.edit(orders, |o| {
        o.comment = "Les remboursements passent par la banque.".into();
        o.links = vec![
            link("https://exemple.fr/commandes"),
            link("docs/commandes.md"),
        ];
    });

    let bank = s.kind(root, SystemKind::External, "Banque", (760.0, 0.0));
    s.edit(bank, |b| b.description = "Encaisse les cartes.".into());
    s.kind(bank, SystemKind::Action, "Payer", (0.0, 0.0));
    s.edit(bank, |b| b.links = vec![link("https://banque.exemple/api")]);

    let back_office = s.system(root, "Back-office", "", (1140.0, 0.0));
    let finances = s.system(back_office, "Finances", "", (0.0, 0.0));
    let accounting = s.system(finances, "Comptabilité", "", (0.0, 0.0));

    let action = s.kind(root, SystemKind::Action, "Calculer les frais", (0.0, 320.0));
    s.edit(action, |a| {
        a.input = "l'adresse de livraison".into();
        a.output = "le montant des frais, en centimes".into();
    });
    let task = s.kind(root, SystemKind::Task, "Nettoyage nocturne", (380.0, 320.0));
    s.edit(task, |t| {
        t.schedule = "chaque nuit à 3 h".into();
        t.recurrence = "toutes les 24 h".into();
    });
    let endpoint = s.kind(
        root,
        SystemKind::HttpEndpoint,
        "Passer une commande",
        (760.0, 320.0),
    );
    s.edit(endpoint, |e| {
        e.http_method = HttpMethod::Post;
        e.route = "/commandes".into();
    });
    let reference = s.reference(root, accounting, (1140.0, 320.0));

    let cart = s.class(root, "Panier", (0.0, 600.0), false);
    let line = s.class(root, "Ligne", (380.0, 600.0), true);
    let status = s.class(root, "Statut", (760.0, 600.0), true);
    s.class_kind(line, ClassKind::Struct, "");
    s.class_kind(status, ClassKind::Enumeration, "Ordre du cycle de vie.");
    let list = TypeRef::List(Box::new(TypeRef::Class(line)));
    s.attribute(cart, "lignes", list, Passing::Unspecified);
    s.attribute(cart, "statut", TypeRef::Class(status), Passing::Unspecified);
    s.method(cart, "total", &[], external("Montant"));
    s.attribute(line, "produit", external("String"), Passing::Unspecified);
    s.attribute(line, "quantite", external("u32"), Passing::Copy);
    s.attribute(
        status,
        "Ouverte",
        TypeRef::Unspecified,
        Passing::Unspecified,
    );
    s.attribute(status, "Expédiée", external("Colis"), Passing::Unspecified);
    s.attribute(status, "Annulée", external("String"), Passing::Unspecified);
    for e in &mut s.entities {
        if let Entity::Attribute(a) = e
            && a.name == "lignes"
        {
            a.comment = "Dans l'ordre d'ajout.".into();
        }
    }
    s.io(action, IoDirection::Input, "panier", TypeRef::Class(cart));

    s.link(orders, accounting, "déclare les ventes");
    s.link(endpoint, orders, "crée la commande");
    s.link(action, bank, "");
    s.link(task, orders, "purge les paniers");

    let ids = GalleryIds {
        root,
        application,
        orders,
        bank,
        action,
        task,
        endpoint,
        reference,
        accounting,
        back_office,
    };
    (s.project(), ids)
}

/// Une interface, un trait, et ce qui les implémente : de près, de loin et depuis un autre système.
pub fn contracts() -> Project {
    let mut s = Shop::empty("Boutique");
    let root = s.root;
    let payable = s.class(root, "Payable", (0.0, 0.0), false);
    s.class_kind(payable, ClassKind::Interface, "");
    s.method(payable, "montant", &[], external("Montant"));
    s.method(
        payable,
        "payer",
        &[("moyen", external("Carte"))],
        external("Reçu"),
    );
    let dated = s.class(root, "Daté", (0.0, 260.0), true);
    s.class_kind(dated, ClassKind::Trait, "");
    s.attribute(dated, "date", external("Instant"), Passing::Unspecified);
    s.method(dated, "âge", &[], external("Durée"));
    let order = s.class(root, "Commande", (460.0, 60.0), false);
    s.attribute(order, "lignes", external("Ligne"), Passing::Unspecified);
    let invoice = s.class(root, "Facture", (460.0, 360.0), true);
    s.class_kind(invoice, ClassKind::Struct, "");
    s.attribute(
        invoice,
        "commande",
        TypeRef::Class(order),
        Passing::Unspecified,
    );
    s.implements(dated, vec![external("Clone")]);
    s.implements(order, vec![TypeRef::Class(payable), TypeRef::Class(dated)]);
    s.implements(invoice, vec![TypeRef::Class(dated), external("Display")]);
    s.project()
}

fn external(name: &str) -> TypeRef {
    TypeRef::External(name.into())
}

pub struct ShopIds {
    pub root: SystemId,
    pub catalogue: SystemId,
    pub orders: SystemId,
    pub payment: SystemId,
    pub stock: SystemId,
    pub delivery: SystemId,
    pub accounts: SystemId,
    pub order: ClassId,
    pub flagged: HashSet<EntityId>,
}

pub fn shop() -> (Project, ShopIds) {
    let mut s = Shop::empty("Boutique");
    let root = s.root;
    let catalogue = s.system(
        root,
        "Catalogue",
        "Présente les produits, leurs prix et leurs variantes.",
        (0.0, 0.0),
    );
    let orders = s.system(
        root,
        "Commandes",
        "Transforme un panier en commande et suit son avancement jusqu'à la livraison.",
        (440.0, 0.0),
    );
    let payment = s.system(
        root,
        "Paiement",
        "Encaisse et rembourse, sans jamais garder de numéro de carte.",
        (880.0, 0.0),
    );
    let stock = s.system(
        root,
        "Stock",
        "Réserve et libère les quantités.",
        (0.0, 280.0),
    );
    let delivery = s.system(
        root,
        "Livraison",
        "Choisit un transporteur et suit les colis.",
        (880.0, 280.0),
    );
    let accounts = s.system(root, "Comptes clients", "", (0.0, 520.0));
    s.strict(payment);

    let field = |name: &str, order| MetadataField {
        id: MetadataFieldId::new(),
        owner: root,
        name: name.into(),
        description: String::new(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Descendants,
        required: false,
        order,
    };
    let (tech, team) = (field("Langage", 0), field("Équipe", 1));
    for (system, field, text) in [
        (orders, &tech, "Rust"),
        (orders, &team, "Achats"),
        (payment, &tech, "Rust"),
        (stock, &team, "Entrepôt"),
    ] {
        s.entities.push(
            MetadataValue {
                system,
                field: field.id,
                content: MetadataContent::Text(text.into()),
            }
            .into(),
        );
    }
    s.entities.extend([tech.into(), team.into()]);

    s.link(orders, payment, "encaisse la commande");
    s.link(orders, stock, "réserve les articles");
    s.link(orders, catalogue, "lit les prix");
    s.link(orders, delivery, "");
    s.link(catalogue, stock, "");

    let cart = s.system(orders, "Panier", "", (0.0, 0.0));
    let tracking = s.system(orders, "Suivi", "", (300.0, 0.0));
    let carrier = s.system(delivery, "Transporteurs", "", (0.0, 0.0));
    let profiles = s.system(accounts, "Profils", "", (0.0, 0.0));
    s.link(tracking, carrier, "");
    s.link(cart, profiles, "");
    s.link(tracking, profiles, "");

    let order = s.class(root, "Commande", (400.0, 336.0), true);
    let line = s.class(root, "LigneDeCommande", (416.0, 680.0), true);
    let status = s.class(root, "Statut", (880.0, 520.0), false);
    let client = s.class(profiles, "Client", (0.0, 0.0), false);
    let unspecified = Passing::Unspecified;
    s.attribute(order, "numero", external("u64"), Passing::Copy);
    s.attribute(order, "client", TypeRef::Class(client), Passing::Reference);
    s.attribute(order, "lignes", TypeRef::Class(line), unspecified);
    s.attribute(order, "statut", TypeRef::Class(status), unspecified);
    s.method(order, "total", &[], external("Montant"));
    s.method(
        order,
        "ajouter",
        &[
            ("ligne", TypeRef::Class(line)),
            ("quantite", external("u32")),
        ],
        TypeRef::Unspecified,
    );
    s.attribute(line, "produit", external("Reference"), unspecified);
    s.attribute(line, "quantite", external("u32"), Passing::Copy);
    s.method(line, "sous_total", &[], external("Montant"));
    s.method(status, "suivant", &[], TypeRef::Class(status));

    let flagged = HashSet::from([EntityId::System(accounts)]);
    let ids = ShopIds {
        root,
        catalogue,
        orders,
        payment,
        stock,
        delivery,
        accounts,
        order,
        flagged,
    };
    (s.project(), ids)
}

/// Application minimale.
pub struct Host {
    pub project: Project,
    pub graph: SystemId,
    pub canvas: CanvasState,
    pub flagged: HashSet<EntityId>,
    pub marks: HashMap<EntityId, ChangeMark>,
    pub lang: Lang,
    pub events: Vec<CanvasEvent>,
    /// Montre un champ de texte au-dessus et un bouton en dessous du graphe.
    pub neighbours: bool,
    pub typed: String,
    /// Animations décoratives : fausses par défaut, pour des captures stables.
    pub motion: bool,
    pub effects: archibald_canvas::EffectsIntensity,
    pub wheel: WheelMode,
}

impl Host {
    pub fn new(project: Project) -> Self {
        Self {
            graph: project.root(),
            project,
            canvas: CanvasState::default(),
            flagged: HashSet::new(),
            marks: HashMap::new(),
            lang: Lang::Fr,
            events: Vec::new(),
            neighbours: false,
            typed: String::new(),
            motion: false,
            effects: archibald_canvas::EffectsIntensity::default(),
            wheel: WheelMode::Auto,
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        if self.neighbours {
            egui::Panel::top("top").show(ui, |ui| {
                ui.text_edit_singleline(&mut self.typed)
                    .accessible_name("Champ");
            });
            egui::Panel::bottom("bottom").show(ui, |ui| ui.button("Après"));
        }
        let palette = Palette::of(ui.ctx());
        let input = CanvasInput {
            project: &self.project,
            graph: self.graph,
            palette,
            lang: self.lang,
            flagged: &self.flagged,
            marks: &self.marks,
            motion: self.motion,
            effects: self.effects,
            wheel: self.wheel,
        };
        let events = self.canvas.show(ui, &input);
        for event in &events {
            match event {
                CanvasEvent::Execute(command) => execute(&mut self.project, command),
                CanvasEvent::OpenSystem(id) => self.graph = *id,
                CanvasEvent::OpenParent => {
                    if let Some(parent) = self.project.system(self.graph).and_then(|s| s.parent) {
                        self.graph = parent;
                    }
                }
                CanvasEvent::OpenReferenceTarget(reference) => {
                    // Comme l'application : le graphe du parent de la cible.
                    let target = self.project.reference_target_or_self(*reference);
                    let parent = self.project.system(target).and_then(|s| s.parent);
                    if let Some(parent) = parent {
                        self.graph = parent;
                    }
                }
                CanvasEvent::Rename(_)
                | CanvasEvent::ShowReferences(_)
                | CanvasEvent::NewReference(_) => {}
            }
        }
        self.events.extend(events);
    }

    pub fn take(&mut self) -> Vec<CanvasEvent> {
        std::mem::take(&mut self.events)
    }
}

/// Comme l'application : le graphe ne doit émettre que des commandes acceptées.
fn execute(project: &mut Project, command: &Command) {
    let mut workspace = Workspace::new(project.clone());
    if let Err(error) = workspace.execute(command.clone()) {
        panic!("commande refusée : {error} : {command:?}");
    }
    *project = workspace.project().clone();
}

pub type TestApp = Harness<'static, Host>;

pub fn harness(host: Host, size: (f32, f32), theme: Theme) -> TestApp {
    harness_at(host, size, theme, 1.0)
}

/// Comme [`harness`], à une densité d'écran donnée : 2 pour regarder les détails de près.
pub fn harness_at(host: Host, size: (f32, f32), theme: Theme, pixels_per_point: f32) -> TestApp {
    Harness::builder()
        .with_size(egui::vec2(size.0, size.1))
        .with_theme(theme)
        .with_pixels_per_point(pixels_per_point)
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(theme::install_theme)
        .renderer(gpu::renderer())
        .build_ui_state(|ui, host: &mut Host| host.ui(ui), host)
}

/// Assez tolérant pour l'anticrénelage d'une autre carte graphique, pas pour un trait déplacé.
pub fn snapshot_options() -> SnapshotOptions {
    SnapshotOptions::new().threshold(2.0).max_failed_pixels(400)
}
