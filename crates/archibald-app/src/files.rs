//! Dialogues de fichiers du système, derrière un trait pour que les tests n'en ouvrent aucun.

use std::path::{Path, PathBuf};

pub const EXTENSION: &str = "archibald";

pub trait FileDialogs {
    fn pick_project_to_open(&mut self, title: &str, frame: &eframe::Frame) -> Option<PathBuf>;
    fn pick_save_path(
        &mut self,
        title: &str,
        suggested: &Path,
        frame: &eframe::Frame,
    ) -> Option<PathBuf>;
}

pub struct NativeFileDialogs;

impl FileDialogs for NativeFileDialogs {
    fn pick_project_to_open(&mut self, title: &str, frame: &eframe::Frame) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(title)
            .add_filter("ArchiBald", &[EXTENSION])
            .set_directory(default_projects_dir())
            .set_parent(frame)
            .pick_file()
    }

    fn pick_save_path(
        &mut self,
        title: &str,
        suggested: &Path,
        frame: &eframe::Frame,
    ) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new().set_title(title).set_parent(frame);
        if let Some(name) = suggested.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        if let Some(extension) = suggested.extension().and_then(|e| e.to_str()) {
            dialog = dialog.add_filter(extension.to_uppercase(), &[extension]);
        }
        let folder = suggested.parent().filter(|p| p.is_dir());
        let folder = folder.map_or_else(default_projects_dir, Path::to_owned);
        dialog.set_directory(folder).save_file()
    }
}

/// Dossier proposé pour les nouveaux projets.
pub fn default_projects_dir() -> PathBuf {
    let dirs = directories::UserDirs::new();
    dirs.and_then(|d| {
        d.document_dir()
            .map(Path::to_owned)
            .or(Some(d.home_dir().to_owned()))
    })
    .unwrap_or_default()
}

/// Chemin avec l'extension des projets, si elle manque. `Boutique 1.2` garde son point.
pub fn with_project_extension(path: PathBuf) -> PathBuf {
    let already = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
    if already || path.as_os_str().is_empty() {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(EXTENSION);
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_is_added_once() {
        let check = |before: &str, after: &str| {
            assert_eq!(with_project_extension(before.into()), PathBuf::from(after));
        };
        check("a/Boutique 1.2", "a/Boutique 1.2.archibald");
        check("b.archibald", "b.archibald");
        check("", "");
    }
}
