//! Les fichiers que le système demande d'ouvrir.
//!
//! Sous Windows et Linux, un double-clic démarre l'application avec le fichier en argument : rien à
//! faire ici. macOS, lui, démarre l'application sans argument, ou garde celle qui tourne déjà, puis
//! lui envoie un événement. Cette crate le reçoit et range le fichier dans une file.

#[cfg(target_os = "macos")]
mod macos;

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// File partagée entre le système, qui y dépose des fichiers, et l'application, qui les ouvre.
#[derive(Clone, Default)]
pub struct OpenedFiles(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    files: VecDeque<PathBuf>,
    waker: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl OpenedFiles {
    /// La file que remplit le système. À appeler une fois, sur le fil principal et avant d'ouvrir la
    /// fenêtre : le fichier d'un double-clic arrive pendant le démarrage. Vide hors de macOS.
    pub fn from_system() -> Self {
        let files = Self::default();
        #[cfg(target_os = "macos")]
        macos::listen(files.clone());
        files
    }

    /// Dépose un fichier et réveille l'application.
    pub fn push(&self, file: PathBuf) {
        let mut state = self.state();
        state.files.push_back(file);
        let waker = state.waker.clone();
        // Relâché avant l'appel : l'application peut lire la file aussitôt.
        drop(state);
        if let Some(wake) = waker {
            wake();
        }
    }

    /// Le plus ancien fichier déposé, retiré de la file.
    pub fn take(&self) -> Option<PathBuf> {
        self.state().files.pop_front()
    }

    /// Appelé à chaque dépôt : une fenêtre au repos ne regarde pas la file d'elle-même.
    pub fn wake_with(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        self.state().waker = Some(waker);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn files_come_out_in_order_and_wake_the_application() {
        let files = OpenedFiles::default();
        files.push("avant.archibald".into());
        let wakes = Arc::new(AtomicUsize::new(0));
        let (count, seen) = (wakes.clone(), files.clone());
        files.wake_with(Arc::new(move || {
            // Lire la file pendant le réveil ne bloque pas.
            assert!(seen.state().files.len() > 1);
            count.fetch_add(1, Ordering::Relaxed);
        }));
        files.push("après.archibald".into());
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert_eq!(files.take(), Some("avant.archibald".into()));
        assert_eq!(files.take(), Some("après.archibald".into()));
        assert_eq!(files.take(), None);
    }
}
