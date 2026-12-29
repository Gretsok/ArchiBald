//! Projet de démonstration : une boutique en ligne.

use archibald_core::{
    Attribute, AttributeId, Class, ClassId, Command, Dependency, DependencyId, Entity,
    MetadataContent, MetadataField, MetadataFieldId, MetadataKind, MetadataOption,
    MetadataOptionId, MetadataScope, MetadataValue, Method, MethodId, Parameter, ParameterId,
    Passing, Position, Project, ReturnValue, System, SystemId, TypeRef, TypeSpec, Workspace,
};

pub struct Builder(pub Workspace);

impl Builder {
    pub fn create(&mut self, entity: impl Into<Entity>) {
        self.0.execute(Command::Create(entity.into())).unwrap();
    }

    pub fn system(&mut self, parent: SystemId, name: &str, text: &str, x: f32, y: f32) -> SystemId {
        let mut system = System::new(Some(parent), name, Position::new(x, y));
        system.description = text.into();
        let id = system.id;
        self.create(system);
        id
    }

    pub fn link(&mut self, from: SystemId, to: SystemId, description: &str) {
        self.create(Dependency {
            id: DependencyId::new(),
            from,
            to,
            description: description.into(),
            linked: Vec::new(),
        });
    }

    pub fn class(&mut self, system: SystemId, name: &str, text: &str, x: f32, y: f32) -> ClassId {
        let mut class = Class::new(system, name, Position::new(x, y));
        class.description = text.into();
        let id = class.id;
        self.create(class);
        id
    }

    pub fn attribute(&mut self, class: ClassId, name: &str, spec: TypeSpec, text: &str) {
        let order = self.0.project().attributes_of(class).len() as i32;
        self.create(Attribute {
            id: AttributeId::new(),
            class,
            name: name.into(),
            description: text.into(),
            spec,
            order,
            comment: String::new(),
        });
    }

    pub fn method(&mut self, class: ClassId, name: &str, text: &str) -> MethodId {
        let order = self.0.project().methods_of(class).len() as i32;
        let id = MethodId::new();
        self.create(Method {
            id,
            class,
            name: name.into(),
            description: text.into(),
            order,
            comment: String::new(),
        });
        id
    }

    pub fn parameter(&mut self, method: MethodId, name: &str, spec: TypeSpec) {
        let order = self.0.project().parameters_of(method).len() as i32;
        self.create(Parameter {
            id: ParameterId::new(),
            method,
            name: name.into(),
            description: String::new(),
            spec,
            order,
            comment: String::new(),
        });
    }

    pub fn returns(&mut self, method: MethodId, spec: TypeSpec) {
        let value = Entity::ReturnValue(ReturnValue {
            method,
            description: String::new(),
            spec,
            comment: String::new(),
        });
        // Selon les versions, la valeur de retour existe dès la création de la méthode.
        let exists = self.0.project().return_value(method).is_some();
        let command = if exists {
            Command::Update(value)
        } else {
            Command::Create(value)
        };
        self.0.execute(command).unwrap();
    }
}

pub fn external(name: &str) -> TypeSpec {
    TypeSpec {
        ty: TypeRef::External(name.into()),
        passing: Passing::Unspecified,
    }
}

pub fn of_class(class: ClassId, passing: Passing) -> TypeSpec {
    TypeSpec {
        ty: TypeRef::Class(class),
        passing,
    }
}

