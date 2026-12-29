//! Quel son pour quel geste. L'interface ne joue rien elle-même : l'éditeur note ce qui vient de
//! se passer dans une [`FrameSound`], qui n'en retient qu'un son par image, le plus parlant.
//!
//! S'entendent les gestes de l'utilisateur et, un peu plus bas, ce que la lecture en direct rejoue
//! sous ses yeux. Le reste de ce qui vient d'ailleurs (IA, autre poste) et la frappe de texte
//! restent silencieux.
//!
//! Toucher un bouton, une case ou un champ fait un petit clic, au-dessous de tout le reste.

use archibald_canvas::{GestureMoment, ReportedGesture};
use archibald_core::{
    Change, ChangeSet, Entity, NodeId, Position, Project, StoryStep, StoryStepKind, SystemId,
    SystemKind,
};
use archibald_sound::{BlockFamily, Cue, Sound};
use egui::{Role, output::OutputEvent};

/// Atteindre une cible s'entend un peu mieux que franchir un cran.
const AIMED_GAIN: f32 = 1.5;
/// Une sélection qui suit de si près un autre son n'en est que la conséquence : un bloc créé est
/// aussitôt sélectionné. En secondes.
const CONSEQUENCE_WINDOW: f64 = 0.15;
/// Une touche tenue enfoncée ne répète pas son refus.
const REPEATED_REFUSAL_WINDOW: f64 = 0.2;

/// Le son d'un geste du graphe, selon le bloc manipulé.
pub fn gesture_sound(felt: ReportedGesture, project: &Project) -> Sound {
    let family = match felt.node {
        Some(NodeId::System(id)) => project.system(id).map(|s| family_of(s.kind)),
        _ => None,
    };
    let family = family.unwrap_or_default();
    let sound = |cue| Sound::new(cue).with_pan(felt.pan).on(family);
    match felt.moment {
        GestureMoment::Selected => sound(Cue::Select),
        GestureMoment::Lifted => sound(Cue::Lift),
        GestureMoment::GridCellCrossed { degree } => Sound {
            degree,
            ..sound(Cue::Tick)
        },
        GestureMoment::Dropped => sound(Cue::Drop),
        GestureMoment::TargetReached => Sound {
            gain: AIMED_GAIN,
            ..sound(Cue::Tick)
        },
    }
}

/// Le petit son de ce qu'on vient de toucher, souris ou clavier. egui annonce ces clics pour les
/// lecteurs d'écran : tout élément nommé s'entend donc, sans rien avoir à déclarer.
pub fn touched_widget_cue(events: &[OutputEvent]) -> Option<Cue> {
    events.iter().find_map(|event| match event {
        OutputEvent::Clicked(info)
        | OutputEvent::DoubleClicked(info)
        | OutputEvent::TripleClicked(info) => Some(match info.role {
            _ if !info.enabled => return None,
            Role::CheckBox | Role::RadioButton => Cue::Toggle,
            Role::TextInput | Role::MultilineTextInput => Cue::Field,
            _ => Cue::Press,
        }),
        // La frappe, la sélection de texte et la tabulation restent silencieuses.
        _ => None,
    })
}

/// Un texte ou un réglage a changé : ni création, ni suppression, ni simple déplacement.
pub fn is_edit(changes: &ChangeSet) -> bool {
    changes
        .0
        .iter()
        .any(|change| match (&change.before, &change.after) {
            (Some(Entity::System(from)), Some(Entity::System(to))) => {
                let mut from = from.clone();
                from.position = to.position;
                from != *to
            }
            (Some(Entity::Class(from)), Some(Entity::Class(to))) => {
                let mut from = from.clone();
                from.position = to.position;
                from != *to
            }
            (Some(_), Some(_)) => true,
            (Some(e), None) | (None, Some(e)) => {
                matches!(e, Entity::MetadataValue(_) | Entity::ReturnValue(_))
            }
            (None, None) => false,
        })
}

/// Le son d'une commande de l'utilisateur, d'après ce qu'elle a changé : un seul, le plus parlant.
/// Déplacer dans le même graphe n'en a pas, le geste l'a déjà fait entendre ; modifier un texte ou
/// un champ non plus.
pub fn cue_for_changes(changes: &ChangeSet) -> Option<Cue> {
    let changes = &changes.0;
    // D'abord : changer de système peut aussi supprimer des liens devenus impossibles.
    if changes.iter().any(changes_parent) {
        return Some(Cue::Drop);
    }
    if changes.iter().any(is_deletion) {
        return Some(Cue::Delete);
    }
    // Un parent est créé avant ses enfants : le premier est celui qu'on a voulu créer.
    let node = changes
        .iter()
        .filter_map(created_entity)
        .find_map(|e| match e {
            Entity::System(system) => Some(creation_cue(system.kind)),
            Entity::Class(_) => Some(Cue::Create),
            _ => None,
        });
    let linked = || {
        let mut created = changes.iter().filter_map(created_entity);
        created.any(|e| matches!(e, Entity::Dependency(_)))
    };
    node.or_else(|| linked().then_some(Cue::Link))
}

