//! Le journal de l'application : ce qui s'est passé avant un plantage, pour pouvoir le corriger.
//!
//! Chaque lancement écrit son propre fichier, ligne par ligne, pour que rien ne manque si
//! l'application disparaît d'un coup. Un second fichier, le témoin, est verrouillé tant qu'elle
//! tourne et effacé quand elle se ferme normalement : en trouver un déverrouillé au lancement
//! suivant dit que le précédent ne s'est pas fermé, et ce qu'il contient dit s'il a planté.
//!
//! Rien n'en sort : le journal reste sur l'ordinateur. Il ne note ni nom ni chemin de projet, mais
//! le message d'un plantage peut en citer.

use log::{Level, LevelFilter, Log, Metadata, Record};
use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    panic::PanicHookInfo,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

/// Lancements dont on garde le journal.
const KEPT: usize = 10;
/// Au-delà, on efface le milieu : le début dit sur quoi l'application tourne, et la fin ce qui a
/// précédé le plantage.
const MAX_BYTES: usize = 1 << 20;
const KEPT_START: usize = 4 << 10;
/// Un `.txt` s'ouvre d'un double-clic partout, et GitHub l'accepte en pièce jointe.
const LOG: &str = "txt";
const WITNESS: &str = "ouvert";

/// Un lancement précédent qui a planté.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    pub journal: PathBuf,
    pub version: String,
    /// Où, dans le code : « crates/…/scene.rs:120:9 ». Rien du projet.
    pub place: String,
}

#[derive(Clone)]
pub struct Journal(Arc<Files>);

struct Files {
    path: PathBuf,
    witness_path: PathBuf,
    started: Instant,
    state: Mutex<State>,
}

struct State {
    file: File,
    written: usize,
    /// `None` une fois l'application fermée normalement.
    witness: Option<File>,
}

/// Dossier des journaux de l'utilisateur ; `None` si le système n'indique aucun dossier personnel.
pub fn user_folder() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "ArchiBald").map(|d| d.data_local_dir().join("journaux"))
}

impl State {
    fn drop_middle(&mut self, path: &Path, limit: usize) -> io::Result<()> {
        let text = fs::read(path)?;
        let after_line = |from: usize| {
            let rest = text.get(from..).unwrap_or_default();
            from + rest.iter().position(|b| *b == b'\n').map_or(0, |i| i + 1)
        };
        let start = after_line(KEPT_START.min(limit / 8)).min(text.len());
        let end = after_line(text.len().saturating_sub(limit / 2)).max(start);
        let mut kept = text[..start].to_vec();
        if !kept.ends_with(b"\n...\n") {
            kept.extend_from_slice(b"...\n");
        }
        kept.extend_from_slice(&text[end..]);
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&kept)?;
        self.written = kept.len();
        Ok(())
    }
}

impl Journal {
    /// Ouvre le journal de ce lancement et rend le plantage du précédent, s'il y en a eu un.
    /// `now_ms` nomme le fichier : les noms se suivent dans l'ordre des lancements.
    pub fn start(folder: &Path, now_ms: i64) -> io::Result<(Self, Option<Crash>)> {
        fs::create_dir_all(folder)?;
        let mut crash = None;
        let mut unfinished = 0;
        for witness in files_of(folder, WITNESS) {
            match read_abandoned(&witness) {
                // Une autre fenêtre d'ArchiBald est ouverte.
                None => continue,
                Some(text) if text.is_empty() => unfinished += 1,
                Some(text) => {
                    let (version, place) = text.split_once('\n').unwrap_or(("", &text));
                    crash = Some(Crash {
                        journal: witness.with_extension(LOG),
                        version: version.trim().into(),
                        place: place.trim().into(),
                    });
                }
            }
            let _ = fs::remove_file(&witness);
        }
        let running: Vec<_> = files_of(folder, WITNESS);
        let logs = files_of(folder, LOG);
        let old = logs
            .iter()
            .rev()
            .skip(KEPT - 1)
            .filter(|log| !running.contains(&log.with_extension(WITNESS)));
        for log in old {
            let _ = fs::remove_file(log);
        }

        let (path, file) = create_new(folder, now_ms)?;
        let witness_path = path.with_extension(WITNESS);
        let witness = File::create(&witness_path)?;
        witness.lock()?;
        let journal = Self(Arc::new(Files {
            path,
            witness_path,
            started: Instant::now(),
            state: Mutex::new(State {
                file,
                written: 0,
                witness: Some(witness),
            }),
        }));
        journal.write(
            "INFO",
            &format!(
                "ArchiBald {} sur {} {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        );
        if unfinished > 0 {
            journal.write(
                "WARN",
                "le lancement précédent ne s'est pas fermé et n'a rien pu dire : ordinateur \
                 éteint, arrêt forcé ou plantage du pilote graphique",
            );
        }
        Ok((journal, crash))
    }

    pub fn path(&self) -> &Path {
        &self.0.path
    }

    /// Reçoit désormais les messages de l'application et de ses bibliothèques, et les paniques.
    pub fn install(&self) {
        if log::set_boxed_logger(Box::new(self.clone())).is_ok() {
            log::set_max_level(LevelFilter::Info);
        }
        let journal = self.clone();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            journal.write_panic(info);
            previous(info);
        }));
    }

    /// L'application se ferme normalement.
    pub fn close(&self) {
        self.write("INFO", "fermeture");
        let mut state = self.state();
        state.witness = None;
        let _ = fs::remove_file(&self.0.witness_path);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self, level: &str, text: &str) {
        self.write_within(MAX_BYTES, level, text);
    }

    fn write_within(&self, limit: usize, level: &str, text: &str) {
        let seconds = self.0.started.elapsed().as_secs_f64();
        let line = format!("{seconds:>10.3} s  {level:<5} {text}\n");
        let mut state = self.state();
        if state.written + line.len() > limit {
            let _ = state.drop_middle(&self.0.path, limit);
        }
        state.written += line.len();
        // Un journal qui ne s'écrit pas ne doit pas empêcher de travailler.
        let _ = state.file.write_all(line.as_bytes());
    }

    fn write_panic(&self, info: &PanicHookInfo<'_>) {
        let thread = std::thread::current();
        let place = info
            .location()
            .map_or_else(String::new, |place| short_place(&place.to_string()));
        let message = info.payload_as_str().unwrap_or("sans message");
        let mut text = format!(
            "plantage dans le fil « {} », {place} : {message}",
            thread.name().unwrap_or("sans nom")
        );
        let trace = std::backtrace::Backtrace::force_capture().to_string();
        // Les programmes publiés n'ont pas les noms des fonctions : la pile n'y dirait rien.
        if trace.contains("archibald_") {
            let _ = write!(text, "\n{trace}");
        }
        self.write("ERROR", &text);
        let mut state = self.state();
        if let Some(witness) = &mut state.witness {
            let _ = write!(witness, "{}\n{place}\n", env!("CARGO_PKG_VERSION"));
        }
    }
}

