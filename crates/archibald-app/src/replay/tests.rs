use super::*;
use archibald_core::{
    Attribute, AttributeId, Class, Dependency, DependencyId, NodeId, System, TypeSpec,
};

const MAIN: ChangeOrigin = ChangeOrigin {
    by_ai: false,
    in_transaction: false,
};
const INSIDE: ChangeOrigin = ChangeOrigin {
    by_ai: true,
    in_transaction: true,
};

fn with(project: &Project, commands: Vec<Command>) -> Project {
    let mut workspace = Workspace::new(project.clone());
    for command in commands {
        workspace.execute(command).unwrap();
    }
    workspace.project().clone()
}

fn system(parent: SystemId, name: &str) -> System {
    System::new(Some(parent), name, Position::default())
}

fn create(system: &System) -> Command {
    Command::Create(system.clone().into())
}

/// `count` systèmes de plus à la racine.
fn grown(project: &Project, count: usize) -> Project {
    let root = project.root();
    let systems = (0..count).map(|i| create(&system(root, &format!("S{i}"))));
    with(project, systems.collect())
}

fn previous(project: &Project) -> ReplacedProject {
    ReplacedProject {
        workspace: Workspace::new(project.clone()),
        with_removed: None,
        marks: HashMap::new(),
    }
}

/// Une lecture de `before` à `after`, dont le lot arrive à l'instant 0.
fn replay_between(before: &Project, after: &Project, origin: ChangeOrigin) -> Replay {
    let mut replay = Replay::default();
    replay.hold_replaced_project(previous(before), origin, 1, 1);
    assert_eq!(replay.scene(), Some(before), "no flash of the result");
    let batch = ChangeBatch::new(1, before.clone(), after, false);
    assert_eq!(replay.enqueue(batch, 0.0), BatchOutcome::Shown);
    replay
}

/// Avance par images jusqu'à `end`.
fn play_until(replay: &mut Replay, from: f64, end: f64, open: SystemId) -> Vec<(f64, ReplayEvent)> {
    let mut out = Vec::new();
    let mut graph = open;
    let frames = ((end - from) * 60.0) as i32;
    for i in 0..=frames {
        let now = from + f64::from(i) / 60.0;
        for event in replay.play_due_steps(now, false, graph) {
            if let ReplayEvent::GraphChanged(to) = event {
                graph = to;
            }
            out.push((now, event));
        }
    }
    out
}

fn count_played(events: &[(f64, ReplayEvent)]) -> usize {
    let steps = events
        .iter()
        .filter(|(_, b)| matches!(b, ReplayEvent::StepPlayed(_)));
    steps.count()
}

#[test]
fn changes_are_played_one_by_one_then_the_bar_goes() {
    let before = Project::new("P");
    let after = grown(&before, 4);
    let mut replay = replay_between(&before, &after, MAIN);
    let root = before.root();
    assert!(replay.play_due_steps(0.0, false, root).is_empty());
    let events = play_until(&mut replay, 0.0, 1.2, root);
    assert_eq!(count_played(&events), 2);
    assert_eq!((replay.played_count(), replay.changes().len()), (2, 4));
    assert_eq!(replay.scene().unwrap().systems().count(), 3);
    assert!(replay.seconds_until_next_event(1.2, false).unwrap() > 0.0);

    let events = play_until(&mut replay, 1.2, 3.0, root);
    assert_eq!(count_played(&events), 2);
    assert_eq!(
        events.last().unwrap().1,
        ReplayEvent::Finished { first_time: true }
    );
    assert!(replay.scene().is_none(), "the real project is shown");
    assert!(replay.shows_bar());
    let events = play_until(&mut replay, 3.0, 6.0, root);
    assert!(matches!(events[..], [(_, ReplayEvent::BarClosed)]));
    assert!(!replay.shows_bar());
    assert_eq!(replay.changes().len(), 4, "still there to read");
    assert_eq!(replay.seconds_until_next_event(6.0, false), None, "at rest");
}

