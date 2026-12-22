//! Lecture en direct : ce qu'une IA ou un autre poste a changé se rejoue pas à pas dans le graphe.
//!
//! Le vrai projet est déjà à jour quand la lecture commence : ceci n'est qu'un affichage en retard
//! sur lui. L'interrompre, le passer ou le perdre ne perd donc rien. Ce module ne connaît ni egui
//! ni l'horloge : on lui donne l'heure, il rend ce qui vient de se passer.

use crate::{diff::ProjectDiff, settings::Speed};
use archibald_canvas::ChangeMark;
use archibald_core::{
    Change, ChangeSet, Command, Entity, EntityId, Position, Project, Step, StepKind, SystemId,
    Workspace, story,
};
use archibald_export::display_name;
use archibald_i18n::Lang;
use std::collections::{HashMap, VecDeque};

/// Secondes entre deux étapes, à vitesse normale.
const STEP: f64 = 0.62;
/// Retard qu'un lot ne dépasse pas, à vitesse normale : l'écart entre deux étapes se resserre.
const PATIENCE: f64 = 20.0;
/// Au-delà, regarder n'apprend plus rien (import, réorganisation) : le résultat s'affiche.
pub const MOST_STEPS: usize = 400;
/// Avant la première étape : le temps de voir que quelque chose commence.
const OPENING: f64 = 0.5;
/// Avant la première étape d'un lot qui suit de près le précédent.
const REOPENING: f64 = 0.2;
/// Temps pendant lequel la barre reste après la dernière étape.
pub const LINGER: f64 = 2.5;
/// Sans récit au bout de ce temps, le résultat s'affiche : le graphe ne reste jamais en arrière.
const STORY_PATIENCE: f64 = 5.0;
/// Étapes à venir regardées avant de changer de graphe.
const HORIZON: usize = 4;

/// Un changement, dans la liste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: StepKind,
    pub subject: EntityId,
    name: Named,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Named {
    One(String),
    Link(String, String),
}

impl Line {
    fn new(before: &Project, after: &Project, step: &Step) -> Self {
        // Ce qui est supprimé n'existe plus que dans l'ancien projet.
        let system = |id: SystemId| {
            let found = after.system(id).or_else(|| before.system(id));
            found.map_or_else(String::new, |s| s.name.clone())
        };
        let name = match after.get(step.subject).or_else(|| before.get(step.subject)) {
            Some(Entity::System(system)) => Named::One(system.name),
            Some(Entity::Class(class)) => Named::One(class.name),
            Some(Entity::Dependency(link)) => Named::Link(system(link.from), system(link.to)),
            _ => Named::One(String::new()),
        };
        Self {
            kind: step.kind,
            subject: step.subject,
            name,
        }
    }

    pub fn text(&self, lang: Lang) -> String {
        match &self.name {
            Named::One(name) => display_name(lang, name),
            Named::Link(from, to) => {
                format!("{} → {}", display_name(lang, from), display_name(lang, to))
            }
        }
    }
}

/// Ce qui sépare deux versions du projet, calculé hors du fil de l'interface.
pub struct Story {
    /// Époque de la session où le projet est arrivé.
    pub epoch: u64,
    pub diff: ProjectDiff,
    steps: Vec<Step>,
    lines: Vec<Line>,
    /// Le projet d'où part le récit.
    before: Project,
    /// Il part du début de la transaction, pas de ce qui était affiché.
    pub from_base: bool,
}

impl Story {
    pub fn new(epoch: u64, before: Project, after: &Project, from_base: bool) -> Self {
        let steps = story(&before, after);
        Self {
            epoch,
            diff: ProjectDiff::between(&before, after),
            lines: steps
                .iter()
                .map(|step| Line::new(&before, after, step))
                .collect(),
            steps,
            before,
            from_base,
        }
    }
}

/// Le projet que l'on vient de remplacer, tel qu'il était affiché.
pub struct Previous {
    pub workspace: Workspace,
    /// Le même, avec ce que la transaction ouverte avait supprimé.
    pub with_removed: Option<Box<Project>>,
    pub marks: HashMap<EntityId, ChangeMark>,
}

impl Previous {
    fn project(&self) -> &Project {
        let removed = self.with_removed.as_deref();
        removed.unwrap_or_else(|| self.workspace.project())
    }
}

