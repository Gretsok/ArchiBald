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