#[test]
fn the_last_step_leaves_exactly_the_real_project() {
    let before = grown(&Project::new("P"), 3);
    let gone = before.child_systems(before.root()).next().unwrap().id;
    let after = with(
        &grown(&before, 2),
        vec![Command::Delete(vec![EntityId::System(gone)])],
    );
    let mut replay = replay_between(&before, &after, MAIN);
    let mut last = None;
    for i in 0..1000 {
        replay.play_due_steps(f64::from(i) * 0.05, false, before.root());
        last = replay.scene().cloned().or(last);
    }
    // La dernière étape rend la main au vrai projet : la précédente n'en était qu'à un pas.
    let story = steps_between(&last.unwrap(), &after);
    assert!(story.len() <= 1);
    assert!(!replay.is_playing());
}

#[test]
fn speed_changes_the_gap() {
    let before = Project::new("P");
    let after = grown(&before, 20);
    let count = |speed| {
        let mut replay = replay_between(&before, &after, MAIN);
        replay.set_speed(speed, 0.0);
        count_played(&play_until(&mut replay, 0.0, 3.0, before.root()))
    };
    let [half, normal, double, quadruple] = ReplaySpeed::ALL.map(count);
    assert_eq!((half, normal), (3, 5));
    assert!(
        double > normal && quadruple > double,
        "{double} {quadruple}"
    );
}

#[test]
fn many_changes_never_take_much_longer_than_twenty_seconds() {
    let before = Project::new("P");
    let after = grown(&before, MAX_REPLAYED_STEPS);
    let mut replay = replay_between(&before, &after, MAIN);
    let events = play_until(&mut replay, 0.0, 30.0, before.root());
    let end = |(at, event): &(f64, ReplayEvent)| {
        matches!(event, ReplayEvent::Finished { .. }).then_some(*at)
    };
    let end = events.iter().find_map(end).unwrap();
    assert!((19.0..21.5).contains(&end), "{end}");
}

#[test]
fn too_many_changes_go_straight_to_the_result() {
    let before = Project::new("P");
    let after = grown(&before, MAX_REPLAYED_STEPS + 1);
    let mut replay = Replay::default();
    replay.hold_replaced_project(previous(&before), MAIN, 1, 1);
    let batch = ChangeBatch::new(1, before.clone(), &after, false);
    assert!(matches!(
        replay.enqueue(batch, 0.0),
        BatchOutcome::Unannounced(_)
    ));
    assert!(!replay.is_playing() && !replay.shows_bar());
    assert_eq!(replay.changes().len(), MAX_REPLAYED_STEPS + 1);
}

#[test]
fn a_pause_stops_time_and_rest() {
    let before = Project::new("P");
    let after = grown(&before, 5);
    let mut replay = replay_between(&before, &after, MAIN);
    play_until(&mut replay, 0.0, 0.6, before.root());
    replay.set_paused(true, 0.6);
    assert!(play_until(&mut replay, 0.6, 60.0, before.root()).is_empty());
    assert_eq!(
        replay.seconds_until_next_event(60.0, false),
        None,
        "nothing to wait for"
    );
    assert_eq!(replay.played_count(), 1);
    replay.set_paused(false, 60.0);
    assert_eq!(
        count_played(&play_until(&mut replay, 60.0, 60.1, before.root())),
        1
    );
}

#[test]
fn a_gesture_holds_everything() {
    let before = Project::new("P");
    let after = grown(&before, 5);
    let mut replay = replay_between(&before, &after, MAIN);
    for i in 0..100 {
        let events = replay.play_due_steps(f64::from(i), true, before.root());
        assert!(events.is_empty());
    }
    assert_eq!(replay.seconds_until_next_event(99.0, true), None);
    assert!(replay.play_due_steps(99.1, false, before.root()).is_empty());
    assert_eq!(
        count_played(&play_until(&mut replay, 99.1, 99.8, before.root())),
        1
    );
}