/// D'où viennent les changements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    /// On sait qu'une IA y a écrit.
    pub ai: bool,
    /// Dans une transaction, ce qui est supprimé reste montré, marqué comme tel.
    pub in_transaction: bool,
}

enum Display {
    /// L'ancien projet, en attendant de savoir quoi rejouer : jamais d'éclair du résultat.
    Waiting(Box<Previous>),
    Playing(Box<Project>),
    /// Le vrai projet.
    Result,
}

/// Ce qui vient de se passer.
#[derive(Clone, Debug, PartialEq)]
pub enum Beat {
    /// La suite se passe dans ce graphe.
    Turn(SystemId),
    Played(Box<Step>),
    /// Tout est à jour. `first` : pour la première fois de cette lecture.
    Finished {
        first: bool,
    },
    /// La barre s'efface.
    Closed,
}

/// Ce que devient un récit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// Il se rejoue, ou la barre l'a déjà annoncé.
    Shown,
    /// Rien ne le montre : il reste à l'annoncer.
    Silent(ProjectDiff),
}

struct Run {
    display: Display,
    origin: Origin,
    /// Premier récit qui part de ce qui est affiché ; un plus ancien est déjà dépassé.
    since: u64,
    /// Dernier récit attendu.
    until: u64,
    told: Option<u64>,
    marks: HashMap<EntityId, ChangeMark>,
    lines: Vec<Line>,
    /// Lignes déjà faites.
    at: usize,
    queue: VecDeque<Step>,
    /// Écart entre deux étapes à vitesse normale, fixé à l'arrivée de chaque lot.
    pace: f64,
    next: Option<f64>,
    turned: bool,
    paused: bool,
    following: bool,
    waiting_since: Option<f64>,
    ended: Option<f64>,
    closed: bool,
    finished_once: bool,
    diff: ProjectDiff,
}

impl Run {
    fn new(display: Display, origin: Origin, since: u64) -> Self {
        Self {
            display,
            origin,
            since,
            until: since,
            told: None,
            marks: HashMap::new(),
            lines: Vec::new(),
            at: 0,
            queue: VecDeque::new(),
            pace: STEP,
            next: None,
            turned: false,
            paused: false,
            following: true,
            waiting_since: None,
            ended: None,
            closed: false,
            finished_once: false,
            diff: ProjectDiff::default(),
        }
    }

    fn is_result(&self) -> bool {
        matches!(self.display, Display::Result)
    }

    /// Un récit est encore en route.
    fn is_owed(&self) -> bool {
        self.told.is_none_or(|told| told < self.until)
    }

    /// Les marques de la transaction telles qu'elles seront à la fin, étape par étape.
    fn play(&mut self, step: &Step) {
        let Display::Playing(project) = &mut self.display else {
            return;
        };
        if !self.origin.in_transaction {
            project.apply(&step.changes);
            return;
        }
        let added = |marks: &HashMap<_, _>, change: &Change| {
            let mark = change.entity_id().and_then(|id| marks.get(&id));
            mark == Some(&ChangeMark::Added)
        };
        // Créé puis supprimé dans la transaction : il n'en reste rien.
        let vanishes = step.changes.0.iter().any(|c| added(&self.marks, c));
        if step.kind == StepKind::Removed && !vanishes {
            let ids = step.changes.0.iter().filter_map(Change::entity_id);
            self.marks.extend(ids.map(|id| (id, ChangeMark::Removed)));
            return;
        }
        project.apply(&step.changes);
        for change in &step.changes.0 {
            let Some(id) = change.entity_id() else {
                continue;
            };
            match (&change.before, &change.after) {
                (_, None) => drop(self.marks.remove(&id)),
                // Supprimé plus tôt dans la transaction, puis rétabli.
                (None, Some(_)) if self.marks.get(&id) == Some(&ChangeMark::Removed) => {
                    self.marks.remove(&id);
                }
                (None, Some(_)) => drop(self.marks.insert(id, ChangeMark::Added)),
                (Some(_), Some(_)) => {
                    self.marks.entry(id).or_insert(ChangeMark::Modified);
                }
            }
        }
        let removed = |(id, mark): (&EntityId, &ChangeMark)| {
            (*mark == ChangeMark::Removed)
                .then(|| project.get(*id))
                .flatten()
        };
        // Un élément gardé pour mémoire peut perdre ce qui le portait : plus aucun, alors, le temps
        // de la lecture, plutôt qu'un projet que l'on ne pourrait plus parcourir.
        let ghosts: Vec<_> = self.marks.iter().filter_map(removed).collect();
        if !ghosts.is_empty() && !project.is_valid() {
            project.apply(&ChangeSet(
                ghosts.into_iter().map(Change::deleted).collect(),
            ));
        }
    }

