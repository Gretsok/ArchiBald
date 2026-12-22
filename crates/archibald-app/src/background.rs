//! Calculs ponctuels faits dans un fil à part : sur un grand projet, décrire des milliers de
//! changements prendrait plusieurs images à l'interface.

use crate::session::worker::InterfaceWaker;
use std::{
    sync::mpsc::{Receiver, TryRecvError, channel},
    thread,
};

/// Le calcul en cours. Seul compte le dernier lancé : le résultat d'un calcul remplacé est perdu,
/// il répondait à une question qui ne se pose plus.
pub struct Background<T> {
    running: Option<Receiver<T>>,
}

impl<T> Default for Background<T> {
    fn default() -> Self {
        Self { running: None }
    }
}

impl<T: Send + 'static> Background<T> {
    /// Lance `work` ; `wake` est appelé quand le résultat est prêt.
    pub fn start(&mut self, wake: InterfaceWaker, work: impl FnOnce() -> T + Send + 'static) {
        let (tx, rx) = channel();
        // Remplacer le récepteur suffit à écarter le calcul précédent : son envoi échouera.
        self.running = Some(rx);
        let run = move || {
            if tx.send(work()).is_ok() {
                wake();
            }
        };
        // Comme pour le fil des contrôles : sans fil, seul ce résultat manque.
        let spawned = thread::Builder::new()
            .name("archibald-background".to_owned())
            .spawn(run);
        if spawned.is_err() {
            self.running = None;
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Le résultat, s'il est prêt.
    pub fn poll(&mut self) -> Option<T> {
        match self.running.as_ref()?.try_recv() {
            Ok(result) => {
                self.running = None;
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            // Le calcul a paniqué : rien ne viendra.
            Err(TryRecvError::Disconnected) => {
                self.running = None;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    fn wait<T: Send + 'static>(task: &mut Background<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(result) = task.poll() {
                return result;
            }
            assert!(Instant::now() < deadline, "timeout");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn only_the_last_computation_counts() {
        let mut task = Background::default();
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wake: InterfaceWaker = {
            let woken = woken.clone();
            Arc::new(move || {
                woken.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            })
        };
        task.start(wake.clone(), || {
            std::thread::sleep(Duration::from_millis(30));
            "ancien"
        });
        task.start(wake, || "récent");
        assert!(task.is_running());
        assert_eq!(wait(&mut task), "récent");
        assert!(!task.is_running());
        // Le premier calcul finit après : son résultat ne revient jamais.
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(task.poll(), None);
        assert!(woken.load(std::sync::atomic::Ordering::SeqCst) >= 1);
    }
}