impl Log for Journal {
    /// Tout ce que dit l'application, et seulement les problèmes des bibliothèques.
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        let ours = metadata.target().starts_with("archibald");
        metadata.level() <= if ours { Level::Info } else { Level::Warn }
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            let text = format!("{} : {}", record.target(), record.args());
            self.write(record.level().as_str(), &text);
        }
    }

    fn flush(&self) {}
}

/// L'endroit dans le code, sans le dossier où il a été compilé : celui d'une compilation locale
/// contient le nom de l'utilisateur.
fn short_place(place: &str) -> String {
    let place = place.replace('\\', "/");
    // Le dossier qui suit porte une empreinte, sans intérêt ici.
    for marker in ["/registry/src/", "/checkouts/", "/rustc/"] {
        if let Some((_, rest)) = place.split_once(marker) {
            return rest.split_once('/').map_or(rest, |(_, rest)| rest).into();
        }
    }
    let is_absolute = place.starts_with('/') || place.get(1..3) == Some(":/");
    match place.split_once("/crates/") {
        Some((_, rest)) => format!("crates/{rest}"),
        None if is_absolute => place.rsplit('/').next().unwrap_or_default().into(),
        None => place,
    }
}

/// Le nom d'une valeur d'énumération, sans ce qu'elle contient : un journal n'a pas à savoir
/// comment s'appellent les éléments d'un projet.
pub fn variant_name(value: &impl std::fmt::Debug) -> String {
    struct FirstWord(String);
    impl std::fmt::Write for FirstWord {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            let word = text.split(|c: char| !c.is_alphanumeric()).next();
            let word = word.unwrap_or_default();
            self.0 += word;
            // S'arrêter là évite de parcourir une commande entière.
            match word.len() == text.len() {
                true => Ok(()),
                false => Err(std::fmt::Error),
            }
        }
    }
    let mut name = FirstWord(String::new());
    let _ = write!(name, "{value:?}");
    name.0
}

/// Du plus ancien au plus récent.
fn files_of(folder: &Path, extension: &str) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<_> = entries
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == extension))
        .collect();
    files.sort();
    files
}

/// Le contenu d'un témoin que plus personne ne tient.
fn read_abandoned(witness: &Path) -> Option<String> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(witness)
        .ok()?;
    file.try_lock().ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    Some(text)
}

