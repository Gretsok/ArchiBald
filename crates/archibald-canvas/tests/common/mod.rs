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
                CanvasEvent::Rename(_)
                | CanvasEvent::OpenReferenceTarget(_)
                | CanvasEvent::ShowReferences(_) => {}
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
        .with_context_setup(theme::install)
        .renderer(gpu::renderer())
        .build_ui_state(|ui, host: &mut Host| host.ui(ui), host)
}

/// Assez tolérant pour l'anticrénelage d'une autre carte graphique, pas pour un trait déplacé.
pub fn snapshot_options() -> SnapshotOptions {
    SnapshotOptions::new().threshold(2.0).max_failed_pixels(400)
}