/// Ce qui se rejoue accompagne le regard, sans couvrir les gestes de l'utilisateur.
const REPLAY_GAIN: f32 = 0.6;
/// Un rangement passe à peine.
const REPLAYED_MOVE_GAIN: f32 = 0.35;

/// Le son d'une étape rejouée : celui du geste équivalent, moins fort.
pub fn replayed_step_sound(step: &StoryStep) -> Option<Sound> {
    let (cue, gain) = match step.kind {
        StoryStepKind::Moved => (Cue::Drop, REPLAYED_MOVE_GAIN),
        _ => (cue_for_changes(&step.changes)?, REPLAY_GAIN),
    };
    Some(Sound {
        gain,
        ..Sound::new(cue).on(family_of_changes(&step.changes))
    })
}

/// Le genre du premier bloc touché.
pub fn family_of_changes(changes: &ChangeSet) -> BlockFamily {
    let kind = changes.0.iter().find_map(|change| {
        match change.after.as_ref().or(change.before.as_ref()) {
            Some(Entity::System(system)) => Some(system.kind),
            _ => None,
        }
    });
    kind.map(family_of).unwrap_or_default()
}

fn family_of(kind: SystemKind) -> BlockFamily {
    match kind {
        SystemKind::Action => BlockFamily::Action,
        _ if kind.is_entry_point() => BlockFamily::Entry,
        _ if kind.is_exit_point() => BlockFamily::Exit,
        _ => BlockFamily::Container,
    }
}

/// Tout ce qui se rejouait est en place.
pub fn replay_finished_sound() -> Sound {
    Sound {
        gain: REPLAY_GAIN,
        ..Sound::new(Cue::Done)
    }
}

