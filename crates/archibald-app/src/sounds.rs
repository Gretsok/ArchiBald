//! Quel son pour quel geste. L'interface ne joue rien elle-même : l'éditeur note ce qui vient de
//! se passer dans une [`Ear`], qui n'en retient qu'un son par image, le plus parlant.
//!
//! S'entendent les gestes de l'utilisateur et, un peu plus bas, ce que la lecture en direct rejoue
//! sous ses yeux. Le reste de ce qui vient d'ailleurs (IA, autre poste) et la frappe de texte
//! restent silencieux.

use archibald_canvas::{Feel, Felt};
use archibald_core::{Change, ChangeSet, Entity, Position, Step, StepKind, SystemId, SystemKind};
use archibald_sound::{Cue, Sound};

/// Atteindre une cible s'entend un peu mieux que franchir un cran.
const AIMED: f32 = 1.5;
/// Une sélection qui suit de si près un autre son n'en est que la conséquence : un bloc créé est
/// aussitôt sélectionné. En secondes.
const HUSH: f64 = 0.15;
/// Une touche tenue enfoncée ne répète pas son refus.
const REFUSED_AGAIN: f64 = 0.2;

/// Le son d'un geste du graphe.
pub fn of_feel(felt: Felt) -> Sound {
    let sound = |cue| Sound::new(cue).at(felt.pan);
    match felt.feel {
        Feel::Selected => sound(Cue::Select),
        Feel::Lifted => sound(Cue::Lift),
        Feel::Crossed { degree } => Sound {
            degree,
            ..sound(Cue::Tick)
        },
        Feel::Dropped => sound(Cue::Drop),
        Feel::Aimed => Sound {
            gain: AIMED,
            ..sound(Cue::Tick)
        },
    }
}

/// Le son d'une commande de l'utilisateur, d'après ce qu'elle a changé : un seul, le plus parlant.
/// Déplacer dans le même graphe n'en a pas, le geste l'a déjà fait entendre ; modifier un texte ou
/// un champ non plus.
pub fn of_changes(changes: &ChangeSet) -> Option<Cue> {
    let changes = &changes.0;
    // D'abord : changer de système peut aussi supprimer des liens devenus impossibles.
    if changes.iter().any(changes_place) {
        return Some(Cue::Drop);
    }
    if changes.iter().any(is_deletion) {
        return Some(Cue::Delete);
    }
    // Un parent est créé avant ses enfants : le premier est celui qu'on a voulu créer.
    let node = changes.iter().filter_map(created).find_map(|e| match e {
        Entity::System(system) => Some(of_kind(system.kind)),
        Entity::Class(_) => Some(Cue::Create),
        _ => None,
    });
    let linked = || {
        let mut created = changes.iter().filter_map(created);
        created.any(|e| matches!(e, Entity::Dependency(_)))
    };
    node.or_else(|| linked().then_some(Cue::Link))
}

/// Ce qui se rejoue accompagne le regard, sans couvrir les gestes de l'utilisateur.
const REPLAYED: f32 = 0.6;
/// Un rangement passe à peine.
const TIDIED: f32 = 0.35;

/// Le son d'une étape rejouée : celui du geste équivalent, moins fort.
pub fn of_step(step: &Step) -> Option<Sound> {
    let (cue, gain) = match step.kind {
        StepKind::Moved => (Cue::Drop, TIDIED),
        _ => (of_changes(&step.changes)?, REPLAYED),
    };
    Some(Sound {
        gain,
        ..Sound::new(cue)
    })
}

/// Tout ce qui se rejouait est en place.
pub fn of_result() -> Sound {
    Sound {
        gain: REPLAYED,
        ..Sound::new(Cue::Done)
    }
}

