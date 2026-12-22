//! Trois projets réalistes et différents : un service web, un jeu, une bibliothèque.

use crate::build::*;
use archibald_core::*;

pub struct Web {
    pub project: Project,
    pub orders: SystemId,
    pub pricing: SystemId,
}

/// Service web : système strict, métadonnées héritées, type d'un autre système, type sans
/// dépendance déclarée, cycle.
pub fn web() -> Web {
    let mut b = Build::new(
        "Librairie en ligne",
        "API HTTP d'une librairie : catalogue, commandes, paiement.",
    );
    let root = b.root;
    let stack = b.field(
        root,
        "Langage",
        "Langage d'implémentation",
        &["Rust", "Go"],
        true,
    );
    let sla = b.field(root, "Latence max", "Au 99e centile", &[], false);
    let catalog = b.system(root, "Catalogue", "Expose les livres et leur stock.");
    let orders = b.system(
        root,
        "Commandes",
        "Crée et suit les commandes.\n\nUne commande payée ne change plus.",
    );
    let pricing = b.system(
        orders,
        "Tarification",
        "Calcule le total, remises comprises.",
    );
    let billing = b.system(root, "Paiement", "Encaisse par carte via Stripe.");
    let mail = b.system(root, "Notifications", "");
    b.strict(orders);
    b.value(catalog, &stack, "Rust");
    b.value(orders, &stack, "Rust");
    b.value(orders, &sla, "200 ms");
    b.value(billing, &stack, "Go");
    b.depends(orders, catalog, "Vérifie le stock.");
    b.depends(orders, billing, "Lance l'encaissement.");
    b.depends(billing, orders, "Signale le paiement reçu.");
    b.depends(mail, orders, "");
    let book = b.class(catalog, "Livre", "", (false, false));
    b.attribute(
        book,
        "isbn",
        by(Passing::Copy, ext("String")),
        "ISBN-13, sans tirets.",
    );
    b.attribute(book, "prix", TypeSpec::default(), "");
    let order = b.class(orders, "Commande", "Agrégat racine.", (true, false));
    b.attribute(order, "livres", ext("Vec<Livre>"), "");
    b.attribute(order, "premier", by(Passing::Reference, own(book)), "");
    b.method(order, "payer", &[], None, "");
    let receipt = b.class(billing, "Reçu", "Preuve de paiement.", (true, true));
    b.attribute(receipt, "montant", ext("Decimal"), "");
    let total = b.class(pricing, "Total", "", (false, false));
    b.method(
        total,
        "calculer",
        &[
            ("commande", by(Passing::Reference, own(order))),
            ("remise", TypeSpec::default()),
        ],
        Some(ext("Decimal")),
        "",
    );
    // Type d'un système dont rien ne déclare la dépendance.
    b.attribute(receipt, "livre", own(book), "");
    Web {
        project: b.done(),
        orders,
        pricing,
    }
}

/// Jeu : hiérarchie plus profonde, homonymes, classes vides.
pub fn game() -> Project {
    let mut b = Build::new("Donjon", "Jeu de rôle au tour par tour.");
    let root = b.root;
    let sim = b.system(root, "Simulation", "Règles du jeu, sans affichage.");
    let combat = b.system(sim, "Combat", "Résout un tour de combat.");
    let ai = b.system(combat, "IA", "Choisit l'action des monstres.");
    let view = b.system(root, "Rendu", "Affiche la simulation.");
    b.strict(sim);
    b.depends(view, sim, "Lit l'état, ne le modifie jamais.");
    let creature = b.class(combat, "Créature", "", (false, true));
    b.attribute(creature, "pv", by(Passing::Copy, ext("i32")), "");
    b.method(
        creature,
        "subir",
        &[("dégâts", by(Passing::Copy, ext("i32")))],
        None,
        "Ne descend pas sous 0.",
    );
    b.class(ai, "Stratégie", "", (false, false));
    let sprite = b.class(view, "Sprite", "", (false, false));
    b.attribute(sprite, "modèle", by(Passing::Reference, own(creature)), "");
    b.done()
}

