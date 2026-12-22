//! Lecture en direct : ce qu'une IA ou un autre poste a changé se rejoue pas à pas dans le graphe.
//!
//! Le vrai projet est déjà à jour quand la lecture commence : ceci n'est qu'un affichage en retard
//! sur lui. L'interrompre, le passer ou le perdre ne perd donc rien. Ce module ne connaît ni egui
//! ni l'horloge : on lui donne l'heure, il rend ce qui vient de se passer.

use crate::{diff::ProjectDiff, settings::ReplaySpeed};
use archibald_canvas::ChangeMark;
use archibald_core::{
    Change, ChangeSet, Command, Entity, EntityId, Position, Project, StoryStep, StoryStepKind,
    SystemId, Workspace, steps_between,
};
use archibald_export::display_name;
use archibald_i18n::Lang;
use std::collections::{HashMap, VecDeque};

/// Secondes entre deux étapes, à vitesse normale.
const STEP_GAP: f64 = 0.62;
/// Retard qu'un lot ne dépasse pas, à vitesse normale : l'écart entre deux étapes se resserre.
const LONGEST_BATCH: f64 = 20.0;
/// Au-delà, regarder n'apprend plus rien (import, réorganisation) : le résultat s'affiche.
const MAX_REPLAYED_STEPS: usize = 400;
/// Avant la première étape : le temps de voir que quelque chose commence.
const FIRST_BATCH_DELAY: f64 = 0.5;
/// Avant la première étape d'un lot qui suit de près le précédent.
const NEXT_BATCH_DELAY: f64 = 0.2;
/// Temps pendant lequel la barre reste après la dernière étape.
const BAR_LINGER: f64 = 2.5;
/// Sans lot au bout de ce temps, le résultat s'affiche : le graphe ne reste jamais en arrière.
const MAX_BATCH_WAIT: f64 = 5.0;
/// Étapes à venir regardées avant de changer de graphe.
const GRAPH_LOOKAHEAD: usize = 4;

/// Une étape, telle que la liste la montre. Le nom est retenu : l'élément peut avoir disparu depuis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedChange {
    pub kind: StoryStepKind,
    pub subject: EntityId,
    name: ChangeName,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ChangeName {
    Single(String),
    Dependency(String, String),
}

impl ListedChange {
    fn new(before: &Project, after: &Project, step: &StoryStep) -> Self {
        // Ce qui est supprimé n'existe plus que dans l'ancien projet.
        let system_name = |id: SystemId| {
            let found = after.system(id).or_else(|| before.system(id));
            found.map_or_else(String::new, |s| s.name.clone())
        };
        let find = |id| after.entity(id).or_else(|| before.entity(id));
        let name = match find(step.subject) {
            Some(Entity::System(system)) => ChangeName::Single(system.name),
            Some(Entity::Class(class)) => ChangeName::Single(class.name),
            Some(Entity::Dependency(link)) => {
                ChangeName::Dependency(system_name(link.from), system_name(link.to))
            }
            _ => ChangeName::Single(String::new()),
        };
        Self {
            kind: step.kind,
            subject: step.subject,
            name,
        }
    }

    pub fn display_name(&self, lang: Lang) -> String {
        match &self.name {
            ChangeName::Single(name) => display_name(lang, name),
            ChangeName::Dependency(from, to) => {
                format!("{} → {}", display_name(lang, from), display_name(lang, to))
            }
        }
    }
}

/// Ce qui sépare deux versions du projet, découpé en étapes. Calculé hors du fil de l'interface.
pub struct ChangeBatch {
    /// Époque de la session où le projet est arrivé.
    pub epoch: u64,
    pub diff: ProjectDiff,
    steps: Vec<StoryStep>,
    /// Les mêmes étapes, telles que la liste les montre.
    changes: Vec<ListedChange>,
    /// Le projet d'avant la première étape.
    before: Project,
    /// Le lot part du début de la transaction, pas de ce qui était affiché.
    pub from_base: bool,
}

impl ChangeBatch {
    pub fn new(epoch: u64, before: Project, after: &Project, from_base: bool) -> Self {
        let steps = steps_between(&before, after);
        let listed = |step| ListedChange::new(&before, after, step);
        Self {
            epoch,
            diff: ProjectDiff::between(&before, after),
            changes: steps.iter().map(listed).collect(),
            steps,
            before,
            from_base,
        }
    }
}

/// Le projet que l'on vient de remplacer, tel qu'il était affiché.
pub struct ReplacedProject {
    pub workspace: Workspace,
    /// Le même, avec ce que la transaction ouverte avait supprimé.
    pub with_removed: Option<Box<Project>>,
    pub marks: HashMap<EntityId, ChangeMark>,
}