#[test]
fn a_second_batch_follows_the_first() {
    let before = Project::new("P");
    let middle = grown(&before, 3);
    let after = grown(&middle, 3);
    let mut replay = replay_between(&before, &middle, MAIN);
    play_until(&mut replay, 0.0, 0.6, before.root());
    replay.hold_replaced_project(previous(&middle), INSIDE, 2, 2);
    assert_eq!(replay.scene().unwrap().systems().count(), 2, "goes on");
    let events = play_until(&mut replay, 0.6, 5.0, before.root());
    assert_eq!(count_played(&events), 2);
    assert!(replay.is_playing(), "waits for the rest, does not finish");
    let batch = ChangeBatch::new(2, middle, &after, false);
    assert_eq!(replay.enqueue(batch, 5.0), BatchOutcome::Shown);
    assert_eq!((replay.played_count(), replay.changes().len()), (3, 6));
    assert!(replay.is_by_ai());
    let events = play_until(&mut replay, 5.0, 9.0, before.root());
    assert_eq!(count_played(&events), 3);
    assert_eq!(replay.diff().added.len(), 6);
}

#[test]
fn a_batch_that_comes_before_the_bar_goes_continues_the_same_reading() {
    let before = Project::new("P");
    let middle = grown(&before, 1);
    let after = grown(&middle, 1);
    let mut replay = replay_between(&before, &middle, MAIN);
    play_until(&mut replay, 0.0, 1.0, before.root());
    replay.hold_replaced_project(previous(&middle), MAIN, 2, 2);
    replay.enqueue(ChangeBatch::new(2, middle, &after, false), 1.5);
    let events = play_until(&mut replay, 1.5, 3.0, before.root());
    assert_eq!(replay.changes().len(), 2);
    let finished = ReplayEvent::Finished { first_time: false };
    assert_eq!(events.last().unwrap().1, finished, "rings only once");
}

#[test]
fn skipping_shows_the_result_and_ignores_what_was_on_its_way() {
    let before = Project::new("P");
    let middle = grown(&before, 3);
    let after = grown(&middle, 2);
    let mut replay = replay_between(&before, &middle, MAIN);
    replay.hold_replaced_project(previous(&middle), MAIN, 2, 2);
    assert_eq!(replay.skip_to_result(0.1), Some(3));
    assert_eq!(replay.skip_to_result(0.1), None);
    assert!(replay.scene().is_none());
    assert_eq!(
        replay.enqueue(ChangeBatch::new(2, middle, &after, false), 0.2),
        BatchOutcome::Shown
    );
    assert!(!replay.is_playing());
    assert_eq!((replay.played_count(), replay.changes().len()), (5, 5));
}

#[test]
fn a_batch_older_than_the_scene_is_never_played_on_it() {
    let first = Project::new("P");
    let second = grown(&first, 1);
    let third = grown(&second, 1);
    let mut replay = Replay::default();
    replay.hold_replaced_project(previous(&first), MAIN, 1, 1);
    // Une modification faite ici : le résultat, tout de suite. Puis un autre lot arrive.
    replay.skip_to_result(0.0);
    replay.hold_replaced_project(previous(&second), MAIN, 3, 3);
    replay.enqueue(ChangeBatch::new(1, first, &second, false), 0.1);
    assert_eq!(replay.scene(), Some(&second));
    replay.enqueue(ChangeBatch::new(3, second.clone(), &third, false), 0.2);
    let events = play_until(&mut replay, 0.2, 2.0, third.root());
    assert_eq!(count_played(&events), 1);
}

#[test]
fn a_batch_that_never_comes_does_not_freeze_the_graph() {
    let before = Project::new("P");
    let mut replay = Replay::default();
    replay.hold_replaced_project(previous(&before), MAIN, 1, 1);
    replay.play_due_steps(0.0, false, before.root());
    assert!(replay.seconds_until_next_event(0.0, false).is_some());
    replay.play_due_steps(6.0, false, before.root());
    assert!(!replay.is_playing());
}

