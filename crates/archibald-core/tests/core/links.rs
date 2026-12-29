//! Interfaces et traits implémentés, éléments liés à une dépendance, usages qui l'expliquent.

use crate::fixture::*;
use archibald_core::*;

const AT: Position = Position::new(0.0, 0.0);

/// « Commandes » a la classe `Panier` ; « Paiement », l'interface `Payable`, avec une action.
struct World {
    f: Fixture,
    orders: SystemId,
    payment: SystemId,
    cart: ClassId,
    payable: ClassId,
    pay: SystemId,
}

fn world() -> World {
    let mut f = Fixture::new();
    let orders = f.system(f.root, "Commandes");
    let payment = f.system(f.root, "Paiement");
    let cart = f.class(orders, "Panier");
    let mut payable = Class::new(payment, "Payable", AT);
    payable.kind = ClassKind::Interface;
    let payable_id = payable.id;
    f.create(payable);
    let pay = action(&mut f, payment, "Payer");
    World {
        f,
        orders,
        payment,
        cart,
        payable: payable_id,
        pay,
    }
}

fn action(f: &mut Fixture, parent: SystemId, name: &str) -> SystemId {
    let mut system = System::new(Some(parent), name, AT);
    system.kind = SystemKind::Action;
    let id = system.id;
    f.create(system);
    id
}

impl World {
    fn implement(&mut self, types: Vec<TypeRef>) -> ChangeSet {
        let mut class = self.f.project().class(self.cart).unwrap().clone();
        class.implements = types;
        self.f.update(class)
    }

    fn implemented(&self) -> &[TypeRef] {
        &self.f.project().class(self.cart).unwrap().implements
    }

    fn dependency(&self) -> Option<&Dependency> {
        (self.f.project().dependencies()).find(|d| (d.from, d.to) == (self.orders, self.payment))
    }

    fn link(&mut self, elements: Vec<EntityId>) {
        if self.dependency().is_none() {
            self.f.dependency(self.orders, self.payment);
        }
        let mut dependency = self.dependency().unwrap().clone();
        dependency.linked = elements;
        self.f.update(dependency);
    }
}

// --- Interfaces et traits ---

#[test]
fn implementing_an_interface_creates_the_missing_dependency_in_one_step() {
    let mut w = world();
    w.implement(vec![TypeRef::Class(w.payable)]);
    assert!(w.dependency().is_some());
    let implementing = w.f.project().implementations_of(w.payable);
    assert_eq!(implementing.map(|c| c.id).collect::<Vec<_>>(), [w.cart]);
    w.f.ws.undo();
    assert!(w.dependency().is_none() && w.implemented().is_empty());
}

#[test]
fn a_deleted_interface_leaves_its_name() {
    let mut w = world();
    let elsewhere = TypeRef::External("Serializable".into());
    w.implement(vec![TypeRef::Class(w.payable), elsewhere.clone()]);
    let before = w.f.project().clone();
    w.f.delete(EntityId::Class(w.payable));
    let name = TypeRef::External("Payable".into());
    assert_eq!(w.implemented(), [name, elsewhere]);
    assert!(w.f.project().is_valid());
    w.f.ws.undo();
    assert_eq!(*w.f.project(), before);
}

#[test]
fn the_same_interface_is_kept_once_and_never_itself() {
    let mut w = world();
    let payable = TypeRef::Class(w.payable);
    w.implement(vec![payable.clone(), payable.clone()]);
    assert_eq!(w.implemented(), [payable]);
    let mut class = w.f.project().class(w.cart).unwrap().clone();
    class.implements = vec![TypeRef::Class(w.cart)];
    let itself = Command::Update(class.clone().into());
    w.f.fails(itself, CommandError::SelfImplementation);
    // Même par une autre.
    let mut between = Class::new(w.payment, "Réglable", AT);
    between.implements = vec![TypeRef::Class(w.cart)];
    let mut payable = w.f.project().class(w.payable).unwrap().clone();
    payable.implements = vec![TypeRef::Class(between.id)];
    w.f.create(between);
    let around = Command::Update(payable.into());
    w.f.fails(around, CommandError::SelfImplementation);
    let missing = ClassId::new();
    class.implements = vec![TypeRef::Class(missing)];
    let absent = Command::Update(class.into());
    w.f.fails(absent, CommandError::NotFound(EntityId::Class(missing)));
}

#[test]
fn moving_a_class_brings_the_dependency_its_interface_needs() {
    let mut w = world();
    w.implement(vec![TypeRef::Class(w.payable)]);
    let shipping = w.f.system(w.f.root, "Expédition");
    w.f.move_class(w.cart, shipping);
    let project = w.f.project();
    assert!((project.dependencies()).any(|d| (d.from, d.to) == (shipping, w.payment)));
}

#[test]
fn an_implementation_is_kept_once_and_names_something() {
    let mut w = world();
    let payable = TypeRef::Class(w.payable);
    w.implement(vec![TypeRef::Unspecified, payable.clone(), payable.clone()]);
    assert_eq!(w.implemented(), [payable]);
}

