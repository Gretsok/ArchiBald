//! Relecture avant d'écrire dans la version principale : appliquer une transaction, ou annuler un
//! commit de l'historique. Logique seule ; l'affichage est dans `review_dialog`.

use crate::session::{
    backend::ReviewedTransaction,
    worker::{MergeToApply, ReviewSnapshots},
};
use archibald_core::{
    Change, ChangeSet, Conflict, ConflictKind, Entity, EntityId, Project, Resolution, Resolutions,
    SystemId, merge,
};
use archibald_export::{ChangeLine, describe_changes, path_label};
use archibald_i18n::Lang;
use archibald_store::{LoggedCommit, ProjectAtRevision, Transaction, TransactionId};
use serde_json::Value;
use std::collections::HashMap;

/// Ce que l'on relit.
#[derive(Clone, Debug, PartialEq)]
pub enum ReviewSubject {
    Transaction(TransactionId),
    /// Annuler ce commit : fusionner son inverse.
    Revert(Box<LoggedCommit>),
}

impl ReviewSubject {
    pub fn transaction(&self) -> Option<TransactionId> {
        match self {
            Self::Transaction(id) => Some(*id),
            Self::Revert(_) => None,
        }
    }
}

/// Changements d'un même système, sous son chemin.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemChanges {
    pub title: String,
    pub lines: Vec<ChangeLine>,
}

pub struct Review {
    main: ProjectAtRevision,
    transaction: Option<Transaction>,
    changes: ChangeSet,
    pub groups: Vec<SystemChanges>,
    /// Conflits rencontrés, réglés ou non.
    conflicts: Vec<Conflict>,
    unresolved: Vec<EntityId>,
    resolutions: Resolutions,
    merged: Option<ChangeSet>,
    /// Changements que la fusion n'a pas pu reprendre, sans qu'on les ait refusés un par un.
    dropped_count: usize,
}

impl Review {
    /// `previous` : choix de la relecture précédente du même sujet (`kept_choices`). Un choix y
    /// est repris seulement si le conflit est resté exactement le même.
    pub fn new(
        subject: &ReviewSubject,
        data: ReviewSnapshots,
        previous: &[(Conflict, Resolution)],
        lang: Lang,
    ) -> Option<Self> {
        let ReviewSnapshots { main, transaction } = data;
        let (changes, transaction, groups) = match (subject, transaction) {
            (ReviewSubject::Transaction(_), Some(snapshot)) => {
                let groups =
                    group_by_system(&snapshot.base, &snapshot.project, &snapshot.changes, lang);
                (snapshot.changes, Some(snapshot.transaction), groups)
            }
            (ReviewSubject::Revert(commit), _) => {
                let changes = commit.changes.inverse();
                let mut after = main.project.clone();
                after.apply(&changes);
                // Ce qui suit le commit peut rendre son inverse incohérent : la fusion en fera des
                // conflits, et les noms actuels suffisent à le décrire.
                let after = if after.is_valid() {
                    &after
                } else {
                    &main.project
                };
                let groups = group_by_system(&main.project, after, &changes, lang);
                (changes, None, groups)
            }
            (ReviewSubject::Transaction(_), None) => return None,
        };
        let mut review = Self {
            main,
            transaction,
            changes,
            groups,
            conflicts: Vec::new(),
            unresolved: Vec::new(),
            resolutions: Resolutions::new(),
            merged: None,
            dropped_count: 0,
        };
        review.merge();
        for (old, choice) in previous {
            if review.conflicts.contains(old) {
                review.choose(old.entity, *choice);
            }
        }
        Some(review)
    }

    pub fn transaction(&self) -> Option<&Transaction> {
        self.transaction.as_ref()
    }

    pub fn main(&self) -> &Project {
        &self.main.project
    }

    pub fn change_count(&self) -> usize {
        self.groups.iter().map(|g| g.lines.len()).sum()
    }