/// Où se passe ce changement dans ce graphe, d'après le premier nœud créé ou supprimé.
pub fn position_of_changes(changes: &ChangeSet, graph: SystemId) -> Option<Position> {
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

fn created_entity(change: &Change) -> Option<&Entity> {
    change.after.as_ref().filter(|_| change.before.is_none())
}

fn creation_cue(kind: SystemKind) -> Cue {
    match family_of(kind) {
        BlockFamily::Container => Cue::Create,
        BlockFamily::Action => Cue::CreateAction,
        BlockFamily::Entry => Cue::CreateEntry,
        BlockFamily::Exit => Cue::CreateExit,
    }
}

fn changes_parent(change: &Change) -> bool {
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
fn priority(cue: Cue) -> u8 {
    match cue {
        Cue::Tick => 0,
        Cue::Press | Cue::Field => 1,
        Cue::Confirm => 2,
        Cue::Toggle => 3,
        Cue::Select => 4,
        Cue::Lift => 5,
        Cue::Enter | Cue::Leave => 6,
        Cue::Create
        | Cue::CreateAction
        | Cue::CreateEntry
        | Cue::CreateExit
        | Cue::Link
        | Cue::Delete => 7,
        Cue::Undo | Cue::Redo => 8,
        Cue::Drop => 9,
        Cue::Done => 10,
        // Un geste refusé ne doit pas sonner comme s'il avait réussi.
        Cue::Refuse => 11,
    }
}

/// Retient le son de l'image en cours.
#[derive(Default)]
pub struct FrameSound {
    selected: Option<Sound>,
    /// Dernier son rendu, et quand.
    last_played: Option<(Cue, f64)>,
}

impl FrameSound {
    pub fn offer(&mut self, sound: Sound) {
        let louder = |selected: Sound| priority(sound.cue) > priority(selected.cue);
        if self.selected.is_none_or(louder) {
            self.selected = Some(sound);
        }
    }

    /// Le son à jouer pour l'image qui se termine, à l'instant `now` (en secondes).
    pub fn take(&mut self, now: f64) -> Option<Sound> {
        let sound = self.selected.take()?;
        let echo = self.last_played.is_some_and(|(last, at)| {
            let since = now - at;
            match sound.cue {
                Cue::Press | Cue::Field | Cue::Confirm | Cue::Toggle | Cue::Select => {
                    priority(last) > priority(Cue::Lift) && since < CONSEQUENCE_WINDOW
                }
                Cue::Refuse => last == Cue::Refuse && since < REPEATED_REFUSAL_WINDOW,
                _ => false,
            }
        });
        // Un refus répété repousse l'attente : silence tant que la touche reste enfoncée.
        if !echo || sound.cue == Cue::Refuse {
            self.last_played = Some((sound.cue, now));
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
            linked: Vec::new(),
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
            cue_for_changes(&self.workspace.execute(command).unwrap())
        }
    }

    #[test]
    fn each_gesture_has_its_sound_at_its_place() {
        let project = Project::new("P");
        let of = |moment| {
            let felt = ReportedGesture {
                moment,
                pan: -0.5,
                node: None,
            };
            gesture_sound(felt, &project)
        };
        assert_eq!(
            of(GestureMoment::Selected),
            Sound::new(Cue::Select).with_pan(-0.5)
        );
        assert_eq!(
            of(GestureMoment::Lifted),
            Sound::new(Cue::Lift).with_pan(-0.5)
        );
        assert_eq!(
            of(GestureMoment::Dropped),
            Sound::new(Cue::Drop).with_pan(-0.5)
        );
        let crossed = of(GestureMoment::GridCellCrossed { degree: 3 });
        assert_eq!((crossed.cue, crossed.degree), (Cue::Tick, 3));
        let aimed = of(GestureMoment::TargetReached);
        assert_eq!((aimed.cue, aimed.pan), (Cue::Tick, -0.5));
        assert!(aimed.gain > crossed.gain);
    }

    #[test]
    fn a_handled_node_sounds_like_its_kind() {
        let mut f = fixture();
        let root = f.workspace.project().root();
        for (kind, family) in [
            (SystemKind::Standard, BlockFamily::Container),
            (SystemKind::Action, BlockFamily::Action),
            (SystemKind::HttpEndpoint, BlockFamily::Entry),
            (SystemKind::File, BlockFamily::Exit),
        ] {
            let mut system = System::new(Some(root), "N", Position::default());
            system.kind = kind;
            let node = Some(NodeId::System(system.id));
            f.cue(Command::Create(system.into()));
            for moment in [GestureMoment::Lifted, GestureMoment::Dropped] {
                let felt = ReportedGesture {
                    moment,
                    pan: 0.0,
                    node,
                };
                assert_eq!(gesture_sound(felt, f.workspace.project()).family, family);
            }
        }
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
            linked: Vec::new(),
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
            linked: Vec::new(),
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
        let into = archibald_canvas::move_into_system_command(f.workspace.project(), &[node], f.a);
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
        assert_eq!(cue_for_changes(&ChangeSet::default()), None);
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
        let steps = archibald_core::steps_between(before.project(), after);
        let sound = replayed_step_sound(&steps[0]).unwrap();
        assert_eq!(sound.cue, Cue::Link);
        assert!(sound.gain < Sound::new(Cue::Link).gain);
        let nudge = vec![(NodeId::System(f.b), Position::new(40.0, 0.0))];
        moved.execute(Command::MoveNodes(nudge)).unwrap();
        let steps = archibald_core::steps_between(after, moved.project());
        let tidied = replayed_step_sound(&steps[0]).unwrap();
        assert_eq!(tidied.cue, Cue::Drop);
        assert!(tidied.gain < sound.gain);
    }

    fn heard(frame_sound: &mut FrameSound, now: f64, cues: &[Cue]) -> Option<Cue> {
        for cue in cues {
            frame_sound.offer(Sound::new(*cue));
        }
        frame_sound.take(now).map(|s| s.cue)
    }

    #[test]
    fn one_gesture_makes_one_sound() {
        let frame_sound = &mut FrameSound::default();
        let drop = [Cue::Tick, Cue::Drop, Cue::Delete];
        assert_eq!(heard(frame_sound, 0.0, &drop), Some(Cue::Drop));
        assert_eq!(heard(frame_sound, 0.0, &[]), None, "played once");
        let create = [Cue::Create, Cue::Select];
        assert_eq!(heard(frame_sound, 1.0, &create), Some(Cue::Create));
        assert_eq!(
            heard(frame_sound, 1.02, &[Cue::Select]),
            None,
            "its consequence"
        );
        assert_eq!(heard(frame_sound, 1.5, &[Cue::Select]), Some(Cue::Select));
        assert_eq!(heard(frame_sound, 1.52, &[Cue::Lift]), Some(Cue::Lift));
        assert_eq!(heard(frame_sound, 1.54, &[Cue::Tick]), Some(Cue::Tick));
        let refused = [Cue::Drop, Cue::Refuse];
        assert_eq!(heard(frame_sound, 2.0, &refused), Some(Cue::Refuse));
    }

    #[test]
    fn a_held_key_is_refused_once() {
        let frame_sound = &mut FrameSound::default();
        assert_eq!(heard(frame_sound, 0.0, &[Cue::Refuse]), Some(Cue::Refuse));
        for i in 1..20 {
            assert_eq!(
                heard(frame_sound, f64::from(i) * 0.03, &[Cue::Refuse]),
                None
            );
        }
        assert_eq!(heard(frame_sound, 1.0, &[Cue::Refuse]), Some(Cue::Refuse));
    }
}
