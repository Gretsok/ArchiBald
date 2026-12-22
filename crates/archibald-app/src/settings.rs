//! Réglages conservés entre deux lancements. Un fichier absent ou illisible donne les valeurs par
//! défaut : jamais d'erreur au démarrage pour un réglage.

use archibald_i18n::Lang;
use archibald_sound::{SoundSettings, Timbre};
use archibald_store::{Location, PostgresConfig};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    io::Write as _,
    path::{Path, PathBuf},
};

pub const MAX_RECENTS: usize = 12;
/// Échelles d'interface proposées, en pour cent.
pub const UI_SCALES: [u16; 6] = [80, 100, 125, 150, 175, 200];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn egui_preference(self) -> egui::ThemePreference {
        match self {
            Self::System => egui::ThemePreference::System,
            Self::Light => egui::ThemePreference::Light,
            Self::Dark => egui::ThemePreference::Dark,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::System => "app.theme_system",
            Self::Light => "app.theme_light",
            Self::Dark => "app.theme_dark",
        }
    }
}

/// Animations de l'interface et du graphe. Réduites : tout se pose directement à sa place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    #[default]
    Full,
    Reduced,
}

impl Motion {
    pub const ALL: [Self; 2] = [Self::Full, Self::Reduced];

    pub fn is_on(self) -> bool {
        self == Self::Full
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Full => "app.motion_full",
            Self::Reduced => "app.motion_reduced",
        }
    }
}

/// Ce que fait la molette de la souris sur le graphe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WheelAction {
    #[default]
    Auto,
    Zoom,
    Pan,
}

impl WheelAction {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Zoom, Self::Pan];

    pub fn canvas_mode(self) -> archibald_canvas::WheelMode {
        match self {
            Self::Auto => archibald_canvas::WheelMode::Auto,
            Self::Zoom => archibald_canvas::WheelMode::Zoom,
            Self::Pan => archibald_canvas::WheelMode::Pan,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Auto => "app.wheel_auto",
            Self::Zoom => "app.wheel_zoom",
            Self::Pan => "app.wheel_pan",
        }
    }
}

/// Petits effets autour des gestes, sur le graphe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effects {
    None,
    #[default]
    Light,
    Generous,
}

impl Effects {
    pub const ALL: [Self; 3] = [Self::None, Self::Light, Self::Generous];

    pub fn canvas_level(self) -> archibald_canvas::EffectsIntensity {
        match self {
            Self::None => archibald_canvas::EffectsIntensity::None,
            Self::Light => archibald_canvas::EffectsIntensity::Light,
            Self::Generous => archibald_canvas::EffectsIntensity::Generous,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::None => "app.effects_none",
            Self::Light => "app.effects_light",
            Self::Generous => "app.effects_generous",
        }
    }
}

/// Ce que devient le graphe quand une IA, ou un autre poste, change le projet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutsideChangesDisplay {
    /// Les changements se rejouent un par un.
    #[default]
    Replay,
    /// Le résultat s'affiche tout de suite.
    Direct,
}

impl OutsideChangesDisplay {
    pub const ALL: [Self; 2] = [Self::Replay, Self::Direct];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Replay => "app.live_replay",
            Self::Direct => "app.live_direct",
        }
    }
}

/// Vitesse à laquelle les changements se rejouent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplaySpeed {
    Half,
    #[default]
    Normal,
    Double,
    Quadruple,
}

impl ReplaySpeed {
    pub const ALL: [Self; 4] = [Self::Half, Self::Normal, Self::Double, Self::Quadruple];

    pub fn factor(self) -> f64 {
        match self {
            Self::Half => 0.5,
            Self::Normal => 1.0,
            Self::Double => 2.0,
            Self::Quadruple => 4.0,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Half => "live.speed_half",
            Self::Normal => "live.speed_normal",
            Self::Double => "live.speed_double",
            Self::Quadruple => "live.speed_quadruple",
        }
    }
}

/// Volumes proposés, en pour cent.
pub const VOLUMES: [u8; 4] = [25, 50, 75, 100];

pub fn timbre_label_key(timbre: Timbre) -> &'static str {
    match timbre {
        Timbre::Soft => "app.timbre_soft",
        Timbre::Wood => "app.timbre_wood",
        Timbre::Bubble => "app.timbre_bubble",
        Timbre::Glass => "app.timbre_glass",
    }
}

