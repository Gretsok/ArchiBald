//! Contrôles et comparaisons du projet, dans un fil à part : sur un grand projet, ils prendraient
//! plusieurs images à l'interface.
//!
//! Le fil tient sa propre copie du projet et suit les mêmes changements, ce qui évite de recopier
//! tout le projet à chaque modification.

use super::worker::InterfaceWaker;
use crate::{diff::ProjectDiff, replay::ChangeBatch};
use archibald_canvas::ChangeMark;
use archibald_core::{
    Change, ChangeSet, Diagnostic, Entity, EntityId, Project, SystemId, diagnose,
};
use archibald_export::{to_json, to_markdown};
use archibald_i18n::Lang;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

/// Marques d'une transaction, et le projet complété de ce qu'elle a supprimé.
pub(super) type TransactionMarks = (HashMap<EntityId, ChangeMark>, Option<Box<Project>>);

/// Ce que l'on sait du projet à une époque de la session.
#[derive(Default)]
pub struct Findings {
    pub epoch: u64,
    pub diagnostics: Vec<Diagnostic>,
    pub flagged: HashSet<EntityId>,
    /// Ce que la transaction ouverte a changé.
    pub marks: HashMap<EntityId, ChangeMark>,
    /// Le projet, complété de ce que la transaction a supprimé. `None` si elle n'a rien supprimé.
    pub with_removed: Option<Box<Project>>,
}

impl Findings {
    /// Les éléments supprimés depuis n'ont plus rien à montrer.
    pub(super) fn drop_missing_diagnostics(&mut self, project: &Project) {
        self.diagnostics
            .retain(|d| project.entity(d.target).is_some());
    }

    /// Suit une modification en attendant le prochain calcul : le graphe montre `with_removed`.
    pub(super) fn apply_changes(&mut self, changes: &ChangeSet) {
        let Some(with_removed) = &mut self.with_removed else {
            return;
        };
        with_removed.apply(changes);
        for entity in changes.0.iter().filter_map(|c| c.after.as_ref()) {
            // Rétabli, ou créé : ce n'est plus un élément supprimé.
            if self.marks.get(&entity.id()) == Some(&ChangeMark::Removed) {
                self.marks.remove(&entity.id());
            }
        }
    }

    /// Oublie ce qui ne vaut que pour la version quittée.
    pub(super) fn take_transaction_marks(&mut self) -> TransactionMarks {
        (std::mem::take(&mut self.marks), self.with_removed.take())
    }

    /// Ce calcul date d'avant les dernières modifications : le graphe garde ce qu'il montre, déjà
    /// tenu à jour par `follow`. Sinon un élément créé à l'instant disparaîtrait un moment.
    pub(super) fn keep_displayed_marks(&mut self, previous: &mut Self) {
        self.marks = std::mem::take(&mut previous.marks);
        self.with_removed = previous.with_removed.take();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Markdown,
    Json,
}

/// Ce que l'on exporte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportSpec {
    pub scope: SystemId,
    pub format: ExportFormat,
    pub lang: Lang,
}

/// Texte exporté, pour le projet d'une époque.
pub struct Exported {
    pub epoch: u64,
    pub spec: ExportSpec,
    pub text: String,
}

/// À quoi comparer un projet qui arrive, pour en rejouer les changements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Baseline {
    None,
    /// À la version précédente.
    PreviousVersion,
    /// Au point de départ de la transaction.
    TransactionBase,
}

pub(super) enum Job {
    Load {
        epoch: u64,
        project: Box<Project>,
        /// Le projet dont la transaction ouverte est partie.
        base: Option<Box<Project>>,
        /// Dire ce qui distingue ce projet d'un autre.
        baseline: Baseline,
    },
    Change {
        epoch: u64,
        changes: ChangeSet,
    },
    /// Écrire l'export du projet tel qu'il est à cette époque.
    Export {
        epoch: u64,
        spec: ExportSpec,
    },
}

pub(super) enum Report {
    Changed(Box<ChangeBatch>),
    Findings(Box<Findings>),
    Exported(Box<Exported>),
}

pub(super) fn spawn(wake: InterfaceWaker) -> (Sender<Job>, Receiver<Report>) {
    let (job_tx, job_rx) = channel();
    let (report_tx, report_rx) = channel();
    // Sans ce fil, le projet reste modifiable : seuls les points à revoir manquent.
    let _ = thread::Builder::new()
        .name("archibald-analysis".to_owned())
        .spawn(move || run_jobs(&job_rx, &report_tx, &wake));
    (job_tx, report_rx)
}