/// Où se passe ce changement dans ce graphe, d'après le premier nœud créé ou supprimé.
pub fn place_of(changes: &ChangeSet, graph: SystemId) -> Option<Position> {
    let node = |change: &Change| {
        let entity = match (&change.before, &change.after) {
            (None, Some(entity)) | (Some(entity), None) => entity,
            _ => return None,
        };
        match entity {
            Entity::System(e) if e.parent == Some(graph) => Some(e.position),
            Entity::Class(e) if e.system == graph => Some(e.position),
            _ => None,
        }
    };
    changes.0.iter().find_map(node)
}

fn created(change: &Change) -> Option<&Entity> {
    change.after.as_ref().filter(|_| change.before.is_none())
}

fn of_kind(kind: SystemKind) -> Cue {
    match kind {
        SystemKind::Action => Cue::CreateAction,
        _ if kind.is_entry_point() => Cue::CreateEntry,
        _ if kind.is_exit_point() => Cue::CreateExit,
        _ => Cue::Create,
    }
}

fn changes_place(change: &Change) -> bool {
    match (&change.before, &change.after) {
        (Some(Entity::System(from)), Some(Entity::System(to))) => from.parent != to.parent,
        (Some(Entity::Class(from)), Some(Entity::Class(to))) => from.system != to.system,
        _ => false,
    }
}

/// Une valeur ou un type de retour effacés viennent d'un champ qu'on vide : ce n'est que du texte.
fn is_deletion(change: &Change) -> bool {
    let field = |e: &Entity| matches!(e, Entity::MetadataValue(_) | Entity::ReturnValue(_));
    change.after.is_none() && change.before.as_ref().is_some_and(|e| !field(e))
}

/// Ce qui l'emporte quand plusieurs sons naissent du même geste.
fn weight(cue: Cue) -> u8 {
    match cue {
        Cue::Tick => 0,
        Cue::Select => 1,
        Cue::Lift => 2,
        Cue::Enter | Cue::Leave => 3,
        Cue::Create
        | Cue::CreateAction
        | Cue::CreateEntry
        | Cue::CreateExit
        | Cue::Link
        | Cue::Delete => 4,
        Cue::Undo | Cue::Redo => 5,
        Cue::Drop => 6,
        Cue::Done => 7,
        // Un geste refusé ne doit pas sonner comme s'il avait réussi.
        Cue::Refuse => 8,
    }
}

/// Retient le son de l'image en cours.
#[derive(Default)]
pub struct Ear {
    heard: Option<Sound>,
    /// Dernier son rendu, et quand.
    last: Option<(Cue, f64)>,
}

impl Ear {
    pub fn hear(&mut self, sound: Sound) {
        let louder = |heard: Sound| weight(sound.cue) > weight(heard.cue);
        if self.heard.is_none_or(louder) {
            self.heard = Some(sound);
        }
    }