/// D'où viennent les changements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChangeOrigin {
    /// On sait qu'une IA y a écrit.
    pub by_ai: bool,
    /// Dans une transaction, ce qui est supprimé reste montré, marqué comme tel.
    pub in_transaction: bool,
}

/// Ce que montre le graphe.
#[derive(Default)]
enum Scene {
    /// L'ancien projet, en attendant de savoir quoi rejouer : jamais d'éclair du résultat.
    AwaitingBatch(Box<ReplacedProject>),
    /// Une copie de l'ancien projet, où les étapes s'appliquent une à une.
    Playing(Box<Project>),
    #[default]
    ActualProject,
}

/// Ce qui vient de se passer dans la lecture.
#[derive(Clone, Debug, PartialEq)]
pub enum ReplayEvent {
    /// La suite se passe dans ce graphe.
    GraphChanged(SystemId),
    StepPlayed(Box<StoryStep>),
    /// Tout est à jour. `first_time` : faux si un lot suivant avait relancé la même lecture.
    Finished {
        first_time: bool,
    },
    BarClosed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BatchOutcome {
    /// Le lot se rejoue, ou la barre l'a déjà annoncé.
    Shown,
    /// Rien ne le montre : il reste à l'annoncer.
    Unannounced(ProjectDiff),
}

/// Une lecture, de l'arrivée du premier lot à l'effacement de la barre. Les lots qui arrivent
/// entre-temps la prolongent. Une fois la barre effacée, seule sa liste de changements sert encore.
#[derive(Default)]
struct Playback {
    scene: Scene,
    origin: ChangeOrigin,
    /// Premier lot qui part de ce qui est affiché ; un plus ancien est déjà dépassé.
    first_epoch: u64,
    /// Dernier lot attendu.
    last_epoch: u64,
    received_epoch: Option<u64>,
    marks: HashMap<EntityId, ChangeMark>,
    changes: Vec<ListedChange>,
    /// Combien de `changes` sont déjà visibles.
    played_count: usize,
    queue: VecDeque<StoryStep>,
    /// Écart entre deux étapes à vitesse normale, fixé à l'arrivée de chaque lot.
    step_gap: f64,
    next_step_at: Option<f64>,
    /// On a déjà décidé dans quel graphe montrer la prochaine étape.
    graph_chosen: bool,
    paused: bool,
    follows_changes: bool,
    waiting_since: Option<f64>,
    finished_at: Option<f64>,
    bar_open: bool,
    has_finished_once: bool,
    diff: ProjectDiff,
}

impl Playback {
    fn shows_actual_project(&self) -> bool {
        matches!(self.scene, Scene::ActualProject)
    }

    /// Un lot est encore en route.
    fn awaits_batch(&self) -> bool {
        let last = self.last_epoch;
        self.received_epoch.is_none_or(|received| received < last)
    }