    /// Graphe où se passe la suite, s'il vaut la peine d'y aller : un aller-retour pour une seule
    /// étape donnerait le tournis.
    fn destination(&self, open: SystemId) -> Option<SystemId> {
        let Display::Playing(project) = &self.display else {
            return None;
        };
        let mut ahead = self.queue.iter().take(HORIZON).map(|step| step.graph);
        let next = ahead.next()?;
        let back_soon = ahead.any(|graph| graph == open);
        (next != open && !back_soon && project.system(next).is_some()).then_some(next)
    }

    fn end(&mut self, now: f64) {
        self.display = Display::Result;
        self.queue.clear();
        self.at = self.lines.len();
        self.next = None;
        self.paused = false;
        self.ended = Some(now);
    }
}

#[derive(Default)]
pub struct Live {
    run: Option<Run>,
    speed: Speed,
    revision: u64,
}

impl Live {
    /// Garde à l'écran le projet remplacé, en attendant le récit de l'époque `since` (et des
    /// suivantes, jusqu'à `until`). Pendant une lecture, ces récits la prolongeront.
    pub fn hold(&mut self, previous: Previous, origin: Origin, since: u64, until: u64) {
        self.revision += 1;
        match &mut self.run {
            Some(run) if !run.is_result() => {
                run.until = until;
                run.origin = origin;
            }
            run => {
                // La barre est encore là : la même lecture continue.
                let mut previous = previous;
                let marks = std::mem::take(&mut previous.marks);
                let waiting = Display::Waiting(Box::new(previous));
                let mut next = match run.take().filter(|run| !run.closed) {
                    Some(run) => run,
                    None => Run::new(Display::Result, origin, since),
                };
                next.display = waiting;
                next.origin = origin;
                (next.since, next.until) = (since, until);
                next.marks = marks;
                next.ended = None;
                next.waiting_since = None;
                *run = Some(next);
            }
        }
    }

    /// Rejoue ce récit, à la suite de ce qui est en cours.
    pub fn tell(&mut self, story: Story, now: f64) -> Told {
        let Some(run) = self.run.as_mut().filter(|run| !run.closed) else {
            // Rien ne se rejoue, mais la liste reste à lire.
            let origin = Origin {
                ai: false,
                in_transaction: false,
            };
            let mut run = Run::new(Display::Result, origin, story.epoch);
            run.at = story.lines.len();
            run.lines = story.lines;
            run.closed = true;
            self.run = Some(run);
            self.revision += 1;
            return Told::Silent(story.diff);
        };
        self.revision += 1;
        run.diff.then(&story.diff);
        let count = story.lines.len();
        if run.is_result() || story.epoch < run.since {
            run.lines.splice(run.at..run.at, story.lines);
            run.at += count;
            return Told::Shown;
        }
        run.told = Some(story.epoch);
        let announced = !run.lines.is_empty();
        run.lines.extend(story.lines);
        if run.queue.len() + count > MOST_STEPS {
            run.end(now);
            run.closed = !announced;
            return if announced {
                Told::Shown
            } else {
                Told::Silent(run.diff.clone())
            };
        }
        if let Display::Waiting(previous) = &mut run.display {
            let shown = previous.with_removed.take().filter(|_| !story.from_base);
            if story.from_base {
                run.marks.clear();
            }
            run.display = Display::Playing(shown.unwrap_or_else(|| Box::new(story.before)));
        }
        if run.queue.is_empty() {
            run.turned = false;
            run.next = Some(now + if announced { REOPENING } else { OPENING });
        }
        run.queue.extend(story.steps);
        run.pace = STEP.min(PATIENCE / run.queue.len().max(1) as f64);
        Told::Shown
    }