/// Un système et son contenu, plus un autre à côté.
fn nested(project: &Project) -> (Project, SystemId) {
    let root = project.root();
    let outer = system(root, "Facturation");
    let inner = (0..3).map(|i| create(&system(outer.id, &format!("I{i}"))));
    let mut commands = vec![create(&outer), create(&system(root, "Autre"))];
    commands.extend(inner);
    (with(project, commands), outer.id)
}

#[test]
fn the_view_turns_to_the_graph_before_what_arrives_there() {
    let before = Project::new("P");
    let (after, _) = nested(&before);
    let mut replay = replay_between(&before, &after, MAIN);
    let events = play_until(&mut replay, 0.0, 10.0, before.root());
    let mut open = before.root();
    let mut turns = 0;
    for (_, event) in &events {
        match event {
            ReplayEvent::GraphChanged(graph) => {
                turns += 1;
                open = *graph;
            }
            ReplayEvent::StepPlayed(step) => assert_eq!(step.graph, open),
            _ => {}
        }
    }
    assert!((1..=2).contains(&turns), "{turns}");

    let mut replay = replay_between(&before, &after, MAIN);
    replay.set_following(false);
    let events = play_until(&mut replay, 0.0, 10.0, before.root());
    assert!(
        !events
            .iter()
            .any(|(_, b)| matches!(b, ReplayEvent::GraphChanged(_)))
    );
}

#[test]
fn in_a_transaction_deletions_stay_as_marks() {
    let start = grown(&Project::new("P"), 2);
    let root = start.root();
    let gone = start.child_systems(root).next().unwrap().id;
    let after = with(
        &grown(&start, 1),
        vec![Command::Delete(vec![EntityId::System(gone)])],
    );
    let mut replay = replay_between(&start, &after, INSIDE);
    for i in 0.. {
        replay.play_due_steps(f64::from(i) * 0.1, false, root);
        if replay.is_removed(EntityId::System(gone)) || i > 100 {
            break;
        }
    }
    // La suppression est la dernière étape : le vrai projet a déjà pris la suite.
    assert!(!replay.is_playing());
    let marks = &replay.playback.marks;
    assert_eq!(marks[&EntityId::System(gone)], ChangeMark::Removed);
    let added = marks.values().filter(|m| **m == ChangeMark::Added);
    assert_eq!(added.count(), 1);
}

#[test]
fn what_was_created_then_deleted_in_the_transaction_disappears() {
    let start = Project::new("P");
    let root = start.root();
    let (a, b) = (system(root, "A"), system(root, "B"));
    let middle = with(&start, vec![create(&a)]);
    let after = with(
        &middle,
        vec![Command::Delete(vec![EntityId::System(a.id)]), create(&b)],
    );
    let mut replay = replay_between(&start, &middle, INSIDE);
    replay.hold_replaced_project(previous(&middle), INSIDE, 2, 2);
    replay.enqueue(ChangeBatch::new(2, middle, &after, false), 0.0);
    let more = system(root, "C");
    let last = with(&after, vec![create(&more)]);
    replay.hold_replaced_project(previous(&after), INSIDE, 3, 3);
    replay.enqueue(ChangeBatch::new(3, after, &last, false), 0.0);
    // A arrive, B arrive, A s'en va, puis C.
    play_until(&mut replay, 0.0, 2.0, root);
    let scene = replay.scene().unwrap();
    assert!(scene.system(a.id).is_none() && scene.system(b.id).is_some());
    assert!(!replay.is_removed(EntityId::System(a.id)));
}