/// Deux fenêtres ouvertes à la même milliseconde n'écrivent pas dans le même journal.
fn create_new(folder: &Path, now_ms: i64) -> io::Result<(PathBuf, File)> {
    let mut number = now_ms.max(0);
    loop {
        let path = folder.join(format!("archibald-{number:013}.{LOG}"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(journal: &Path) -> String {
        fs::read_to_string(journal).unwrap()
    }

    /// Ce que laisse un lancement qui plante : son témoin déverrouillé, avec l'endroit du plantage.
    fn crash(folder: &Path, now_ms: i64) -> PathBuf {
        let (journal, _) = Journal::start(folder, now_ms).unwrap();
        let seen = journal.clone();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| seen.write_panic(info)));
        let _ = std::thread::Builder::new()
            .name("calcul".into())
            .spawn(|| panic!("indice hors limites"))
            .unwrap()
            .join();
        std::panic::set_hook(previous);
        journal.path().to_owned()
    }

    #[test]
    fn a_crash_is_told_once_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let log = crash(dir.path(), 1);
        let text = read(&log);
        for expected in [
            "ArchiBald ",
            "« calcul »",
            "journal.rs:",
            "indice hors limites",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }

        let (journal, found) = Journal::start(dir.path(), 2).unwrap();
        let found = found.unwrap();
        assert_eq!(found.journal, log);
        assert_eq!(found.version, env!("CARGO_PKG_VERSION"));
        assert!(found.place.contains("journal.rs:"), "{found:?}");
        assert!(!found.place.contains("indice"), "{found:?}");
        journal.close();
        assert_eq!(Journal::start(dir.path(), 3).unwrap().1, None);
    }

    #[test]
    fn a_normal_end_or_a_window_still_open_is_not_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let (open, _) = Journal::start(dir.path(), 1).unwrap();
        let (closed, _) = Journal::start(dir.path(), 1).unwrap();
        assert_ne!(open.path(), closed.path());
        closed.close();
        let (third, crash) = Journal::start(dir.path(), 2).unwrap();
        assert_eq!(crash, None);
        assert!(!read(third.path()).contains("WARN"));
        // La première, encore ouverte, écrit toujours.
        open.write("INFO", "encore là");
        assert!(read(open.path()).contains("encore là"));
    }

    /// Ordinateur éteint, pilote qui emporte tout : rien ne prouve un défaut d'ArchiBald, on
    /// n'inquiète pas l'utilisateur, mais le journal le garde.
    #[test]
    fn a_sudden_end_without_a_word_is_only_noted() {
        let dir = tempfile::tempdir().unwrap();
        drop(Journal::start(dir.path(), 1).unwrap());
        let (next, crash) = Journal::start(dir.path(), 2).unwrap();
        assert_eq!(crash, None);
        assert!(read(next.path()).contains("ne s'est pas fermé"));
    }

    #[test]
    fn the_folder_and_each_file_stay_small() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..KEPT as i64 + 5 {
            Journal::start(dir.path(), i).unwrap().0.close();
        }
        assert_eq!(files_of(dir.path(), LOG).len(), KEPT);
        assert!(files_of(dir.path(), WITNESS).is_empty());

        // Un long usage garde le début, qui dit sur quoi on tourne, et la fin, qui explique.
        let (journal, _) = Journal::start(dir.path(), 100).unwrap();
        for i in 0..500 {
            journal.write_within(4_000, "INFO", &format!("action numéro {i}"));
        }
        let text = read(journal.path());
        assert!(text.len() <= 4_000, "{}", text.len());
        assert!(text.contains("ArchiBald ") && text.ends_with("action numéro 499\n"));
        assert!(!text.contains("action numéro 250\n"));
        assert_eq!(text.matches("\n...\n").count(), 1, "{text}");
    }

    #[test]
    fn the_place_of_a_crash_never_tells_who_compiled_it() {
        for (place, expected) in [
            (
                r"crates\archibald-app\src\app.rs:12:9",
                "crates/archibald-app/src/app.rs:12:9",
            ),
            (
                "/home/ana/ArchiBald/crates/a/src/b.rs:1:2",
                "crates/a/src/b.rs:1:2",
            ),
            (
                r"C:\Users\Ana\.cargo\registry\src\index-1\egui-0.38.1\src\ui.rs:3:4",
                "egui-0.38.1/src/ui.rs:3:4",
            ),
            (
                "/rustc/abc/library/core/src/option.rs:5:6",
                "library/core/src/option.rs:5:6",
            ),
            (r"C:\Users\Ana\essai\main.rs:7:8", "main.rs:7:8"),
        ] {
            assert_eq!(short_place(place), expected);
        }
    }

    #[test]
    fn libraries_only_report_their_problems() {
        let dir = tempfile::tempdir().unwrap();
        let (journal, _) = Journal::start(dir.path(), 1).unwrap();
        for (target, level, kept) in [
            ("archibald_app::app", Level::Info, true),
            ("archibald_app::app", Level::Debug, false),
            ("wgpu_hal", Level::Warn, true),
            ("wgpu_hal", Level::Info, false),
        ] {
            let metadata = Metadata::builder().target(target).level(level).build();
            assert_eq!(journal.enabled(&metadata), kept, "{target} {level}");
        }
    }

    #[test]
    fn a_variant_is_named_without_its_content() {
        #[derive(Debug)]
        #[allow(dead_code)]
        enum Example {
            Alone,
            Tuple(String),
            Named { secret: String },
        }
        assert_eq!(variant_name(&Example::Alone), "Alone");
        assert_eq!(variant_name(&Example::Tuple("Projet X".into())), "Tuple");
        let named = Example::Named {
            secret: "Projet X".into(),
        };
        assert_eq!(variant_name(&named), "Named");
    }
}