    /// Vrai si l'un des deux côtés a avancé depuis la lecture.
    pub fn is_outdated(&self, main: i64, transactions: &[Transaction]) -> bool {
        let moved = self.transaction.as_ref().is_some_and(|reviewed| {
            let now = transactions.iter().find(|t| t.id == reviewed.id);
            now.is_some_and(|t| t.commits > reviewed.commits)
        });
        moved || main > self.main.revision.number
    }

    /// Chaque conflit et le choix fait, s'il y en a un.
    pub fn choices(&self) -> impl Iterator<Item = (&Conflict, Option<Resolution>)> {
        self.conflicts.iter().map(|conflict| {
            let resolved = !self.unresolved.contains(&conflict.entity);
            let choice = self.resolutions.get(&conflict.entity).copied();
            (conflict, choice.filter(|_| resolved))
        })
    }

    /// Les choix faits, à reprendre dans la relecture suivante.
    pub fn kept_choices(&self) -> Vec<(Conflict, Resolution)> {
        let chosen = self.choices().filter_map(|(c, r)| Some((c.clone(), r?)));
        chosen.collect()
    }

    pub fn unresolved_count(&self) -> usize {
        self.unresolved.len()
    }

    /// Changements écartés en conséquence d'un choix, quand tout est réglé.
    pub fn dropped_count(&self) -> usize {
        self.dropped_count
    }

    pub fn choose(&mut self, entity: EntityId, resolution: Resolution) {
        self.resolutions.insert(entity, resolution);
        self.merge();
    }

    fn merge(&mut self) {
        let merged = merge(&self.main.project, &self.changes, &self.resolutions);
        let left = match merged {
            Ok(merged) => {
                self.merged = Some(merged);
                Vec::new()
            }
            Err(conflicts) => {
                self.merged = None;
                conflicts
            }
        };
        self.unresolved = left.iter().map(|c| c.entity).collect();
        for conflict in left {
            // Un choix peut en rendre un autre impossible : il redevient une question.
            self.resolutions.remove(&conflict.entity);
            match self
                .conflicts
                .iter_mut()
                .find(|c| c.entity == conflict.entity)
            {
                Some(known) => *known = conflict,
                None => self.conflicts.push(conflict),
            }
        }
        // Les conséquences d'un choix abandonné n'ont plus lieu d'être affichées.
        let (resolutions, unresolved) = (&self.resolutions, &self.unresolved);
        self.conflicts
            .retain(|c| resolutions.contains_key(&c.entity) || unresolved.contains(&c.entity));
        self.dropped_count = self.compute_dropped_count();
    }

    fn compute_dropped_count(&self) -> usize {
        let Some(merged) = &self.merged else {
            return 0;
        };
        let mut result = self.main.project.clone();
        result.apply(merged);
        let wanted = self.changes.net_effect();
        let dropped = wanted.0.iter().filter(|change| {
            let Some(entity) = change.after.as_ref().or(change.before.as_ref()) else {
                return false;
            };
            let refused = self.resolutions.get(&entity.id()) == Some(&Resolution::KeepTarget);
            !refused && !is_applied(change, result.entity(entity.id()).as_ref())
        });
        dropped.count()
    }

    /// Ce qui sera écrit, quand tout est réglé.
    pub fn merge_to_apply(&self, message: String) -> Option<MergeToApply> {
        let transaction = self.transaction.as_ref().map(|t| ReviewedTransaction {
            id: t.id,
            commits: t.commits,
        });
        Some(MergeToApply {
            transaction,
            expected: self.main.revision,
            merged: self.merged.clone()?,
            message,
        })
    }
}

/// Vrai si le résultat contient ce que voulait ce changement.
fn is_applied(change: &Change, result: Option<&Entity>) -> bool {
    match (&change.before, &change.after, result) {
        (_, None, result) => result.is_none(),
        (_, Some(_), None) => false,
        (None, Some(_), Some(_)) => true,
        (Some(before), Some(after), Some(result)) => {
            // Champ par champ : la version principale a pu changer les autres.
            let value = |entity: &Entity| serde_json::to_value(entity).unwrap_or_default();
            are_fields_applied(&value(before), &value(after), &value(result))
        }
    }
}

