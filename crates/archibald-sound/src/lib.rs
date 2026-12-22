//! Sons de l'interface : de courtes notes synthétisées, aucun fichier audio.
//!
//! [`score`] dit ce qu'on entend (gestes, timbres), [`synth`] le calcule, [`speaker`] le joue dans
//! un fil à part. L'application ne parle qu'à [`SoundOutput`] : une machine sans sortie audio, ou un
//! test, se contente de [`SilentOutput`].

mod mixer;
mod score;
mod speaker;
mod synth;

pub use score::{BlockFamily, Cue, Timbre};
pub use speaker::Speaker;

/// Un son à jouer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
    pub cue: Cue,
    /// De -1 (à gauche) à 1 (à droite) : le son vient de l'endroit du geste.
    pub pan: f32,
    /// 1 : niveau normal de ce son.
    pub gain: f32,
    /// Degré d'une gamme pentatonique : les crans d'un déplacement montent et descendent sans
    /// jamais sonner faux.
    pub degree: u8,
    /// Sur quel genre de bloc : prendre une action ne sonne pas comme prendre un système.
    pub family: BlockFamily,
}

impl Sound {
    pub const fn new(cue: Cue) -> Self {
        Self {
            cue,
            pan: 0.0,
            gain: 1.0,
            degree: 0,
            family: BlockFamily::Container,
        }
    }

    pub const fn on(mut self, family: BlockFamily) -> Self {
        self.family = family;
        self
    }

    pub const fn with_pan(mut self, pan: f32) -> Self {
        self.pan = pan;
        self
    }
}

/// Réglages de l'utilisateur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundSettings {
    /// De 0 (muet) à 100.
    pub volume: u8,
    pub timbre: Timbre,
}

/// Ce qui fait entendre les sons. Aucun appel n'attend ni n'échoue.
pub trait SoundOutput {
    fn play(&self, sound: Sound);
    fn apply_settings(&self, tuning: SoundSettings);
}

/// Aucun son : tests, captures.
pub struct SilentOutput;

impl SoundOutput for SilentOutput {
    fn play(&self, _: Sound) {}
    fn apply_settings(&self, _: SoundSettings) {}
}