    /// Joue ce qui est dû. `held` : un geste ou une fenêtre demande que rien ne bouge. `open` : le
    /// graphe ouvert.
    pub fn advance(&mut self, now: f64, held: bool, open: SystemId) -> Vec<Beat> {
        let mut beats = Vec::new();
        let delay = self.delay();
        let Some(run) = &mut self.run else {
            return beats;
        };
        match run.display {
            Display::Waiting(_) => {
                if now - *run.waiting_since.get_or_insert(now) > STORY_PATIENCE {
                    run.end(now);
                }
                return beats;
            }
            Display::Result => {
                if !run.closed && run.ended.is_none_or(|end| now >= end + LINGER) {
                    run.closed = true;
                    beats.push(Beat::Closed);
                }
                return beats;
            }
            Display::Playing(_) => {}
        }
        if run.paused {
            return beats;
        }
        if held {
            run.next = Some(now + delay);
            return beats;
        }
        let mut open = open;
        let mut next = *run.next.get_or_insert(now + delay);
        loop {
            if run.queue.is_empty() {
                if !run.is_owed() {
                    run.end(now);
                    let first = !std::mem::replace(&mut run.finished_once, true);
                    beats.push(Beat::Finished { first });
                }
                break;
            }
            // Le graphe s'ouvre un peu avant : on voit arriver ce qui s'y pose.
            if !run.turned && now >= next - delay / 2.0 {
                run.turned = true;
                if let Some(graph) = run.destination(open).filter(|_| run.following) {
                    open = graph;
                    beats.push(Beat::Turn(graph));
                }
            }
            if now < next {
                break;
            }
            if let Some(step) = run.queue.pop_front() {
                run.play(&step);
                self.revision += 1;
                run.at += 1;
                beats.push(Beat::Played(Box::new(step)));
            }
            next += delay;
            run.turned = false;
        }
        if run.next.is_some() {
            run.next = Some(next);
        }
        beats
    }

    /// Dans combien de secondes il se passera quelque chose. `None` : rien n'est prévu.
    pub fn wait(&self, now: f64, held: bool) -> Option<f64> {
        let run = self.run.as_ref()?;
        let at = match run.display {
            Display::Waiting(_) => run.waiting_since.map(|since| since + STORY_PATIENCE),
            Display::Result => run.ended.filter(|_| !run.closed).map(|end| end + LINGER),
            Display::Playing(_) if run.paused || held || run.queue.is_empty() => None,
            Display::Playing(_) => run.next.map(|next| {
                let early = run.following && !run.turned;
                if early {
                    next - self.delay() / 2.0
                } else {
                    next
                }
            }),
        };
        at.map(|at| (at - now).max(0.0))
    }

    fn delay(&self) -> f64 {
        let pace = self.run.as_ref().map_or(STEP, |run| run.pace);
        pace / self.speed.factor()
    }

    /// Ce qui reste à voir arriver dans ce graphe, si la vue suit.
    pub fn coming(&self, graph: SystemId) -> impl Iterator<Item = &Step> {
        let run = self.run.iter().filter(|run| run.following);
        run.flat_map(|run| &run.queue)
            .filter(move |step| step.graph == graph && step.kind != StepKind::Removed)
    }

    /// Va au résultat. `None` si l'on y est déjà ; sinon le nombre d'étapes passées.
    pub fn skip(&mut self, now: f64) -> Option<usize> {
        let run = self.run.as_mut().filter(|run| !run.is_result())?;
        // Pas encore de récit : on ne sait pas combien.
        let waiting = matches!(run.display, Display::Waiting(_));
        let left = if waiting { MOST_STEPS } else { run.queue.len() };
        run.end(now);
        run.finished_once = true;
        Some(left)
    }

    /// Oublie tout : on est parti voir une autre version.
    pub fn forget(&mut self) {
        self.run = None;
    }

    pub fn set_speed(&mut self, speed: Speed, now: f64) {
        if self.speed == speed {
            return;
        }
        self.speed = speed;
        let soonest = now + self.delay();
        if let Some(next) = self.run.as_mut().and_then(|run| run.next.as_mut()) {
            *next = next.min(soonest);
        }
    }

    pub fn speed(&self) -> Speed {
        self.speed
    }

    pub fn set_paused(&mut self, paused: bool, now: f64) {
        if let Some(run) = self.playing_mut()
            && run.paused != paused
        {
            run.paused = paused;
            // Reprendre se voit tout de suite.
            run.next = Some(now);
        }
    }