    /// Applique l'étape à la scène. Dans une transaction, tient aussi les marques à jour, telles
    /// qu'elles seront à la fin : ce qui est supprimé reste montré, sinon le graphe changerait
    /// d'aspect au moment de rendre la main au vrai projet.
    fn apply_step(&mut self, step: &StoryStep) {
        let Scene::Playing(project) = &mut self.scene else {
            return;
        };
        if !self.origin.in_transaction {
            project.apply(&step.changes);
            return;
        }
        let changed_ids = || step.changes.0.iter().filter_map(Change::entity_id);
        // Créé puis supprimé dans la transaction : il n'en reste rien.
        let vanishes = changed_ids().any(|id| self.marks.get(&id) == Some(&ChangeMark::Added));
        if step.kind == StoryStepKind::Removed && !vanishes {
            let removed = changed_ids().map(|id| (id, ChangeMark::Removed));
            self.marks.extend(removed);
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
        // Un élément gardé pour mémoire peut perdre ce qui le portait : plus aucun, alors, le temps
        // de la lecture, plutôt qu'un projet que l'on ne pourrait plus parcourir.
        let removed = self
            .marks
            .iter()
            .filter(|(_, m)| **m == ChangeMark::Removed);
        let still_shown: Vec<_> = removed.filter_map(|(id, _)| project.entity(*id)).collect();
        if !still_shown.is_empty() && !project.is_valid() {
            let deletions = still_shown.into_iter().map(Change::deleted);
            project.apply(&ChangeSet(deletions.collect()));
        }
    }

    /// Graphe où se passe la suite, s'il vaut la peine d'y aller : un aller-retour pour une seule
    /// étape donnerait le tournis.
    fn next_graph_to_open(&self, open: SystemId) -> Option<SystemId> {
        let Scene::Playing(project) = &self.scene else {
            return None;
        };
        let ahead = self.queue.iter().take(GRAPH_LOOKAHEAD);
        let mut graphs = ahead.map(|step| step.graph);
        let next = graphs.next()?;
        let back_soon = graphs.any(|graph| graph == open);
        (next != open && !back_soon && project.system(next).is_some()).then_some(next)
    }

    fn finish(&mut self, now: f64) {
        self.scene = Scene::ActualProject;
        self.queue.clear();
        self.played_count = self.changes.len();
        self.next_step_at = None;
        self.paused = false;
        self.finished_at = Some(now);
    }
}

/// La lecture en direct. Au repos, elle montre le vrai projet et garde la dernière liste.
#[derive(Default)]
pub struct Replay {
    playback: Playback,
    speed: ReplaySpeed,
    scene_version: u64,
}

impl Replay {
    /// Garde à l'écran le projet remplacé, en attendant le lot de l'époque `first_epoch` (et des
    /// suivantes, jusqu'à `last_epoch`). Pendant une lecture, ces lots la prolongeront.
    pub fn hold_replaced_project(
        &mut self,
        mut replaced: ReplacedProject,
        origin: ChangeOrigin,
        first_epoch: u64,
        last_epoch: u64,
    ) {
        self.scene_version += 1;
        let playback = &mut self.playback;
        if playback.shows_actual_project() {
            // Barre encore là : la même lecture continue.
            if !playback.bar_open {
                *playback = Playback {
                    bar_open: true,
                    follows_changes: true,
                    ..Playback::default()
                };
            }
            playback.first_epoch = first_epoch;
            playback.marks = std::mem::take(&mut replaced.marks);
            playback.scene = Scene::AwaitingBatch(Box::new(replaced));
            playback.finished_at = None;
            playback.waiting_since = None;
        }
        playback.last_epoch = last_epoch;
        playback.origin = origin;
    }

    /// Rejoue ce lot, à la suite de ce qui est en cours.
    pub fn enqueue(&mut self, batch: ChangeBatch, now: f64) -> BatchOutcome {
        self.scene_version += 1;
        let playback = &mut self.playback;
        let count = batch.changes.len();
        if !playback.bar_open {
            // Rien ne se rejoue, mais la liste reste à lire.
            *playback = Playback {
                played_count: count,
                changes: batch.changes,
                ..Playback::default()
            };
            return BatchOutcome::Unannounced(batch.diff);
        }
        playback.diff.extend_with(&batch.diff);
        if playback.shows_actual_project() || batch.epoch < playback.first_epoch {
            let at = playback.played_count;
            playback.changes.splice(at..at, batch.changes);
            playback.played_count += count;
            return BatchOutcome::Shown;
        }
        playback.received_epoch = Some(batch.epoch);
        let announced = !playback.changes.is_empty();
        playback.changes.extend(batch.changes);
        if playback.queue.len() + count > MAX_REPLAYED_STEPS {
            playback.finish(now);
            playback.bar_open = announced;
            return if announced {
                BatchOutcome::Shown
            } else {
                BatchOutcome::Unannounced(playback.diff.clone())
            };
        }
        if let Scene::AwaitingBatch(replaced) = &mut playback.scene {
            let with_removed = replaced.with_removed.take().filter(|_| !batch.from_base);
            if batch.from_base {
                playback.marks.clear();
            }
            playback.scene = Scene::Playing(with_removed.unwrap_or_else(|| Box::new(batch.before)));
        }
        if playback.queue.is_empty() {
            let delay = if announced {
                NEXT_BATCH_DELAY
            } else {
                FIRST_BATCH_DELAY
            };
            playback.graph_chosen = false;
            playback.next_step_at = Some(now + delay);
        }
        playback.queue.extend(batch.steps);
        playback.step_gap = STEP_GAP.min(LONGEST_BATCH / playback.queue.len().max(1) as f64);
        BatchOutcome::Shown
    }