fn run_jobs(jobs: &Receiver<Job>, reports: &Sender<Report>, wake: &InterfaceWaker) {
    let mut project = None;
    let mut base = None;
    while let Ok(first) = jobs.recv() {
        let mut epoch = 0;
        // Un export seul ne demande pas de refaire les contrôles.
        let mut changed = false;
        // Ce qui s'est accumulé pendant le calcul précédent ne demande qu'un seul calcul.
        for job in std::iter::once(first).chain(jobs.try_iter()) {
            match job {
                Job::Load {
                    epoch: at,
                    project: new,
                    base: from,
                    baseline,
                } => {
                    let before = match baseline {
                        Baseline::None => None,
                        Baseline::PreviousVersion => project.take(),
                        Baseline::TransactionBase => from.as_deref().cloned(),
                    };
                    if let Some(before) = before {
                        let batch = ChangeBatch::new(
                            at,
                            before,
                            &new,
                            baseline == Baseline::TransactionBase,
                        );
                        let _ = reports.send(Report::Changed(Box::new(batch)));
                        // Les contrôles qui suivent peuvent durer : le graphe attend ces changements.
                        wake();
                    }
                    project = Some(*new);
                    base = from;
                    epoch = at;
                    changed = true;
                }
                Job::Change { epoch: at, changes } => {
                    if let Some(project) = &mut project {
                        project.apply(&changes);
                    }
                    epoch = at;
                    changed = true;
                }
                // Fait sans attendre la fin du lot : le projet est exactement celui de son époque.
                Job::Export { epoch: at, spec } => {
                    let Some(project) = &project else {
                        continue;
                    };
                    let text = write_export(project, spec);
                    let exported = Box::new(Exported {
                        epoch: at,
                        spec,
                        text,
                    });
                    if reports.send(Report::Exported(exported)).is_err() {
                        return;
                    }
                    wake();
                }
            }
        }
        let Some(project) = project.as_ref().filter(|_| changed) else {
            continue;
        };
        let findings = Box::new(compute_findings(project, base.as_deref(), epoch));
        if reports.send(Report::Findings(findings)).is_err() {
            return;
        }
        wake();
    }
}

fn write_export(project: &Project, spec: ExportSpec) -> String {
    match spec.format {
        ExportFormat::Markdown => to_markdown(project, spec.scope, spec.lang),
        ExportFormat::Json => to_json(project, spec.scope),
    }
}

fn compute_findings(project: &Project, base: Option<&Project>, epoch: u64) -> Findings {
    let diagnostics = diagnose(project);
    let mut flagged: HashSet<_> = diagnostics.iter().map(|d| d.target).collect();
    // Un membre signalé marque aussi sa classe, seule visible de loin.
    let classes = diagnostics
        .iter()
        .filter_map(|d| project.owning_class(d.target));
    flagged.extend(classes.map(EntityId::Class));
    let diff = base.map(|base| ProjectDiff::between(base, project));
    Findings {
        epoch,
        diagnostics,
        flagged,
        with_removed: base
            .zip(diff.as_ref())
            .and_then(|(base, diff)| restore_removed(base, project, diff))
            .map(Box::new),
        marks: diff.map_or_else(HashMap::new, marks_from_diff),
    }
}

/// Remet dans le projet ce que la transaction en a retiré. `None` s'il n'y a rien à remettre, ou si
/// le résultat n'est pas un projet que l'on peut parcourir sans risque.
fn restore_removed(base: &Project, project: &Project, diff: &ProjectDiff) -> Option<Project> {
    let pairs: HashSet<_> = project.dependencies().map(|d| (d.from, d.to)).collect();
    let removed: Vec<_> = diff
        .removed
        .iter()
        .filter_map(|id| base.entity(*id))
        // Supprimée puis refaite : une seule flèche suffit.
        .filter(|e| !matches!(e, Entity::Dependency(d) if pairs.contains(&(d.from, d.to))))
        .collect();
    let complete = |entities: &mut dyn Iterator<Item = &Entity>| {
        let mut completed = project.clone();
        completed.apply(&ChangeSet(entities.cloned().map(Change::created).collect()));
        completed.is_valid().then_some(completed)
    };
    if removed.is_empty() {
        return None;
    }
    // Une valeur retirée d'un système conservé semblerait toujours là ; et une valeur peut ne plus
    // convenir à un champ modifié depuis.
    let of_removed_system = |e: &&Entity| match e {
        Entity::MetadataValue(value) => project.system(value.system).is_none(),
        _ => true,
    };
    let structure = |e: &&Entity| !matches!(e, Entity::MetadataValue(_));
    complete(&mut removed.iter().filter(of_removed_system))
        .or_else(|| complete(&mut removed.iter().filter(structure)))
}