pub fn shop() -> Project {
    let mut b = Builder(Workspace::new(Project::new("Boutique en ligne")));
    let root = b.0.project().root();
    let catalog = b.system(
        root,
        "Catalogue",
        "Décrit les produits vendus et permet de les trouver.",
        0.0,
        0.0,
    );
    let orders = b.system(
        root,
        "Commandes",
        "Suit une commande, du panier validé jusqu'à la livraison.",
        360.0,
        0.0,
    );
    let payment = b.system(
        root,
        "Paiement",
        "Encaisse et rembourse par l'intermédiaire d'un prestataire.",
        720.0,
        0.0,
    );
    let customers = b.system(
        root,
        "Clients",
        "Comptes, adresses et consentements.",
        360.0,
        260.0,
    );
    let notify = b.system(
        root,
        "Notifications",
        "Prévient le client aux étapes importantes.",
        720.0,
        260.0,
    );
    let search = b.system(catalog, "Recherche", "Index et filtres.", 0.0, 0.0);
    let stock = b.system(catalog, "Stock", "Quantités disponibles.", 320.0, 0.0);
    b.link(search, stock, "Masquer les produits épuisés");
    b.link(orders, catalog, "Lire le prix et réserver le stock");
    b.link(orders, payment, "Encaisser la commande validée");
    b.link(orders, customers, "Retrouver l'adresse de livraison");
    b.link(orders, notify, "");

    let field = MetadataFieldId::new();
    let options: Vec<_> = ["Essentielle", "Importante", "Secondaire"]
        .map(|label| MetadataOption {
            id: MetadataOptionId::new(),
            label: label.into(),
        })
        .into();
    let first = options[0].id;
    b.create(MetadataField {
        id: field,
        owner: root,
        name: "Criticité".into(),
        description: "Conséquence d'une panne de ce système.".into(),
        kind: MetadataKind::Enumeration(options),
        scope: MetadataScope::Descendants,
        required: true,
        order: 0,
    });
    let team = MetadataFieldId::new();
    b.create(MetadataField {
        id: team,
        owner: root,
        name: "Équipe".into(),
        description: String::new(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Descendants,
        required: false,
        order: 1,
    });
    b.create(Entity::MetadataValue(MetadataValue {
        system: orders,
        field,
        content: MetadataContent::Option(first),
    }));
    b.create(Entity::MetadataValue(MetadataValue {
        system: orders,
        field: team,
        content: MetadataContent::Text("Vente".into()),
    }));
    // Propre à Commandes : ne se transmet pas à son contenu.
    let contact = MetadataFieldId::new();
    b.create(MetadataField {
        id: contact,
        owner: orders,
        name: "Contact".into(),
        description: "Qui répond des questions sur ce système.".into(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Own,
        required: false,
        order: 0,
    });
    b.create(Entity::MetadataValue(MetadataValue {
        system: orders,
        field: contact,
        content: MetadataContent::Text("Camille".into()),
    }));

    let customer = b.class(customers, "Client", "Une personne qui achète.", 0.0, 0.0);
    b.attribute(customer, "email", external("String"), "");
    let product = b.class(catalog, "Produit", "Un article en vente.", 0.0, 260.0);
    b.attribute(product, "reference", external("String"), "");
    b.attribute(product, "prix", external("Decimal"), "Hors taxes.");

    let line = b.class(
        orders,
        "LigneCommande",
        "Un produit et sa quantité.",
        380.0,
        0.0,
    );
    b.attribute(line, "produit", of_class(product, Passing::Reference), "");
    b.attribute(line, "quantite", external("u32"), "");
    let order = b.class(
        orders,
        "Commande",
        "Une commande passée par un client. Son montant est figé à la validation.",
        0.0,
        0.0,
    );
    b.attribute(
        order,
        "client",
        of_class(customer, Passing::Reference),
        "Le client qui a passé la commande.",
    );
    b.attribute(order, "lignes", of_class(line, Passing::Copy), "");
    b.attribute(order, "total", external("Decimal"), "Taxes comprises.");
    b.attribute(order, "passee_le", TypeSpec::default(), "");
    let validate = b.method(order, "valider", "Fige le montant et réserve le stock.");
    b.returns(validate, external("Result<(), ErreurCommande>"));
    let add = b.method(order, "ajouter", "");
    b.parameter(add, "produit", of_class(product, Passing::Reference));
    b.parameter(add, "quantite", external("u32"));
    b.0.project().clone()
}