/// Bibliothèque : un seul système, tout dans les signatures.
pub fn library() -> Project {
    let mut b = Build::new("tinycsv", "Lecteur CSV sans allocation.");
    let root = b.root;
    let error = b.class(root, "Error", "", (true, true));
    b.attribute(
        error,
        "line",
        by(Passing::Copy, ext("usize")),
        "Commence à 1.",
    );
    let reader = b.class(root, "Reader", "Point d'entrée.", (false, true));
    b.method(
        reader,
        "new",
        &[("input", by(Passing::Reference, ext("str")))],
        Some(own(reader)),
        "",
    );
    b.method(
        reader,
        "next_row",
        &[],
        Some(ext("Option<Result<Row, Error>>")),
        "",
    );
    b.done()
}

pub struct Shop {
    pub project: Project,
    pub server: SystemId,
    pub orders: SystemId,
    pub accounting: SystemId,
    pub reference: SystemId,
    pub create: SystemId,
}

/// Boutique servie par une application : tous les genres de nœuds et de données, entrées et
/// sorties, collections, notes de l'auteur, liens de contexte, renvoi, système externe.
pub fn shop() -> Shop {
    let mut b = Build::new("Boutique", "Vente de livres en ligne.");
    let root = b.root;
    let server = b.node(
        root,
        SystemKind::Application,
        "Serveur",
        "Le binaire de la boutique.",
    );
    let wiki = b.link(LinkKind::Url, "https://wiki.example/serveur", "Wiki");
    let doc = b.link(LinkKind::LocalPath, "docs/serveur.md", "");
    b.edit(server, |s| {
        s.comment = "Déployé dans un seul conteneur.\nPas de file de messages.".into();
        s.links = vec![wiki, doc];
    });
    let orders = b.system(server, "Commandes", "Crée et suit les commandes.");
    let finance = b.system(root, "Finances", "");
    let accounting = b.system(finance, "Comptabilité", "Tient le grand livre.");
    let reference = b.reference(server, accounting);
    let stripe = b.node(
        root,
        SystemKind::External,
        "Stripe",
        "Prestataire de paiement par carte.",
    );
    let charge = b.node(stripe, SystemKind::Action, "Débiter", "Débite une carte.");
    b.io(
        charge,
        IoDirection::Input,
        "montant",
        by(Passing::Copy, ext("u64")),
        "En centimes.",
    );
    b.edit(charge, |s| s.output = "L'identifiant du paiement.".into());
    b.depends(orders, stripe, "Encaisse la commande.");

    let line = b.class(orders, "Ligne", "", (true, false));
    b.edit_class(line, |c| c.kind = ClassKind::Struct);
    b.attribute(line, "isbn", ext("String"), "");
    b.attribute(line, "quantité", by(Passing::Copy, ext("u32")), "");
    let status = b.class(orders, "Statut", "", (true, false));
    b.edit_class(status, |c| {
        c.kind = ClassKind::Enumeration;
        c.comment = "Ordre de vie d'une commande.".into();
    });
    b.attribute(status, "EnAttente", TypeSpec::default(), "");
    b.attribute(
        status,
        "Payée",
        ext("String"),
        "Porte l'identifiant du paiement.",
    );
    b.attribute(status, "Expédiée", TypeSpec::default(), "");
    let order = b.class(orders, "Commande", "Agrégat racine.", (false, false));
    b.attribute(order, "lignes", list(own(line)), "");
    b.attribute(order, "statut", own(status), "");
    b.comment("statut", "Ne revient jamais en arrière.");
    b.attribute(order, "remises", map(ext("String"), ext("u32")), "");

    let create = b.node(
        orders,
        SystemKind::HttpEndpoint,
        "Créer une commande",
        "Enregistre une commande à payer.",
    );
    b.edit(create, |s| {
        s.http_method = HttpMethod::Post;
        s.route = "/commandes".into();
        s.input = "Le panier validé du client.".into();
    });
    b.io(create, IoDirection::Input, "lignes", list(own(line)), "");
    b.io(create, IoDirection::Output, "commande", own(order), "");
    b.comment("commande", "Renvoyée avec son identifiant.");
    let remind = b.node(
        orders,
        SystemKind::Task,
        "Relancer les paniers",
        "Écrit aux clients qui n'ont pas payé.",
    );
    b.edit(remind, |s| {
        s.schedule = "Chaque nuit à 3 h".into();
        s.recurrence = "Toutes les 24 h".into();
        s.output = "Un courriel par panier abandonné.".into();
    });
    let check = b.node(
        orders,
        SystemKind::Action,
        "Valider",
        "Vérifie le stock avant paiement.",
    );
    b.io(
        check,
        IoDirection::Input,
        "quantités",
        map(ext("String"), ext("u32")),
        "Par ISBN.",
    );
    b.edit(check, |s| s.output = "Vrai si tout est disponible.".into());
    let tools = b.system(root, "Outils", "Utilitaires d'exploitation.");
    let health = b.node(
        tools,
        SystemKind::HttpEndpoint,
        "Santé",
        "Répond si le service vit.",
    );
    b.edit(health, |s| {
        s.http_method = HttpMethod::Get;
        s.route = "/sante".into();
    });
    Shop {
        project: b.done(),
        server,
        orders,
        accounting,
        reference,
        create,
    }
}

