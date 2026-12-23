//! Ouvrir ArchiBald sur le projet, pour que l'utilisateur voie travailler l'IA. Une fois ouverte,
//! l'application suit d'elle-même la transaction où l'IA écrit.

use crate::ResultForAi;
use archibald_store::{Location, OpenProjects};
use std::{
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// Le temps d'ouvrir la fenêtre et le projet, sur une machine lente ou occupée.
const OPENING_PATIENCE: Duration = Duration::from_secs(20);
const CHECK_INTERVAL: Duration = Duration::from_millis(100);

/// L'application de cet ordinateur, pour un projet.
pub struct App {
    program: PathBuf,
    project: Location,
    open_projects: Option<OpenProjects>,
    patience: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    AlreadyOpen,
    Opened,
    /// Démarrée, mais le projet n'y est pas encore ouvert.
    Unconfirmed,
}

impl App {
    /// L'application est livrée à côté du serveur, dans la même version : elle sait ouvrir ce que
    /// le serveur a ouvert, sans repasser par le lanceur.
    pub fn beside_this_server(project: Location) -> io::Result<Self> {
        let name = format!("archibald{}", std::env::consts::EXE_SUFFIX);
        Ok(Self {
            program: std::env::current_exe()?.with_file_name(name),
            project,
            open_projects: OpenProjects::of_this_user(),
            patience: OPENING_PATIENCE,
        })
    }

    #[cfg(test)]
    pub fn for_tests(program: PathBuf, project: Location, open_projects: OpenProjects) -> Self {
        Self {
            program,
            project,
            open_projects: Some(open_projects),
            patience: Duration::from_millis(50),
        }
    }

    /// L'utilisateur a-t-il ce projet ouvert sous les yeux, sur cet ordinateur ?
    pub fn is_open(&self) -> bool {
        let marks = self.open_projects.as_ref();
        marks.is_some_and(|marks| marks.is_open(&self.project))
    }

    /// Ouvre l'application si besoin, et attend que le projet y soit.
    pub fn open(&self) -> ResultForAi<Opening> {
        if self.is_open() {
            return Ok(Opening::AlreadyOpen);
        }
        let failed = |reason: &str| {
            format!(
                "ArchiBald could not be opened on this computer: {reason}. Go on with your work, \
                 and tell the user to open the project in ArchiBald to follow it and review it."
            )
        };
        if !self.program.is_file() {
            return Err(failed(
                "the application is not installed next to this server",
            ));
        }
        let mut launched = launch(&self.program, &self.project.to_argument())
            .map_err(|e| failed(&e.to_string()))?;
        let start = Instant::now();
        while start.elapsed() < self.patience {
            if self.is_open() {
                return Ok(Opening::Opened);
            }
            if launched.has_ended() {
                return Err(failed("it closed as soon as it started"));
            }
            thread::sleep(CHECK_INTERVAL);
        }
        Ok(Opening::Unconfirmed)
    }
}

/// Démarre le programme détaché du serveur. Il lui survit et n'hérite pas de ses flux : le client
/// de l'IA, qui attend leur fin, resterait sinon bloqué jusqu'à la fermeture de la fenêtre. Il
/// part de son propre dossier : celui du serveur, souvent un projet, resterait sinon occupé.
#[cfg(not(windows))]
fn launch(program: &Path, project: &str) -> io::Result<Launched> {
    use std::{
        os::unix::process::CommandExt,
        process::{Command, Stdio},
    };
    let mut command = Command::new(program);
    command
        .arg(project)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Un Ctrl+C destiné au client de l'IA ne la ferme pas.
        .process_group(0);
    if let Some(folder) = program.parent() {
        command.current_dir(folder);
    }
    Ok(Launched(Some(command.spawn()?)))
}

/// Sous Windows, `Command` transmet tous les flux du serveur, même quand on en donne d'autres.
/// Le système (`ShellExecute`) n'en transmet aucun, mais part du dossier courant : le serveur
/// quitte donc le sien, dont il n'a plus besoin, ses chemins étant complets.
#[cfg(windows)]
fn launch(program: &Path, project: &str) -> io::Result<Launched> {
    // Ni un chemin de Windows ni une adresse encodée n'en contiennent.
    if project.contains('"') {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if let Some(folder) = program.parent() {
        std::env::set_current_dir(folder)?;
    }
    open::with_detached(format!("\"{project}\""), program.display().to_string())?;
    Ok(Launched(None))
}

/// L'application démarrée, quand le système permet de la suivre.
struct Launched(Option<std::process::Child>);

impl Launched {
    fn has_ended(&mut self) -> bool {
        let Some(child) = &mut self.0 else {
            return false;
        };
        matches!(child.try_wait(), Ok(Some(_)))
    }
}

impl Drop for Launched {
    /// Sous Unix, un programme fini dont personne ne lit le résultat reste dans la liste des
    /// processus.
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            thread::spawn(move || child.wait());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_is_missing_or_cannot_start_is_explained() {
        let dir = tempfile::tempdir().unwrap();
        let app = |program: &str| {
            let project = Location::Sqlite(dir.path().join("p.archibald"));
            let marks = OpenProjects::in_folder(dir.path().join("marks"));
            App::for_tests(dir.path().join(program), project, marks)
        };
        let why = app("absent").open().unwrap_err();
        assert!(why.contains("not installed next to this server"), "{why}");
        // Un dossier n'est pas un programme.
        std::fs::create_dir(dir.path().join("dossier")).unwrap();
        assert!(app("dossier").open().is_err());
    }
}