    pub fn set_following(&mut self, following: bool) {
        if let Some(run) = self.playing_mut() {
            run.following = following;
            run.turned &= !following;
        }
    }

    fn playing_mut(&mut self) -> Option<&mut Run> {
        self.run.as_mut().filter(|run| !run.is_result())
    }

    /// Le projet à montrer à la place du vrai.
    pub fn project(&self) -> Option<&Project> {
        match &self.run.as_ref()?.display {
            Display::Waiting(previous) => Some(previous.project()),
            Display::Playing(project) => Some(project),
            Display::Result => None,
        }
    }

    /// Change avec le projet montré.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Ce qui en est marqué, comme dans une relecture.
    pub fn marks(&self) -> Option<&HashMap<EntityId, ChangeMark>> {
        self.project()?;
        self.run.as_ref().map(|run| &run.marks)
    }

    /// Montré pour mémoire dans la lecture : la transaction l'a supprimé.
    pub fn is_removed(&self, id: EntityId) -> bool {
        let mark = self.marks().and_then(|marks| marks.get(&id));
        mark == Some(&ChangeMark::Removed)
    }

    pub fn is_playing(&self) -> bool {
        self.project().is_some()
    }

    pub fn is_paused(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.paused)
    }

    pub fn is_following(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.following)
    }

    /// La barre a quelque chose à dire.
    pub fn has_bar(&self) -> bool {
        let shows = |run: &&Run| !run.closed && !run.lines.is_empty();
        self.run.as_ref().filter(shows).is_some()
    }

    pub fn is_by_ai(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.origin.ai)
    }

    /// Les derniers changements reçus, dans l'ordre : `done` d'entre eux sont faits.
    pub fn lines(&self) -> &[Line] {
        self.run.as_ref().map_or(&[], |run| &run.lines)
    }

    pub fn done(&self) -> usize {
        self.run.as_ref().map_or(0, |run| run.at)
    }

    /// Tout ce que cette lecture a changé.
    pub fn diff(&self) -> Option<&ProjectDiff> {
        self.run.as_ref().map(|run| &run.diff)
    }

    /// Prochaine étape, pour la montrer quand la vue se remet à suivre.
    pub fn next_graph(&self) -> Option<SystemId> {
        let step = self.run.as_ref()?.queue.front()?;
        self.project()?.system(step.graph).map(|s| s.id)
    }

    /// Cette commande a été préparée sur la scène, et le vrai projet `real` dit autre chose de ce
    /// qu'elle touche : l'appliquer écraserait, ou supprimerait, ce qu'on n'a pas encore vu.
    pub fn is_outdated(&self, command: &Command, real: &Project) -> bool {
        let Some(scene) = self.project() else {
            return false;
        };
        match command {
            Command::Batch(commands) => commands.iter().any(|c| self.is_outdated(c, real)),
            Command::Update(entity) => scene.get(entity.id()) != real.get(entity.id()),
            Command::MoveNodes(moves) => {
                (moves.iter()).any(|(node, _)| real.get((*node).into()).is_none())
            }
            Command::Delete(ids) => {
                let coming = |id: EntityId| {
                    let queue = self.run.iter().flat_map(|run| &run.queue);
                    let mut steps = queue.map(|step| (step.subject, step.graph));
                    steps.any(|(subject, graph)| match id {
                        EntityId::System(system) => {
                            subject == id || real.is_ancestor_or_self(system, graph)
                        }
                        _ => subject == id,
                    })
                };
                let waiting = matches!(
                    self.run.as_ref().map(|run| &run.display),
                    Some(Display::Waiting(_))
                );
                waiting || ids.iter().any(|id| real.get(*id).is_none() || coming(*id))
            }
            Command::Create(_) | Command::SetMetadata { .. } => false,
        }
    }
}

/// Où se passe cette étape dans son graphe, si elle porte sur un nœud.
pub fn place_of(step: &Step) -> Option<Position> {
    let of = |change: &Change| match change.after.as_ref().or(change.before.as_ref())? {
        Entity::System(e) if step.subject == EntityId::System(e.id) => Some(e.position),
        Entity::Class(e) if step.subject == EntityId::Class(e.id) => Some(e.position),
        _ => None,
    };
    step.changes.0.iter().find_map(of)
}

#[cfg(test)]
mod tests;