fn are_fields_applied(before: &Value, after: &Value, result: &Value) -> bool {
    if before == after || after == result {
        return true;
    }
    let (Value::Object(old), Value::Object(new)) = (before, after) else {
        return false;
    };
    let keys = old.keys().chain(new.keys());
    // La fusion renumérote : la place dans la liste n'est pas une information perdue.
    keys.filter(|key| *key != "order")
        .all(|key| are_fields_applied(&before[key], &after[key], &result[key]))
}

/// Vrai si l'élément contesté a un contenu, que le choix garde ou emporte avec lui.
pub fn has_contents(conflict: &Conflict) -> bool {
    conflict.kind == ConflictKind::DeletedInChanges
        && matches!(conflict.entity, EntityId::System(_) | EntityId::Class(_))
}

/// La transaction ne peut pas l'emporter quand le résultat enfreindrait une règle du modèle.
pub fn can_take_incoming(conflict: &Conflict) -> bool {
    !matches!(conflict.kind, ConflictKind::Invalid(_))
}

/// Lignes décrivant les changements, réunies par système dans l'ordre où ils apparaissent.
pub fn group_by_system(
    before: &Project,
    after: &Project,
    changes: &ChangeSet,
    lang: Lang,
) -> Vec<SystemChanges> {
    let home = |id| [after, before].into_iter().find_map(|p| system_of(p, id));
    let mut groups: Vec<SystemChanges> = Vec::new();
    let mut group_of = HashMap::new();
    for line in describe_changes(before, after, changes, lang) {
        let system = home(line.entity);
        let group = *group_of.entry(system).or_insert_with(|| {
            let found = |p: &&Project| system.is_some_and(|id| p.system(id).is_some());
            let title = match ([after, before].into_iter().find(found), system) {
                (Some(project), Some(id)) => path_label(project, id, lang),
                _ => archibald_export::display_name(lang, after.name()),
            };
            let lines = Vec::new();
            groups.push(SystemChanges { title, lines });
            groups.len() - 1
        });
        groups[group].lines.push(line);
    }
    groups
}