    /// Joue ce qui est dû. `held` : un geste ou une fenêtre demande que rien ne bouge. `open` : le
    /// graphe ouvert.
    pub fn play_due_steps(&mut self, now: f64, held: bool, mut open: SystemId) -> Vec<ReplayEvent> {
        let mut events = Vec::new();
        let delay = self.step_delay();
        let playback = &mut self.playback;
        match playback.scene {
            Scene::AwaitingBatch(_) => {
                if now - *playback.waiting_since.get_or_insert(now) > MAX_BATCH_WAIT {
                    playback.finish(now);
                }
                return events;
            }
            Scene::ActualProject => {
                let lingers = playback
                    .finished_at
                    .is_some_and(|end| now < end + BAR_LINGER);
                if playback.bar_open && !lingers {
                    playback.bar_open = false;
                    events.push(ReplayEvent::BarClosed);
                }
                return events;
            }
            Scene::Playing(_) => {}
        }
        if playback.paused {
            return events;
        }
        if held {
            playback.next_step_at = Some(now + delay);
            return events;
        }
        let mut next = *playback.next_step_at.get_or_insert(now + delay);
        loop {
            if playback.queue.is_empty() {
                if !playback.awaits_batch() {
                    playback.finish(now);
                    let first_time = !std::mem::replace(&mut playback.has_finished_once, true);
                    events.push(ReplayEvent::Finished { first_time });
                }
                break;
            }
            // Le graphe s'ouvre un peu avant : on voit arriver ce qui s'y pose.
            if !playback.graph_chosen && now >= next - delay / 2.0 {
                playback.graph_chosen = true;
                if playback.follows_changes
                    && let Some(graph) = playback.next_graph_to_open(open)
                {
                    open = graph;
                    events.push(ReplayEvent::GraphChanged(graph));
                }
            }
            if now < next {
                break;
            }
            if let Some(step) = playback.queue.pop_front() {
                playback.apply_step(&step);
                self.scene_version += 1;
                playback.played_count += 1;
                events.push(ReplayEvent::StepPlayed(Box::new(step)));
            }
            next += delay;
            playback.graph_chosen = false;
        }
        if playback.next_step_at.is_some() {
            playback.next_step_at = Some(next);
        }
        events
    }

    /// Dans combien de secondes il se passera quelque chose. `None` : rien n'est prévu, et
    /// l'interface peut rester au repos.
    pub fn seconds_until_next_event(&self, now: f64, held: bool) -> Option<f64> {
        let playback = &self.playback;
        let at = match playback.scene {
            Scene::AwaitingBatch(_) => playback.waiting_since? + MAX_BATCH_WAIT,
            Scene::ActualProject if !playback.bar_open => return None,
            Scene::ActualProject => playback.finished_at? + BAR_LINGER,
            Scene::Playing(_) if playback.paused || held || playback.queue.is_empty() => {
                return None;
            }
            // Le graphe à montrer se choisit à mi-chemin de l'étape.
            Scene::Playing(_) if playback.follows_changes && !playback.graph_chosen => {
                playback.next_step_at? - self.step_delay() / 2.0
            }
            Scene::Playing(_) => playback.next_step_at?,
        };
        Some((at - now).max(0.0))
    }

    /// Secondes entre deux étapes, à la vitesse choisie.
    fn step_delay(&self) -> f64 {
        self.playback.step_gap / self.speed.factor()
    }

    /// Ce qui reste à voir arriver dans ce graphe, si la vue suit.
    pub fn upcoming_steps_in(&self, graph: SystemId) -> impl Iterator<Item = &StoryStep> {
        let follows = self.playback.follows_changes;
        self.playback.queue.iter().filter(move |step| {
            follows && step.graph == graph && step.kind != StoryStepKind::Removed
        })
    }

    /// Va au résultat. `None` si l'on y est déjà ; sinon le nombre d'étapes passées.
    pub fn skip_to_result(&mut self, now: f64) -> Option<usize> {
        let playback = &mut self.playback;
        let left = match playback.scene {
            Scene::ActualProject => return None,
            // Pas encore de lot : on ne sait pas combien.
            Scene::AwaitingBatch(_) => MAX_REPLAYED_STEPS,
            Scene::Playing(_) => playback.queue.len(),
        };
        playback.finish(now);
        playback.has_finished_once = true;
        Some(left)
    }

    /// Oublie tout, liste comprise : on est parti voir une autre version.
    pub fn clear(&mut self) {
        self.playback = Playback::default();
    }

    pub fn set_speed(&mut self, speed: ReplaySpeed, now: f64) {
        if self.speed == speed {
            return;
        }
        self.speed = speed;
        let soonest = now + self.step_delay();
        if let Some(next) = &mut self.playback.next_step_at {
            *next = next.min(soonest);
        }
    }

    pub fn speed(&self) -> ReplaySpeed {
        self.speed
    }

