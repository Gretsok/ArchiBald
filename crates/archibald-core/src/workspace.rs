use crate::{ChangeSet, Command, CommandError, Project, transaction};
use std::collections::VecDeque;

/// Étapes annulables conservées ; au-delà, la plus ancienne est oubliée.
const HISTORY_LIMIT: usize = 500;

/// Projet ouvert et son historique d'annulation.
#[derive(Clone, Debug)]
pub struct Workspace {
    project: Project,
    undo: VecDeque<ChangeSet>,
    redo: Vec<ChangeSet>,
}

impl Workspace {
    pub fn new(project: Project) -> Self {
        Self {
            project,
            undo: VecDeque::new(),
            redo: Vec::new(),
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Valide et applique. Le [`ChangeSet`] renvoyé est à persister ; vide si rien n'a changé
    /// (et dans ce cas aucune étape d'annulation n'est créée). En cas d'erreur, ni le projet ni
    /// l'historique ne changent.
    pub fn execute(&mut self, command: Command) -> Result<ChangeSet, CommandError> {
        let changes = transaction::execute_command(&mut self.project, command)?;
        if !changes.is_empty() {
            self.redo.clear();
            if self.undo.len() == HISTORY_LIMIT {
                self.undo.pop_front();
            }
            self.undo.push_back(changes.clone());
        }
        Ok(changes)
    }

    /// Annule la dernière étape ; le résultat est à persister.
    pub fn undo(&mut self) -> Option<ChangeSet> {
        let changes = self.undo.pop_back()?;
        let inverse = changes.inverse();
        self.project.apply(&inverse);
        self.redo.push(changes);
        Some(inverse)
    }

    pub fn redo(&mut self) -> Option<ChangeSet> {
        let changes = self.redo.pop()?;
        self.project.apply(&changes);
        self.undo.push_back(changes.clone());
        Some(changes)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Remplace le projet par une version relue en base. L'historique est vidé : il ne
    /// correspond plus à l'état courant.
    pub fn replace_project(&mut self, project: Project) {
        *self = Self::new(project);
    }
}