    /// Le son à jouer pour l'image qui se termine, à l'instant `now` (en secondes).
    pub fn take(&mut self, now: f64) -> Option<Sound> {
        let sound = self.heard.take()?;
        let echo = self.last.is_some_and(|(last, at)| {
            let since = now - at;
            match sound.cue {
                Cue::Select => weight(last) > weight(Cue::Lift) && since < HUSH,
                Cue::Refuse => last == Cue::Refuse && since < REFUSED_AGAIN,
                _ => false,
            }
        });
        // Un refus répété repousse l'attente : silence tant que la touche reste enfoncée.
        if !echo || sound.cue == Cue::Refuse {
            self.last = Some((sound.cue, now));
        }
        (!echo).then_some(sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{
        Attribute, AttributeId, Class, Command, Dependency, DependencyId, EntityId, NodeId,
        Position, Project, System, SystemId, TypeSpec, Workspace,
    };

    /// Racine, deux systèmes reliés, et une classe dans le premier.
    struct Fixture {
        workspace: Workspace,
        a: SystemId,
        b: SystemId,
        class: Class,
        link: DependencyId,
    }

    fn fixture() -> Fixture {
        let mut workspace = Workspace::new(Project::new("P"));
        let root = workspace.project().root();
        let a = System::new(Some(root), "A", Position::default());
        let b = System::new(Some(root), "B", Position::default());
        let class = Class::new(a.id, "C", Position::default());
        let link = Dependency {
            id: DependencyId::new(),
            from: a.id,
            to: b.id,
            description: String::new(),
        };
        let fixture = (a.id, b.id, class.clone(), link.id);
        for entity in [
            Entity::from(a),
            Entity::from(b),
            Entity::from(class),
            Entity::from(link),
        ] {
            workspace.execute(Command::Create(entity)).unwrap();
        }
        let (a, b, class, link) = fixture;
        Fixture {
            workspace,
            a,
            b,
            class,
            link,
        }
    }

    impl Fixture {
        fn cue(&mut self, command: Command) -> Option<Cue> {
            of_changes(&self.workspace.execute(command).unwrap())
        }
    }

    #[test]
    fn each_gesture_has_its_sound_at_its_place() {
        let of = |feel| of_feel(Felt { feel, pan: -0.5 });
        assert_eq!(of(Feel::Selected), Sound::new(Cue::Select).at(-0.5));
        assert_eq!(of(Feel::Lifted), Sound::new(Cue::Lift).at(-0.5));
        assert_eq!(of(Feel::Dropped), Sound::new(Cue::Drop).at(-0.5));
        let crossed = of(Feel::Crossed { degree: 3 });
        assert_eq!((crossed.cue, crossed.degree), (Cue::Tick, 3));
        let aimed = of(Feel::Aimed);
        assert_eq!((aimed.cue, aimed.pan), (Cue::Tick, -0.5));
        assert!(aimed.gain > crossed.gain);
    }

    #[test]
    fn a_new_node_sounds_like_its_kind() {
        let mut f = fixture();
        for (kind, cue) in [
            (SystemKind::Standard, Cue::Create),
            (SystemKind::Application, Cue::Create),
            (SystemKind::External, Cue::Create),
            (SystemKind::Action, Cue::CreateAction),
            (SystemKind::Task, Cue::CreateEntry),
            (SystemKind::HttpEndpoint, Cue::CreateEntry),
            (SystemKind::HttpCall, Cue::CreateExit),
            (SystemKind::File, Cue::CreateExit),
            (SystemKind::Message, Cue::CreateExit),
            (SystemKind::Notification, Cue::CreateExit),
        ] {
            let mut system = System::new(Some(f.a), "N", Position::default());
            system.kind = kind;
            assert_eq!(f.cue(Command::Create(system.into())), Some(cue), "{kind:?}");
        }
        let class = Class::new(f.b, "D", Position::default());
        assert_eq!(f.cue(Command::Create(class.into())), Some(Cue::Create));
    }

    #[test]
    fn several_changes_make_one_sound() {
        let mut f = fixture();
        let root = f.workspace.project().root();
        let task = {
            let mut task = System::new(Some(root), "T", Position::default());
            task.kind = SystemKind::Task;
            task
        };
        let link = Dependency {
            id: DependencyId::new(),
            from: task.id,
            to: f.b,
            description: String::new(),
        };
        let batch = Command::Batch(vec![
            Command::Create(task.into()),
            Command::Create(link.into()),
        ]);
        assert_eq!(f.cue(batch), Some(Cue::CreateEntry));
        // Supprimer un système emporte sa classe et sa dépendance.
        let delete = Command::Delete(vec![EntityId::System(f.a)]);
        assert_eq!(f.cue(delete), Some(Cue::Delete));
    }

    #[test]
    fn links_are_heard_when_made_and_when_removed() {
        let mut f = fixture();
        let delete = Command::Delete(vec![EntityId::Dependency(f.link)]);
        assert_eq!(f.cue(delete), Some(Cue::Delete));
        let link = Dependency {
            id: DependencyId::new(),
            from: f.b,
            to: f.a,
            description: String::new(),
        };
        assert_eq!(f.cue(Command::Create(link.into())), Some(Cue::Link));
    }

    #[test]
    fn moving_is_silent_except_into_another_system() {
        let mut f = fixture();
        let node = NodeId::System(f.b);
        let nudge = Command::MoveNodes(vec![(node, Position::new(40.0, 0.0))]);
        assert_eq!(f.cue(nudge), None);
        // La dépendance de A vers B n'a plus lieu d'être, mais on n'a rien supprimé soi-même.
        let into = archibald_canvas::move_into(f.workspace.project(), &[node], f.a);
        assert_eq!(f.cue(into), Some(Cue::Drop));
    }

    #[test]
    fn text_and_fields_are_silent() {
        let mut f = fixture();
        f.class.name = "Client".into();
        let renamed = f.class.clone();
        assert_eq!(f.cue(Command::Update(renamed.into())), None);
        let attribute = Attribute {
            id: AttributeId::new(),
            class: f.class.id,
            name: "nom".into(),
            description: String::new(),
            spec: TypeSpec::default(),
            order: 0,
            comment: String::new(),
        };
        assert_eq!(f.cue(Command::Create(attribute.into())), None);
        assert_eq!(of_changes(&ChangeSet::default()), None);
    }

    #[test]
    fn a_replayed_step_sounds_like_the_gesture_only_softer() {
        let f = fixture();
        let after = f.workspace.project();
        let mut before = Workspace::new(after.clone());
        let mut moved = before.clone();
        before
            .execute(Command::Delete(vec![EntityId::Dependency(f.link)]))
            .unwrap();
        let steps = archibald_core::story(before.project(), after);
        let sound = of_step(&steps[0]).unwrap();
        assert_eq!(sound.cue, Cue::Link);
        assert!(sound.gain < Sound::new(Cue::Link).gain);
        let nudge = vec![(NodeId::System(f.b), Position::new(40.0, 0.0))];
        moved.execute(Command::MoveNodes(nudge)).unwrap();
        let steps = archibald_core::story(after, moved.project());
        let tidied = of_step(&steps[0]).unwrap();
        assert_eq!(tidied.cue, Cue::Drop);
        assert!(tidied.gain < sound.gain);
    }

    fn heard(ear: &mut Ear, now: f64, cues: &[Cue]) -> Option<Cue> {
        for cue in cues {
            ear.hear(Sound::new(*cue));
        }
        ear.take(now).map(|s| s.cue)
    }

    #[test]
    fn one_gesture_makes_one_sound() {
        let ear = &mut Ear::default();
        let drop = [Cue::Tick, Cue::Drop, Cue::Delete];
        assert_eq!(heard(ear, 0.0, &drop), Some(Cue::Drop));
        assert_eq!(heard(ear, 0.0, &[]), None, "played once");
        let create = [Cue::Create, Cue::Select];
        assert_eq!(heard(ear, 1.0, &create), Some(Cue::Create));
        assert_eq!(heard(ear, 1.02, &[Cue::Select]), None, "its consequence");
        assert_eq!(heard(ear, 1.5, &[Cue::Select]), Some(Cue::Select));
        assert_eq!(heard(ear, 1.52, &[Cue::Lift]), Some(Cue::Lift));
        assert_eq!(heard(ear, 1.54, &[Cue::Tick]), Some(Cue::Tick));
        let refused = [Cue::Drop, Cue::Refuse];
        assert_eq!(heard(ear, 2.0, &refused), Some(Cue::Refuse));
    }

    #[test]
    fn a_held_key_is_refused_once() {
        let ear = &mut Ear::default();
        assert_eq!(heard(ear, 0.0, &[Cue::Refuse]), Some(Cue::Refuse));
        for i in 1..20 {
            assert_eq!(heard(ear, f64::from(i) * 0.03, &[Cue::Refuse]), None);
        }
        assert_eq!(heard(ear, 1.0, &[Cue::Refuse]), Some(Cue::Refuse));
    }
}