    pub fn set_paused(&mut self, paused: bool, now: f64) {
        if self.is_playing() && self.playback.paused != paused {
            self.playback.paused = paused;
            // Reprendre se voit tout de suite.
            self.playback.next_step_at = Some(now);
        }
    }

    pub fn set_following(&mut self, following: bool) {
        if self.is_playing() {
            self.playback.follows_changes = following;
            self.playback.graph_chosen &= !following;
        }
    }

    /// Le projet à montrer à la place du vrai.
    pub fn scene(&self) -> Option<&Project> {
        match &self.playback.scene {
            Scene::AwaitingBatch(replaced) => {
                let with_removed = replaced.with_removed.as_deref();
                Some(with_removed.unwrap_or_else(|| replaced.workspace.project()))
            }
            Scene::Playing(project) => Some(project),
            Scene::ActualProject => None,
        }
    }

    /// Change avec la scène : sert de clé à ce qui en est déduit.
    pub fn scene_version(&self) -> u64 {
        self.scene_version
    }

    /// Ce qui est marqué dans la scène, comme dans une relecture.
    pub fn marks(&self) -> Option<&HashMap<EntityId, ChangeMark>> {
        self.is_playing().then_some(&self.playback.marks)
    }

    /// Montré pour mémoire dans la scène : la transaction l'a supprimé.
    pub fn is_removed(&self, id: EntityId) -> bool {
        self.is_playing() && self.playback.marks.get(&id) == Some(&ChangeMark::Removed)
    }

    pub fn is_playing(&self) -> bool {
        !self.playback.shows_actual_project()
    }

    pub fn is_paused(&self) -> bool {
        self.playback.paused
    }

    pub fn is_following(&self) -> bool {
        self.playback.follows_changes
    }

    /// La barre a quelque chose à dire.
    pub fn shows_bar(&self) -> bool {
        self.playback.bar_open && !self.playback.changes.is_empty()
    }

    pub fn is_by_ai(&self) -> bool {
        self.playback.origin.by_ai
    }

    /// Les derniers changements reçus, dans l'ordre ; les [`Self::played_count`] premiers sont
    /// déjà visibles.
    pub fn changes(&self) -> &[ListedChange] {
        &self.playback.changes
    }

    pub fn played_count(&self) -> usize {
        self.playback.played_count
    }

    /// Tout ce que cette lecture a changé.
    pub fn diff(&self) -> &ProjectDiff {
        &self.playback.diff
    }

    /// Graphe de la prochaine étape, pour l'ouvrir quand la vue se remet à suivre.
    pub fn next_step_graph(&self) -> Option<SystemId> {
        let graph = self.playback.queue.front()?.graph;
        self.scene()?.system(graph).map(|s| s.id)
    }

    /// Cette commande a été préparée sur la scène, et le vrai projet `actual` dit autre chose de ce
    /// qu'elle touche : l'appliquer écraserait, ou supprimerait, ce qu'on n'a pas encore vu.
    pub fn is_command_outdated(&self, command: &Command, actual: &Project) -> bool {
        let Some(scene) = self.scene() else {
            return false;
        };
        let is_gone = |id: EntityId| actual.entity(id).is_none();
        match command {
            Command::Batch(commands) => {
                (commands.iter()).any(|command| self.is_command_outdated(command, actual))
            }
            Command::Update(entity) => scene.entity(entity.id()) != actual.entity(entity.id()),
            Command::MoveNodes(moves) => moves.iter().any(|(node, _)| is_gone((*node).into())),
            Command::Delete(ids) => {
                let changes_soon = |id: EntityId| {
                    self.playback.queue.iter().any(|step| {
                        // Supprimer un système emporte ce qui va s'y passer.
                        step.subject == id
                            || matches!(id, EntityId::System(system)
                                if actual.is_ancestor_or_self(system, step.graph))
                    })
                };
                matches!(self.playback.scene, Scene::AwaitingBatch(_))
                    || ids.iter().any(|id| is_gone(*id) || changes_soon(*id))
            }
            Command::Create(_) | Command::SetMetadata { .. } => false,
        }
    }
}

/// Où se passe cette étape dans son graphe, si elle porte sur un nœud.
pub fn position_of_step(step: &StoryStep) -> Option<Position> {
    let position = |change: &Change| match change.after.as_ref().or(change.before.as_ref())? {
        Entity::System(e) if step.subject == EntityId::System(e.id) => Some(e.position),
        Entity::Class(e) if step.subject == EntityId::Class(e.id) => Some(e.position),
        _ => None,
    };
    step.changes.0.iter().find_map(position)
}

#[cfg(test)]
mod tests;
