use super::*;
use archibald_core::{
    Attribute, AttributeId, Class, Dependency, DependencyId, NodeId, System, TypeSpec,
};

const MAIN: Origin = Origin {
    ai: false,
    in_transaction: false,
};
const INSIDE: Origin = Origin {
    ai: true,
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

fn previous(project: &Project) -> Previous {
    Previous {
        workspace: Workspace::new(project.clone()),
        with_removed: None,
        marks: HashMap::new(),
    }
}

/// Une lecture de `before` à `after`, dont le récit arrive à l'instant 0.
fn playing(before: &Project, after: &Project, origin: Origin) -> Live {
    let mut live = Live::default();
    live.hold(previous(before), origin, 1, 1);
    assert_eq!(live.project(), Some(before), "no flash of the result");
    let story = Story::new(1, before.clone(), after, false);
    assert_eq!(live.tell(story, 0.0), Told::Shown);
    live
}

/// Avance par images jusqu'à `end`.
fn run(live: &mut Live, from: f64, end: f64, open: SystemId) -> Vec<(f64, Beat)> {
    let mut out = Vec::new();
    let mut graph = open;
    let frames = ((end - from) * 60.0) as i32;
    for i in 0..=frames {
        let now = from + f64::from(i) / 60.0;
        for beat in live.advance(now, false, graph) {
            if let Beat::Turn(to) = beat {
                graph = to;
            }
            out.push((now, beat));
        }
    }
    out
}

fn played(beats: &[(f64, Beat)]) -> usize {
    let steps = beats.iter().filter(|(_, b)| matches!(b, Beat::Played(_)));
    steps.count()
}

#[test]
fn changes_are_played_one_by_one_then_the_bar_goes() {
    let before = Project::new("P");
    let after = grown(&before, 4);
    let mut live = playing(&before, &after, MAIN);
    let root = before.root();
    assert!(live.advance(0.0, false, root).is_empty());
    let beats = run(&mut live, 0.0, 1.2, root);
    assert_eq!(played(&beats), 2);
    assert_eq!((live.done(), live.lines().len()), (2, 4));
    assert_eq!(live.project().unwrap().systems().count(), 3);
    assert!(live.wait(1.2, false).unwrap() > 0.0);

    let beats = run(&mut live, 1.2, 3.0, root);
    assert_eq!(played(&beats), 2);
    assert_eq!(beats.last().unwrap().1, Beat::Finished { first: true });
    assert!(live.project().is_none(), "the real project is shown");
    assert!(live.has_bar());
    let beats = run(&mut live, 3.0, 6.0, root);
    assert!(matches!(beats[..], [(_, Beat::Closed)]));
    assert!(!live.has_bar());
    assert_eq!(live.lines().len(), 4, "still there to read");
    assert_eq!(live.wait(6.0, false), None, "at rest");
}

#[test]
fn the_last_step_leaves_exactly_the_real_project() {
    let before = grown(&Project::new("P"), 3);
    let gone = before.child_systems(before.root()).next().unwrap().id;
    let after = with(
        &grown(&before, 2),
        vec![Command::Delete(vec![EntityId::System(gone)])],
    );
    let mut live = playing(&before, &after, MAIN);
    let mut last = None;
    for i in 0..1000 {
        live.advance(f64::from(i) * 0.05, false, before.root());
        last = live.project().cloned().or(last);
    }
    // La dernière étape rend la main au vrai projet : la précédente n'en était qu'à un pas.
    let story = story(&last.unwrap(), &after);
    assert!(story.len() <= 1);
    assert!(!live.is_playing());
}

#[test]
fn speed_changes_the_gap() {
    let before = Project::new("P");
    let after = grown(&before, 20);
    let count = |speed| {
        let mut live = playing(&before, &after, MAIN);
        live.set_speed(speed, 0.0);
        played(&run(&mut live, 0.0, 3.0, before.root()))
    };
    let [half, normal, double, quadruple] = Speed::ALL.map(count);
    assert_eq!((half, normal), (3, 5));
    assert!(
        double > normal && quadruple > double,
        "{double} {quadruple}"
    );
}

#[test]
fn many_changes_never_take_much_longer_than_twenty_seconds() {
    let before = Project::new("P");
    let after = grown(&before, MOST_STEPS);
    let mut live = playing(&before, &after, MAIN);
    let beats = run(&mut live, 0.0, 30.0, before.root());
    let end = |(at, beat): &(f64, Beat)| matches!(beat, Beat::Finished { .. }).then_some(*at);
    let end = beats.iter().find_map(end).unwrap();
    assert!((19.0..21.5).contains(&end), "{end}");
}

#[test]
fn too_many_changes_go_straight_to_the_result() {
    let before = Project::new("P");
    let after = grown(&before, MOST_STEPS + 1);
    let mut live = Live::default();
    live.hold(previous(&before), MAIN, 1, 1);
    let story = Story::new(1, before.clone(), &after, false);
    assert!(matches!(live.tell(story, 0.0), Told::Silent(_)));
    assert!(!live.is_playing() && !live.has_bar());
    assert_eq!(live.lines().len(), MOST_STEPS + 1);
}

#[test]
fn a_pause_stops_time_and_rest() {
    let before = Project::new("P");
    let after = grown(&before, 5);
    let mut live = playing(&before, &after, MAIN);
    run(&mut live, 0.0, 0.6, before.root());
    live.set_paused(true, 0.6);
    assert!(run(&mut live, 0.6, 60.0, before.root()).is_empty());
    assert_eq!(live.wait(60.0, false), None, "nothing to wait for");
    assert_eq!(live.done(), 1);
    live.set_paused(false, 60.0);
    assert_eq!(played(&run(&mut live, 60.0, 60.1, before.root())), 1);
}

#[test]
fn a_gesture_holds_everything() {
    let before = Project::new("P");
    let after = grown(&before, 5);
    let mut live = playing(&before, &after, MAIN);
    for i in 0..100 {
        let beats = live.advance(f64::from(i), true, before.root());
        assert!(beats.is_empty());
    }
    assert_eq!(live.wait(99.0, true), None);
    assert!(live.advance(99.1, false, before.root()).is_empty());
    assert_eq!(played(&run(&mut live, 99.1, 99.8, before.root())), 1);
}

#[test]
fn a_second_batch_follows_the_first() {
    let before = Project::new("P");
    let middle = grown(&before, 3);
    let after = grown(&middle, 3);
    let mut live = playing(&before, &middle, MAIN);
    run(&mut live, 0.0, 0.6, before.root());
    live.hold(previous(&middle), INSIDE, 2, 2);
    assert_eq!(live.project().unwrap().systems().count(), 2, "goes on");
    let beats = run(&mut live, 0.6, 5.0, before.root());
    assert_eq!(played(&beats), 2);
    assert!(live.is_playing(), "waits for the rest, does not finish");
    let story = Story::new(2, middle, &after, false);
    assert_eq!(live.tell(story, 5.0), Told::Shown);
    assert_eq!((live.done(), live.lines().len()), (3, 6));
    assert!(live.is_by_ai());
    let beats = run(&mut live, 5.0, 9.0, before.root());
    assert_eq!(played(&beats), 3);
    assert_eq!(live.diff().unwrap().added.len(), 6);
}

#[test]
fn a_batch_that_comes_before_the_bar_goes_continues_the_same_reading() {
    let before = Project::new("P");
    let middle = grown(&before, 1);
    let after = grown(&middle, 1);
    let mut live = playing(&before, &middle, MAIN);
    run(&mut live, 0.0, 1.0, before.root());
    live.hold(previous(&middle), MAIN, 2, 2);
    live.tell(Story::new(2, middle, &after, false), 1.5);
    let beats = run(&mut live, 1.5, 3.0, before.root());
    assert_eq!(live.lines().len(), 2);
    let finished = Beat::Finished { first: false };
    assert_eq!(beats.last().unwrap().1, finished, "rings only once");
}

#[test]
fn skipping_shows_the_result_and_ignores_what_was_on_its_way() {
    let before = Project::new("P");
    let middle = grown(&before, 3);
    let after = grown(&middle, 2);
    let mut live = playing(&before, &middle, MAIN);
    live.hold(previous(&middle), MAIN, 2, 2);
    assert_eq!(live.skip(0.1), Some(3));
    assert_eq!(live.skip(0.1), None);
    assert!(live.project().is_none());
    assert_eq!(
        live.tell(Story::new(2, middle, &after, false), 0.2),
        Told::Shown
    );
    assert!(!live.is_playing());
    assert_eq!((live.done(), live.lines().len()), (5, 5));
}

#[test]
fn a_story_older_than_the_scene_is_never_played_on_it() {
    let first = Project::new("P");
    let second = grown(&first, 1);
    let third = grown(&second, 1);
    let mut live = Live::default();
    live.hold(previous(&first), MAIN, 1, 1);
    // Une modification faite ici : le résultat, tout de suite. Puis un autre lot arrive.
    live.skip(0.0);
    live.hold(previous(&second), MAIN, 3, 3);
    live.tell(Story::new(1, first, &second, false), 0.1);
    assert_eq!(live.project(), Some(&second));
    live.tell(Story::new(3, second.clone(), &third, false), 0.2);
    let beats = run(&mut live, 0.2, 2.0, third.root());
    assert_eq!(played(&beats), 1);
}

#[test]
fn a_story_that_never_comes_does_not_freeze_the_graph() {
    let before = Project::new("P");
    let mut live = Live::default();
    live.hold(previous(&before), MAIN, 1, 1);
    live.advance(0.0, false, before.root());
    assert!(live.wait(0.0, false).is_some());
    live.advance(6.0, false, before.root());
    assert!(!live.is_playing());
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
    let mut live = playing(&before, &after, MAIN);
    let beats = run(&mut live, 0.0, 10.0, before.root());
    let mut open = before.root();
    let mut turns = 0;
    for (_, beat) in &beats {
        match beat {
            Beat::Turn(graph) => {
                turns += 1;
                open = *graph;
            }
            Beat::Played(step) => assert_eq!(step.graph, open),
            _ => {}
        }
    }
    assert!((1..=2).contains(&turns), "{turns}");

    let mut live = playing(&before, &after, MAIN);
    live.set_following(false);
    let beats = run(&mut live, 0.0, 10.0, before.root());
    assert!(!beats.iter().any(|(_, b)| matches!(b, Beat::Turn(_))));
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
    let mut live = playing(&start, &after, INSIDE);
    for i in 0.. {
        live.advance(f64::from(i) * 0.1, false, root);
        if live.is_removed(EntityId::System(gone)) || i > 100 {
            break;
        }
    }
    // La suppression est la dernière étape : le vrai projet a déjà pris la suite.
    assert!(!live.is_playing());
    let marks = &live.run.as_ref().unwrap().marks;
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
    let mut live = playing(&start, &middle, INSIDE);
    live.hold(previous(&middle), INSIDE, 2, 2);
    live.tell(Story::new(2, middle, &after, false), 0.0);
    let more = system(root, "C");
    let last = with(&after, vec![create(&more)]);
    live.hold(previous(&after), INSIDE, 3, 3);
    live.tell(Story::new(3, after, &last, false), 0.0);
    // A arrive, B arrive, A s'en va, puis C.
    run(&mut live, 0.0, 2.0, root);
    let scene = live.project().unwrap();
    assert!(scene.system(a.id).is_none() && scene.system(b.id).is_some());
    assert!(!live.is_removed(EntityId::System(a.id)));
}

#[test]
fn watching_starts_from_the_base_without_old_marks() {
    let base = grown(&Project::new("P"), 1);
    let after = grown(&base, 2);
    let main = grown(&base, 5);
    let mut live = Live::default();
    let mut shown = previous(&main);
    shown
        .marks
        .insert(EntityId::System(base.root()), ChangeMark::Modified);
    live.hold(shown, INSIDE, 1, 1);
    assert_eq!(live.project(), Some(&main));
    live.tell(Story::new(1, base.clone(), &after, true), 0.0);
    assert_eq!(live.project(), Some(&base));
    assert!(live.marks().unwrap().is_empty());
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
    let live = playing(&before, &after, MAIN);
    let outdated = |command: Command| live.is_outdated(&command, &after);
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
    assert!(!Live::default().is_outdated(&nudge(SystemId::new()), &after));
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
    };
    let full = with(
        &empty,
        vec![create(&a), create(&b), Command::Create(link.into())],
    );
    let texts = |before: &Project, after: &Project| {
        let story = Story::new(1, before.clone(), after, false);
        let lines = story.lines.iter();
        lines
            .map(|l| (l.kind, l.text(Lang::Fr)))
            .collect::<Vec<_>>()
    };
    let link = format!("A → {}", display_name(Lang::Fr, ""));
    assert!(texts(&empty, &full).contains(&(StepKind::Added, link.clone())));
    assert!(texts(&full, &empty).contains(&(StepKind::Removed, link)));
}

#[test]
fn a_step_tells_its_place() {
    let empty = Project::new("P");
    let mut a = system(empty.root(), "A");
    a.position = Position::new(320.0, 40.0);
    let full = with(&empty, vec![create(&a)]);
    assert_eq!(place_of(&story(&empty, &full)[0]), Some(a.position));
    assert_eq!(place_of(&story(&full, &empty)[0]), Some(a.position));
}
