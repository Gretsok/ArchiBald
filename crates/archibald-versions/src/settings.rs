//! Réglages du lanceur, partagés avec l'application : `<dossier de données>/launcher.toml`.

use crate::VersionError;
use crate::install::InstallFolder;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::PathBuf;

const FILE: &str = "launcher.toml";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherSettings {
    /// Version qui démarre sans projet, ou pour un projet libre qu'elle sait ouvrir. Absente : la
    /// plus récente installée.
    pub default: Option<Version>,
    /// Chercher les nouvelles versions (au plus une fois par jour).
    pub check_updates: bool,
    /// Dernière recherche, en millisecondes Unix.
    pub last_check_ms: Option<i64>,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            default: None,
            check_updates: true,
            last_check_ms: None,
        }
    }
}

impl InstallFolder {
    fn settings_path(&self) -> PathBuf {
        self.root().join(FILE)
    }

    /// Réglages enregistrés ; ceux par défaut si le fichier manque. Un fichier illisible n'empêche
    /// jamais de démarrer : ses réglages sont ignorés.
    pub fn settings(&self) -> LauncherSettings {
        fs::read_to_string(self.settings_path())
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Écrit les réglages d'un coup (fichier temporaire puis renommage).
    pub fn save_settings(&self, settings: &LauncherSettings) -> Result<(), VersionError> {
        fs::create_dir_all(self.root())?;
        let text = toml::to_string(settings).map_err(|e| VersionError::Io(io::Error::other(e)))?;
        let temporary = self.root().join(format!(".{FILE}.tmp"));
        fs::write(&temporary, text)?;
        fs::rename(&temporary, self.settings_path())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_broken_settings_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let layout = InstallFolder::new(dir.path().join("home"));
        assert_eq!(layout.settings(), LauncherSettings::default());
        let saved = LauncherSettings {
            default: Some(Version::new(0, 3, 2)),
            check_updates: false,
            last_check_ms: Some(42),
        };
        layout.save_settings(&saved).unwrap();
        assert_eq!(layout.settings(), saved);
        fs::write(dir.path().join("home").join(FILE), "default = 12").unwrap();
        assert_eq!(layout.settings(), LauncherSettings::default());
    }
}