#[test]
fn copies_implement_the_copied_interface_even_when_it_comes_later() {
    let mut w = world();
    w.implement(vec![TypeRef::Class(w.payable)]);
    let nodes = [NodeId::System(w.orders), NodeId::System(w.payment)];
    let pasted = Fragment::copy(w.f.project(), &nodes);
    let pasted = pasted.paste(w.f.project(), w.f.root, AT).unwrap();
    w.f.run(pasted.command);
    let project = w.f.project();
    let originals = [w.cart, w.payable];
    let copies: Vec<_> = (project.classes())
        .filter(|c| !originals.contains(&c.id))
        .collect();
    assert_eq!(copies.len(), 2);
    let named = |name: &str| *copies.iter().find(|c| c.name == name).unwrap();
    let copied_interface = TypeRef::Class(named("Payable").id);
    assert_eq!(named("Panier").implements, [copied_interface]);
}

// --- Éléments liés ---

#[test]
fn a_dependency_forgets_the_linked_elements_that_are_deleted() {
    let mut w = world();
    let total = w.f.attribute(w.cart, "total", TypeRef::Unspecified);
    let linked = [EntityId::System(w.pay), EntityId::Attribute(total)];
    w.link(vec![linked[0], linked[1], linked[0]]);
    assert_eq!(w.dependency().unwrap().linked, linked);
    let before = w.f.project().clone();
    w.f.run(Command::Delete(linked.to_vec()));
    assert!(w.dependency().unwrap().linked.is_empty());
    assert!(w.f.project().is_valid());
    w.f.ws.undo();
    assert_eq!(*w.f.project(), before);
    // Avec son conteneur aussi.
    w.f.delete(EntityId::Class(w.cart));
    assert_eq!(w.dependency().unwrap().linked, linked[..1]);
}

#[test]
fn only_nodes_attributes_and_methods_can_be_linked() {
    let mut w = world();
    let id = w.f.dependency(w.orders, w.payment);
    let with = |w: &World, element| {
        let mut dependency = w.f.project().dependency(id).unwrap().clone();
        dependency.linked = vec![element];
        Command::Update(dependency.into())
    };
    let class = with(&w, EntityId::Class(w.cart));
    w.f.fails(class, CommandError::NotLinkable);
    let missing = EntityId::System(SystemId::new());
    let absent = with(&w, missing);
    w.f.fails(absent, CommandError::NotFound(missing));
}

#[test]
fn copied_dependencies_are_linked_to_the_copies() {
    let mut w = world();
    let total = w.f.attribute(w.cart, "total", TypeRef::Unspecified);
    w.link(vec![EntityId::System(w.pay), EntityId::Attribute(total)]);
    let copied = Fragment::copy(w.f.project(), &[NodeId::System(w.orders)]);
    let pasted = copied.paste(w.f.project(), w.f.root, AT).unwrap();
    w.f.run(pasted.command);
    let project = w.f.project();
    let copy = (project.dependencies()).find(|d| d.from != w.orders);
    let copy = copy.expect("la dépendance copiée");
    let new_total = (project.attributes()).find(|a| a.id != total).unwrap().id;
    // « Payer » n'est pas copié : c'est toujours le même.
    let expected = [EntityId::System(w.pay), EntityId::Attribute(new_total)];
    assert_eq!(copy.linked, expected);
}

// --- Usages déduits ---

#[test]
fn the_uses_behind_a_dependency_come_from_everything_inside_both_ends() {
    let mut w = world();
    let p = w.payable;
    // La première, sans quoi les types en créeraient de plus précises.
    w.f.dependency(w.orders, w.payment);
    let billing = w.f.system(w.orders, "Facturation");
    let invoice = w.f.class(billing, "Facture");
    let list = TypeRef::List(Box::new(TypeRef::Class(p)));
    let lines = w.f.attribute(invoice, "lignes", list);
    let send = w.f.method(invoice, "envoyer");
    w.f.parameter(send, "à", TypeRef::Class(p));
    w.f.returns(send, TypeRef::Class(p));
    w.implement(vec![TypeRef::Class(p)]);
    let place = action(&mut w.f, w.orders, "Passer");
    let input = io_value(place, IoDirection::Input, "moyen", TypeRef::Class(p));
    w.f.create(input);
    w.f.dependency(place, w.pay);
    let mut reference = System::new(Some(billing), "Payer", AT);
    reference.kind = SystemKind::Reference;
    reference.target = Some(w.pay);
    let reference_id = reference.id;
    w.f.create(reference);
    // Hors des deux bouts : sans rapport.
    let elsewhere = w.f.system(w.f.root, "Ailleurs");
    let other = w.f.class(elsewhere, "Autre");
    w.f.attribute(other, "x", TypeRef::Class(p));
    w.f.dependency(elsewhere, w.pay);

    let project = w.f.project();
    let uses = project.uses_behind(w.dependency().unwrap());
    let expect = |by, of| Use { by, of };
    let (class, pay) = (EntityId::Class(p), EntityId::System(w.pay));
    let mut expected = vec![
        expect(EntityId::Attribute(lines), class),
        // Un paramètre et un retour de la même méthode ne comptent qu'une fois.
        expect(EntityId::Method(send), class),
        expect(EntityId::Class(w.cart), class),
        expect(EntityId::System(place), class),
        expect(EntityId::System(place), pay),
        expect(EntityId::System(reference_id), pay),
    ];
    expected.sort();
    assert_eq!(uses, expected);
}