pub struct Exits {
    pub project: Project,
    pub server: SystemId,
    pub billing: SystemId,
    pub charge: SystemId,
    pub invoice: SystemId,
}

/// Tout ce qui sort d'une boutique : appel HTTP, fichiers, message, notification.
pub fn exits() -> Exits {
    let mut b = Build::new("Boutique", "Vente de livres en ligne.");
    let root = b.root;
    let server = b.node(root, SystemKind::Application, "Serveur", "");
    let billing = b.system(server, "Facturation", "Encaisse et facture.");
    let stripe = b.node(
        root,
        SystemKind::External,
        "Stripe",
        "Prestataire de paiement par carte.",
    );
    let receipt = b.class(billing, "Facture", "", (false, false));
    let charge = b.node(
        billing,
        SystemKind::HttpCall,
        "Débiter la carte",
        "Demande le paiement.",
    );
    b.edit(charge, |s| {
        s.http_method = HttpMethod::Post;
        s.route = "https://api.stripe.com/v1/charges".into();
        s.input = "Le montant et la carte.".into();
        s.output = "Le paiement, ou la raison du refus.".into();
    });
    b.io(
        charge,
        IoDirection::Input,
        "montant",
        by(Passing::Copy, ext("u64")),
        "En centimes.",
    );
    b.io(charge, IoDirection::Output, "paiement", ext("String"), "");
    b.depends(charge, stripe, "Encaisse.");
    let invoice = b.node(
        billing,
        SystemKind::File,
        "Facture",
        "Une page par commande.",
    );
    b.edit(invoice, |s| s.destination = "factures/{mois}.pdf".into());
    b.io(invoice, IoDirection::Input, "facture", own(receipt), "");
    let paid = b.node(billing, SystemKind::Message, "Commande payée", "");
    b.edit(paid, |s| {
        s.destination = "commandes.payees".into();
        s.input = "L'identifiant de la commande.".into();
    });
    let confirm = b.node(server, SystemKind::Notification, "Confirmation", "");
    b.edit(confirm, |s| s.destination = "e-mail au client".into());
    let tools = b.system(root, "Outils", "");
    b.node(tools, SystemKind::File, "Export des ventes", "");
    Exits {
        project: b.done(),
        server,
        billing,
        charge,
        invoice,
    }
}