#[test]
fn watching_starts_from_the_base_without_old_marks() {
    let base = grown(&Project::new("P"), 1);
    let after = grown(&base, 2);
    let main = grown(&base, 5);
    let mut replay = Replay::default();
    let mut shown = previous(&main);
    shown
        .marks
        .insert(EntityId::System(base.root()), ChangeMark::Modified);
    replay.hold_replaced_project(shown, INSIDE, 1, 1);
    assert_eq!(replay.scene(), Some(&main));
    replay.enqueue(ChangeBatch::new(1, base.clone(), &after, true), 0.0);
    assert_eq!(replay.scene(), Some(&base));
    assert!(replay.marks().unwrap().is_empty());
}

#[test]
fn a_command_prepared_on_the_scene_never_overwrites_what_is_not_seen_yet() {
    let before = Project::new("P");
    let root = before.root();
    let shop = system(root, "Boutique");
    let class = Class::new(shop.id, "Client", Position::default());
    let before = with(
        &before,
        vec![create(&shop), Command::Create(class.clone().into())],
    );
    let mut renamed = shop.clone();
    renamed.name = "Magasin".into();
    let attribute = Attribute {
        id: AttributeId::new(),
        class: class.id,
        name: "nom".into(),
        description: String::new(),
        spec: TypeSpec::default(),
        order: 0,
        comment: String::new(),
    };
    let other = system(root, "Autre");
    let after = with(
        &before,
        vec![
            Command::Update(renamed.into()),
            Command::Create(attribute.into()),
            create(&other),
        ],
    );
    let replay = replay_between(&before, &after, MAIN);
    let outdated = |command: Command| replay.is_command_outdated(&command, &after);
    let mut moved = shop.clone();
    moved.description = "Ma saisie".into();
    assert!(outdated(Command::Update(moved.clone().into())));
    assert!(outdated(Command::Batch(vec![Command::Update(
        moved.into()
    )])));
    assert!(!outdated(Command::Update(class.clone().into())));
    // Supprimer la boutique emporterait un attribut que l'on n'a pas encore vu.
    assert!(outdated(Command::Delete(vec![EntityId::System(shop.id)])));
    assert!(outdated(Command::Delete(vec![EntityId::Class(class.id)])));
    assert!(!outdated(create(&system(root, "Neuf"))));
    let nudge =
        |id: SystemId| Command::MoveNodes(vec![(NodeId::System(id), Position::new(8.0, 0.0))]);
    assert!(!outdated(nudge(shop.id)));
    assert!(outdated(nudge(SystemId::new())), "deleted meanwhile");
    assert!(!Replay::default().is_command_outdated(&nudge(SystemId::new()), &after));
}

#[test]
fn a_line_names_a_link_by_its_ends_even_once_deleted() {
    let empty = Project::new("P");
    let root = empty.root();
    let (a, b) = (system(root, "A"), system(root, ""));
    let link = Dependency {
        id: DependencyId::new(),
        from: a.id,
        to: b.id,
        description: String::new(),
        linked: Vec::new(),
    };
    let full = with(
        &empty,
        vec![create(&a), create(&b), Command::Create(link.into())],
    );
    let texts = |before: &Project, after: &Project| {
        let batch = ChangeBatch::new(1, before.clone(), after, false);
        let changes = batch.changes.iter();
        changes
            .map(|l| (l.kind, l.display_name(Lang::Fr)))
            .collect::<Vec<_>>()
    };
    let link = format!("A → {}", display_name(Lang::Fr, ""));
    assert!(texts(&empty, &full).contains(&(StoryStepKind::Added, link.clone())));
    assert!(texts(&full, &empty).contains(&(StoryStepKind::Removed, link)));
}

#[test]
fn a_step_tells_its_place() {
    let empty = Project::new("P");
    let mut a = system(empty.root(), "A");
    a.position = Position::new(320.0, 40.0);
    let full = with(&empty, vec![create(&a)]);
    assert_eq!(
        position_of_step(&steps_between(&empty, &full)[0]),
        Some(a.position)
    );
    assert_eq!(
        position_of_step(&steps_between(&full, &empty)[0]),
        Some(a.position)
    );
}