fn system_of(project: &Project, id: EntityId) -> Option<SystemId> {
    match project.entity(id)? {
        Entity::System(system) => Some(system.id),
        Entity::MetadataField(field) => Some(field.owner),
        Entity::MetadataValue(value) => Some(value.system),
        Entity::Dependency(dependency) => Some(dependency.from),
        Entity::Class(class) => Some(class.system),
        Entity::IoValue(value) => Some(value.owner),
        Entity::Attribute(_)
        | Entity::Method(_)
        | Entity::Parameter(_)
        | Entity::ReturnValue(_) => project
            .class(project.owning_class(id)?)
            .map(|class| class.system),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Class, Method, MethodId, Position, System};
    use archibald_store::{CommitId, Revision, Signature, TransactionSnapshot, TransactionStatus};

    const HERE: Revision = Revision {
        number: 4,
        updated_at_ms: 0,
    };

    fn project() -> (Project, SystemId, SystemId) {
        let mut project = Project::new("P");
        let a = System::new(Some(project.root()), "A", Position::default());
        let b = System::new(Some(project.root()), "B", Position::default());
        let ids = (a.id, b.id);
        project.apply(&ChangeSet(vec![Change::created(a), Change::created(b)]));
        (project, ids.0, ids.1)
    }

    fn rename(project: &mut Project, id: SystemId, name: &str) -> ChangeSet {
        let before = project.system(id).unwrap().clone();
        let after = System {
            name: name.into(),
            ..before.clone()
        };
        let changes = ChangeSet(vec![Change::updated(before, after)]);
        project.apply(&changes);
        changes
    }

    fn id() -> TransactionId {
        TransactionId(Default::default())
    }

    fn data(base: &Project, main: Project, changes: ChangeSet) -> ReviewSnapshots {
        let mut project = base.clone();
        project.apply(&changes);
        ReviewSnapshots {
            main: ProjectAtRevision {
                project: main,
                revision: HERE,
            },
            transaction: Some(TransactionSnapshot {
                transaction: Transaction {
                    id: id(),
                    signature: Signature::default(),
                    status: TransactionStatus::Open,
                    base: HERE,
                    commits: 1,
                    has_ai_commits: false,
                    created_at_ms: 0,
                    updated_at_ms: 0,
                },
                base: base.clone(),
                project,
                changes,
            }),
        }
    }

    #[test]
    fn a_clean_transaction_is_ready_and_grouped_by_system() {
        let (base, a, b) = project();
        let mut theirs = base.clone();
        let mut changes = rename(&mut theirs, a, "A2");
        changes.0.extend(rename(&mut theirs, b, "B2").0);
        let subject = ReviewSubject::Transaction(id());
        let data = data(&base, base.clone(), changes);
        let review = Review::new(&subject, data, &[], Lang::Fr).unwrap();
        assert_eq!(review.groups.len(), 2);
        assert_eq!(review.change_count(), 2);
        let application = review.merge_to_apply(String::new()).unwrap();
        assert_eq!(application.expected, HERE);
        assert_eq!(application.merged.0.len(), 2);
    }

    #[test]
    fn nothing_is_applied_until_every_conflict_is_settled() {
        let (base, a, _) = project();
        let changes = rename(&mut base.clone(), a, "Transaction");
        let mut main = base.clone();
        rename(&mut main, a, "Principale");
        let subject = ReviewSubject::Transaction(id());
        let fresh = || data(&base, main.clone(), changes.clone());
        let mut review = Review::new(&subject, fresh(), &[], Lang::Fr).unwrap();
        assert_eq!(review.unresolved_count(), 1);
        assert!(review.merge_to_apply(String::new()).is_none());

        review.choose(EntityId::System(a), Resolution::TakeIncoming);
        assert_eq!(review.unresolved_count(), 0);
        assert_eq!(review.choices().count(), 1, "the choice can be changed");
        let application = review.merge_to_apply(String::new()).unwrap();
        main.apply(&application.merged);
        assert_eq!(main.system(a).unwrap().name, "Transaction");

        review.choose(EntityId::System(a), Resolution::KeepTarget);
        let application = review.merge_to_apply(String::new()).unwrap();
        assert!(application.merged.is_empty());
    }

    #[test]
    fn a_choice_survives_a_refresh_only_if_the_conflict_is_the_same() {
        let (base, a, _) = project();
        let changes = rename(&mut base.clone(), a, "Transaction");
        let mut main = base.clone();
        rename(&mut main, a, "Principale");
        let subject = ReviewSubject::Transaction(id());
        let read = |main: &Project| data(&base, main.clone(), changes.clone());
        let mut review = Review::new(&subject, read(&main), &[], Lang::Fr).unwrap();
        review.choose(EntityId::System(a), Resolution::TakeIncoming);

        let same = Review::new(&subject, read(&main), &review.kept_choices(), Lang::Fr).unwrap();
        assert_eq!(same.unresolved_count(), 0);
        rename(&mut main, a, "Encore autre chose");
        let changed = Review::new(&subject, read(&main), &review.kept_choices(), Lang::Fr).unwrap();
        assert_eq!(changed.unresolved_count(), 1);
    }

    #[test]
    fn changes_lost_with_a_refused_element_are_counted() {
        // La transaction range C dans A ; la version principale a supprimé A.
        let (base, a, b) = project();
        let mut theirs = base.clone();
        let mut changes = rename(&mut theirs, a, "A2");
        let child = System::new(Some(a), "C", Position::default());
        changes.0.push(Change::created(child));
        changes.0.extend(rename(&mut theirs, b, "B2").0);
        let mut main = base.clone();
        let gone = main.system(a).unwrap().clone();
        main.apply(&ChangeSet(vec![Change::deleted(gone)]));
        let subject = ReviewSubject::Transaction(id());
        let data = data(&base, main, changes);
        let mut review = Review::new(&subject, data, &[], Lang::Fr).unwrap();
        assert_eq!(review.dropped_count(), 0, "nothing is decided yet");
        while let Some(entity) = review.unresolved.first().copied() {
            review.choose(entity, Resolution::KeepTarget);
        }
        assert_eq!(review.dropped_count(), 1, "C; A was refused, B is applied");
    }

    /// Supprimer un gros système d'un coup : la relecture doit rester immédiate.
    #[test]
    fn thousands_of_changes_are_described_at_once() {
        let mut after = Project::new("P");
        let before = after.clone();
        let mut all: Vec<Entity> = Vec::new();
        for s in 0..60 {
            let system = System::new(Some(after.root()), format!("S{s}"), Position::default());
            for c in 0..10 {
                let class = Class::new(system.id, format!("C{c}"), Position::default());
                let methods = (0..5).map(|order| Method {
                    id: MethodId::new(),
                    class: class.id,
                    name: format!("m{order}"),
                    description: String::new(),
                    order,
                    comment: String::new(),
                });
                all.extend(methods.map(Entity::from));
                all.push(class.into());
            }
            all.push(system.into());
        }
        let changes = ChangeSet(all.into_iter().rev().map(Change::created).collect());
        after.apply(&changes);
        let start = std::time::Instant::now();
        let groups = group_by_system(&before, &after, &changes, Lang::Fr);
        // Il faudrait des minutes si tout était comparé à tout.
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        assert_eq!(groups.len(), 60);
        assert!(groups.iter().all(|g| g.lines.len() == 11));
        let class = groups[0].lines.iter().find(|l| !l.details.is_empty());
        let methods = class.unwrap().details[0].after.clone().unwrap();
        assert_eq!(methods.split(", ").count(), 5, "members are folded");
    }

    #[test]
    fn a_combined_modification_is_not_lost() {
        let (base, a, _) = project();
        let changes = rename(&mut base.clone(), a, "Transaction");
        let mut main = base.clone();
        let before = main.system(a).unwrap().clone();
        let after = System {
            description: "Ailleurs".into(),
            ..before.clone()
        };
        main.apply(&ChangeSet(vec![Change::updated(before, after)]));
        let subject = ReviewSubject::Transaction(id());
        let data = data(&base, main, changes);
        let review = Review::new(&subject, data, &[], Lang::Fr).unwrap();
        assert!(review.merge_to_apply(String::new()).is_some());
        assert_eq!(review.dropped_count(), 0);
    }

    #[test]
    fn reverting_a_commit_merges_its_inverse() {
        let (mut main, a, b) = project();
        let changes = rename(&mut main, a, "Erreur");
        rename(&mut main, b, "Après");
        let commit = LoggedCommit {
            id: CommitId(Default::default()),
            signature: Signature::default(),
            created_at_ms: 0,
            revision: Some(2),
            transaction: None,
            includes_ai: false,
            changes,
        };
        let data = ReviewSnapshots {
            main: ProjectAtRevision {
                project: main.clone(),
                revision: HERE,
            },
            transaction: None,
        };
        let subject = ReviewSubject::Revert(Box::new(commit));
        let review = Review::new(&subject, data, &[], Lang::Fr).unwrap();
        let application = review.merge_to_apply("x".into()).unwrap();
        assert_eq!(application.transaction, None);
        main.apply(&application.merged);
        assert_eq!(main.system(a).unwrap().name, "A");
        assert_eq!(main.system(b).unwrap().name, "Après");
    }
}