fn marks_from_diff(diff: ProjectDiff) -> HashMap<EntityId, ChangeMark> {
    let mark = |ids: Vec<EntityId>, mark| ids.into_iter().map(move |id| (id, mark));
    mark(diff.added, ChangeMark::Added)
        .chain(mark(diff.modified, ChangeMark::Modified))
        .chain(mark(diff.removed, ChangeMark::Removed))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Dependency, DependencyId, Position, System};
    use std::sync::Arc;

    #[test]
    fn follows_the_project_and_compares_with_the_transaction_base() {
        let base = Project::new("P");
        let mut project = base.clone();
        let mut add = |name: &str| {
            let system = System::new(Some(project.root()), name, Position::default());
            let id = EntityId::System(system.id);
            let changes = ChangeSet(vec![Change::created(system)]);
            project.apply(&changes);
            (id, changes)
        };
        let (jobs, reports) = spawn(Arc::new(|| {}));
        let load = |project: &Project, baseline| Job::Load {
            epoch: 0,
            project: Box::new(project.clone()),
            base: Some(Box::new(base.clone())),
            baseline,
        };
        jobs.send(load(&base, Baseline::None)).unwrap();
        let ((a, first), (b, second)) = (add("A"), add(""));
        for (epoch, changes) in [(1, first), (2, second)] {
            jobs.send(Job::Change { epoch, changes }).unwrap();
        }
        let findings = loop {
            match reports.recv().unwrap() {
                Report::Findings(f) if f.epoch == 2 => break f,
                Report::Findings(_) => {}
                Report::Changed(_) | Report::Exported(_) => panic!("nothing to announce"),
            }
        };
        assert_eq!(findings.marks[&a], ChangeMark::Added);
        assert!(findings.flagged.contains(&b), "it has no name");

        jobs.send(load(&base, Baseline::PreviousVersion)).unwrap();
        let Report::Changed(batch) = reports.recv().unwrap() else {
            panic!("the reload is announced first");
        };
        assert_eq!(batch.diff.removed.len(), 2);
    }

    #[test]
    fn the_export_is_written_from_the_followed_project() {
        let mut project = Project::new("P");
        let (jobs, reports) = spawn(Arc::new(|| {}));
        jobs.send(Job::Load {
            epoch: 0,
            project: Box::new(project.clone()),
            base: None,
            baseline: Baseline::None,
        })
        .unwrap();
        let system = System::new(Some(project.root()), "Paiement", Position::default());
        let changes = ChangeSet(vec![Change::created(system)]);
        project.apply(&changes);
        jobs.send(Job::Change { epoch: 1, changes }).unwrap();
        let spec = ExportSpec {
            scope: project.root(),
            format: ExportFormat::Markdown,
            lang: archibald_i18n::Lang::Fr,
        };
        jobs.send(Job::Export { epoch: 1, spec }).unwrap();
        let exported = loop {
            let report = reports.recv_timeout(std::time::Duration::from_secs(5));
            if let Report::Exported(exported) = report.unwrap() {
                break exported;
            }
        };
        assert_eq!((exported.epoch, exported.spec), (1, spec));
        assert!(exported.text.contains("Paiement"));
    }

    #[test]
    fn what_the_transaction_removed_is_still_shown() {
        let mut base = Project::new("P");
        let system = |project: &Project, name: &str| {
            System::new(Some(project.root()), name, Position::default())
        };
        let (a, b) = (system(&base, "A"), system(&base, "B"));
        let inner = System::new(Some(b.id), "B1", Position::default());
        let link = |from, to| Dependency {
            id: DependencyId::new(),
            from,
            to,
            description: String::new(),
            linked: Vec::new(),
        };
        let (kept, gone) = (link(a.id, b.id), link(b.id, a.id));
        let all: [Entity; 5] = [
            a.clone().into(),
            b.clone().into(),
            inner.clone().into(),
            kept.clone().into(),
            gone.clone().into(),
        ];
        base.apply(&ChangeSet(all.into_iter().map(Change::created).collect()));
        assert!(
            compute_findings(&base, Some(&base), 0)
                .with_removed
                .is_none()
        );

        // B disparaît avec son contenu.
        let mut project = base.clone();
        let delete = ChangeSet(vec![
            Change::deleted(kept.clone()),
            Change::deleted(gone.clone()),
            Change::deleted(inner.clone()),
            Change::deleted(b.clone()),
        ]);
        project.apply(&delete);
        let mut findings = compute_findings(&project, Some(&base), 1);
        assert_eq!(*findings.with_removed.clone().unwrap(), base);
        assert_eq!(findings.marks[&EntityId::System(b.id)], ChangeMark::Removed);

        // Rétabli : plus rien ne le dit supprimé, avant même le calcul suivant.
        findings.apply_changes(&delete.inverse());
        assert!(findings.marks.is_empty());

        // Une dépendance refaite entre les mêmes systèmes ne se dédouble pas.
        let mut project = base.clone();
        project.apply(&ChangeSet(vec![
            Change::deleted(kept),
            Change::created(link(a.id, b.id)),
        ]));
        assert!(
            compute_findings(&project, Some(&base), 2)
                .with_removed
                .is_none()
        );
    }
}