/// Emplacement d'un projet récent. Le mot de passe d'une base distante n'y figure jamais : le type
/// ne peut pas le contenir.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SavedLocation {
    Sqlite {
        path: PathBuf,
    },
    Postgres {
        host: String,
        port: u16,
        database: String,
        user: String,
        tls: bool,
    },
}

impl From<&Location> for SavedLocation {
    fn from(location: &Location) -> Self {
        match location {
            Location::Sqlite(path) => Self::Sqlite { path: path.clone() },
            Location::Postgres(c) => Self::Postgres {
                host: c.host.clone(),
                port: c.port,
                database: c.database.clone(),
                user: c.user.clone(),
                tls: c.tls,
            },
        }
    }
}

impl SavedLocation {
    /// Emplacement lisible, sans secret.
    pub fn readable_address(&self) -> String {
        match self {
            Self::Sqlite { path } => path.display().to_string(),
            Self::Postgres {
                host,
                port,
                database,
                user,
                ..
            } => format!("{user}@{host}:{port}/{database}"),
        }
    }

    /// Paramètres à compléter par le mot de passe, pour une base distante.
    pub fn postgres_without_password(&self) -> Option<PostgresConfig> {
        match self {
            Self::Sqlite { .. } => None,
            Self::Postgres {
                host,
                port,
                database,
                user,
                tls,
            } => Some(PostgresConfig {
                host: host.clone(),
                port: *port,
                database: database.clone(),
                user: user.clone(),
                password: String::new(),
                tls: *tls,
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    pub name: String,
    pub opened_at_ms: i64,
    pub location: SavedLocation,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    /// `None` : langue du système.
    pub lang: Option<Lang>,
    /// Taille de l'interface, en pour cent.
    pub ui_scale: u16,
    pub motion: Motion,
    pub wheel: WheelAction,
    pub effects: Effects,
    pub live: OutsideChangesDisplay,
    pub live_speed: ReplaySpeed,
    /// Entrer tout seul dans la transaction où une IA se met à écrire.
    pub follow_ai: bool,
    /// Sons des gestes.
    pub sound: bool,
    /// La question du premier projet ouvert a eu sa réponse.
    pub sound_question_answered: bool,
    /// De 1 à 100 ; conservé quand le son est coupé.
    pub volume: u8,
    /// Pas « timbre », le nom de la 0.3.0 : elle ne connaît pas « Doux », et un réglage illisible
    /// lui ferait oublier tous les autres. Plusieurs versions partagent ce fichier.
    #[serde(rename = "tone")]
    pub timbre: Timbre,
    /// Taille intérieure de la fenêtre, en points.
    pub window: Option<[f32; 2]>,
    pub inspector_width: f32,
    pub recents: Vec<Recent>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            lang: None,
            ui_scale: 100,
            motion: Motion::default(),
            wheel: WheelAction::default(),
            effects: Effects::default(),
            live: OutsideChangesDisplay::default(),
            live_speed: ReplaySpeed::default(),
            follow_ai: true,
            sound: true,
            sound_question_answered: false,
            volume: 50,
            timbre: Timbre::default(),
            window: None,
            inspector_width: 344.0,
            recents: Vec::new(),
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str::<Self>(&text).ok())
            .unwrap_or_default()
            .with_valid_ranges()
    }

    /// Écriture atomique : un arrêt brutal laisse l'ancien fichier intact.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        let written = fs::File::create(&temporary)
            .and_then(|mut file| {
                file.write_all(text.as_bytes())?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&temporary, path));
        if written.is_err() {
            // Le fichier d'origine est resté en place ; seul le brouillon est à retirer.
            let _ = fs::remove_file(&temporary);
        }
        written
    }

    /// Le fichier se modifie à la main : une valeur folle ne doit pas rendre l'interface inutilisable.
    fn with_valid_ranges(mut self) -> Self {
        self.ui_scale = self.ui_scale.clamp(UI_SCALES[0], 200);
        self.volume = self.volume.clamp(1, 100);
        self.window = self.window.filter(|w| {
            w.iter()
                .all(|v| v.is_finite() && (200.0..=20_000.0).contains(v))
        });
        if !self.inspector_width.is_finite() {
            self.inspector_width = Self::default().inspector_width;
        }
        self.recents.truncate(MAX_RECENTS);
        self
    }

    /// Place le projet en tête des récents, sans doublon.
    pub fn add_recent(&mut self, name: &str, location: SavedLocation, now_ms: i64) {
        self.recents.retain(|r| r.location != location);
        let recent = Recent {
            name: name.to_owned(),
            opened_at_ms: now_ms,
            location,
        };
        self.recents.insert(0, recent);
        self.recents.truncate(MAX_RECENTS);
    }

    pub fn sound_tuning(&self) -> SoundSettings {
        SoundSettings {
            volume: if self.sound { self.volume } else { 0 },
            timbre: self.timbre,
        }
    }

    pub fn lang(&self) -> Lang {
        self.lang.unwrap_or_else(system_lang)
    }
}

/// Langue du système ; l'anglais si elle n'est pas traduite.
pub fn system_lang() -> Lang {
    static LANG: std::sync::OnceLock<Lang> = std::sync::OnceLock::new();
    *LANG.get_or_init(|| {
        sys_locale::get_locales()
            .find_map(|locale| Lang::from_locale(&locale))
            .unwrap_or(Lang::En)
    })
}

/// Fichier de réglages de l'utilisateur ; `None` si le système n'indique aucun dossier personnel.
pub fn user_settings_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "ArchiBald")
        .map(|d| d.config_dir().join("settings.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote() -> Location {
        Location::Postgres(PostgresConfig {
            host: "db.exemple.fr".into(),
            port: 5432,
            database: "boutique".into(),
            user: "alice".into(),
            password: "tres-secret".into(),
            tls: true,
        })
    }

    #[test]
    fn an_older_version_can_still_read_the_tone() {
        let text = toml::to_string(&Settings::default()).unwrap();
        assert!(!text.contains("timbre ="), "{text}");
        assert!(text.contains("tone ="), "{text}");
        // Le bois de la 0.3.0 était son choix par défaut, pas celui de l'utilisateur.
        let old: Settings = toml::from_str("timbre = \"wood\"\nvolume = 75").unwrap();
        assert_eq!((old.timbre, old.volume), (Timbre::Soft, 75));
    }

    #[test]
    fn round_trip_keeps_everything_but_the_password() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sous/dossier/settings.toml");
        let mut settings = Settings {
            theme: ThemeChoice::Dark,
            lang: Some(Lang::En),
            ui_scale: 150,
            motion: Motion::Reduced,
            wheel: WheelAction::Zoom,
            effects: Effects::Generous,
            live: OutsideChangesDisplay::Direct,
            live_speed: ReplaySpeed::Double,
            follow_ai: false,
            sound: false,
            sound_question_answered: true,
            volume: 75,
            timbre: Timbre::Glass,
            window: Some([1200.0, 800.0]),
            ..Settings::default()
        };
        settings.add_recent("Boutique", (&remote()).into(), 42);
        let local = Location::Sqlite("C:\\a b\\x.archibald".into());
        settings.add_recent("Local", (&local).into(), 43);
        settings.save(&path).unwrap();
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        assert!(!fs::read_to_string(&path).unwrap().contains("tres-secret"));
        let files = fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(files, 1, "no temporary file is left");
    }

    #[test]
    fn unreadable_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        assert_eq!(Settings::load(&path), Settings::default());
        fs::write(&path, "theme = [pas du toml").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
    }

    #[test]
    fn unknown_or_missing_keys_are_tolerated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "theme = \"dark\"\nfutur = 3\nui_scale = 9000\n").unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.theme, ThemeChoice::Dark);
        assert_eq!(settings.ui_scale, 200);
    }

    #[test]
    fn recents_are_unique_and_bounded() {
        let mut settings = Settings::default();
        for i in 0..20 {
            let location = Location::Sqlite(format!("{i}.archibald").into());
            settings.add_recent("p", (&location).into(), i);
        }
        assert_eq!(settings.recents.len(), MAX_RECENTS);
        let third = settings.recents[2].location.clone();
        settings.add_recent("renommé", third, 99);
        assert_eq!(settings.recents.len(), MAX_RECENTS);
        assert_eq!(settings.recents[0].name, "renommé");
    }
}
