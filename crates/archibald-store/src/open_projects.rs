//! Quels projets sont ouverts dans l'application, sur cet ordinateur. Le serveur MCP s'en sert pour
//! savoir si l'utilisateur voit travailler l'IA.
//!
//! L'application tient un verrou du système sur un fichier vide, un par projet. Il tombe de
//! lui-même à la fermeture, même après un plantage, et rien n'est écrit à côté du projet.

use crate::Location;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::PathBuf;

/// Les marques d'un utilisateur, dans leur dossier.
#[derive(Clone, Debug)]
pub struct OpenProjects {
    folder: PathBuf,
}

/// Le projet est ouvert dans l'application tant que cette marque existe.
#[must_use]
#[derive(Debug)]
pub struct OpenMark {
    _locked: File,
}

impl OpenProjects {
    /// `None` si l'utilisateur n'a pas de dossier personnel.
    pub fn of_this_user() -> Option<Self> {
        user_folder().map(Self::in_folder)
    }

    pub fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Réservé à l'application, une fois le projet ouvert.
    pub fn mark_open(&self, location: &Location) -> io::Result<OpenMark> {
        fs::create_dir_all(&self.folder)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        let file = options.open(self.folder.join(file_name(location)))?;
        // Partagé : plusieurs fenêtres peuvent montrer le même projet.
        file.lock_shared()?;
        Ok(OpenMark { _locked: file })
    }

    /// Au moins une fenêtre montre-t-elle ce projet ? Faux aussi quand on ne peut pas le savoir.
    pub fn is_open(&self, location: &Location) -> bool {
        // En lecture seule : regarder ne crée rien.
        let Ok(file) = File::open(self.folder.join(file_name(location))) else {
            return false;
        };
        // Obtenu, le verrou est rendu aussitôt.
        matches!(file.try_lock(), Err(TryLockError::WouldBlock))
    }
}

/// Windows montre à certains programmes, dont Claude Desktop et ce qu'il démarre, une copie privée
/// d'`AppData` : un serveur MCP n'y verrait pas la marque d'une application ouverte à la main. Le
/// dossier temporaire, lui, est commun.
#[cfg(windows)]
fn user_folder() -> Option<PathBuf> {
    Some(std::env::temp_dir().join("ArchiBald"))
}

/// Un client MCP transmet peu de variables d'environnement : ce dossier se déduit de `HOME`,
/// au contraire du dossier temporaire ou de `XDG_RUNTIME_DIR`.
#[cfg(not(windows))]
fn user_folder() -> Option<PathBuf> {
    let folders = directories::ProjectDirs::from("", "", "ArchiBald")?;
    Some(folders.cache_dir().join("open-projects"))
}

/// Un nom court par projet, le même pour tous les programmes d'ArchiBald. Deux projets de même nom
/// (une chance sur des milliards) feraient seulement croire ouvert celui qui ne l'est pas.
fn file_name(location: &Location) -> String {
    let project = match location {
        Location::Sqlite(path) => fs::canonicalize(path)
            .or_else(|_| std::path::absolute(path))
            .unwrap_or_else(|_| path.clone())
            .to_string_lossy()
            .into_owned(),
        // Sans l'utilisateur : une IA peut avoir le sien.
        Location::Postgres(c) => {
            format!("{}:{}/{}", c.host.to_lowercase(), c.port, c.database)
        }
    };
    format!("{:016x}.lock", fnv1a(project.as_bytes()))
}

/// Celui de la bibliothèque standard peut changer d'une version de Rust à l'autre.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PostgresConfig;

    fn marks() -> (tempfile::TempDir, OpenProjects) {
        let dir = tempfile::tempdir().unwrap();
        let marks = OpenProjects::in_folder(dir.path().join("ouverts"));
        (dir, marks)
    }

    fn remote(url: &str) -> Location {
        Location::Postgres(PostgresConfig::from_url(url).unwrap())
    }

    #[test]
    fn a_project_is_open_as_long_as_one_window_shows_it() {
        let (dir, marks) = marks();
        let shop = Location::Sqlite(dir.path().join("boutique.archibald"));
        let other = Location::Sqlite(dir.path().join("autre.archibald"));
        assert!(!marks.is_open(&shop));
        let first = marks.mark_open(&shop).unwrap();
        let second = marks.mark_open(&shop).unwrap();
        assert!(marks.is_open(&shop) && !marks.is_open(&other));
        // Regarder ne prend pas la place d'une fenêtre.
        assert!(marks.is_open(&shop));
        drop(first);
        assert!(marks.is_open(&shop));
        drop(second);
        assert!(!marks.is_open(&shop));
        let _again = marks.mark_open(&shop).unwrap();
        assert!(marks.is_open(&shop));
    }

    #[test]
    fn looking_writes_nothing() {
        let (dir, marks) = marks();
        assert!(!marks.is_open(&Location::Sqlite("p.archibald".into())));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_file_is_recognized_however_it_is_written() {
        let (dir, marks) = marks();
        let sub = dir.path().join("sous");
        fs::create_dir(&sub).unwrap();
        fs::write(dir.path().join("Été 1.archibald"), "").unwrap();
        let _mark = marks
            .mark_open(&Location::Sqlite(dir.path().join("Été 1.archibald")))
            .unwrap();
        let detour = sub.join("..").join("Été 1.archibald");
        assert!(marks.is_open(&Location::Sqlite(detour)));
        #[cfg(windows)]
        assert!(marks.is_open(&Location::Sqlite(dir.path().join("été 1.ARCHIBALD"))));
    }

    #[test]
    fn a_database_is_recognized_whoever_connects() {
        let (_dir, marks) = marks();
        let _mark = marks
            .mark_open(&remote("postgres://ana:secret@DB.exemple.fr/boutique"))
            .unwrap();
        assert!(marks.is_open(&remote("postgres://ia@db.exemple.fr:5432/boutique")));
        assert!(!marks.is_open(&remote("postgres://ana@db.exemple.fr/autre")));
        assert!(!marks.is_open(&remote("postgres://ana@db.exemple.fr:5433/boutique")));
    }

    #[test]
    fn the_user_has_a_folder_for_marks() {
        assert!(OpenProjects::of_this_user().is_some());
    }
}
