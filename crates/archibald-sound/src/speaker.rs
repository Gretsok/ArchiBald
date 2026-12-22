//! Sortie audio, dans un fil dédié : l'interface ne l'attend jamais.
//!
//! Le périphérique n'est ouvert qu'au premier son et rendu après un moment de silence. Sans
//! périphérique, ou s'il disparaît, les sons sont perdus en silence et on réessaie plus tard.

use crate::{
    Sound, SoundOutput, SoundSettings,
    mixer::{Mixer, Voice},
    score::{Cue, Timbre},
    synth::{VARIANTS, render},
};
use cpal::{
    FromSample, SampleFormat, SizedSample, Stream, StreamConfig, StreamError,
    traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _},
};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

/// Silence après lequel le périphérique est rendu au système.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
/// Attente avant de redemander un périphérique refusé.
const RETRY_DELAY: Duration = Duration::from_secs(5);
/// Un son qui a trop attendu n'accompagne plus son geste : mieux vaut le silence.
const MAX_LATENCY: Duration = Duration::from_millis(180);
/// Niveau général à plein volume.
const MAX_GAIN: f32 = 1.1;

enum Message {
    Play(Sound, Instant),
    Tune(SoundSettings),
}

/// Haut-parleurs de la machine.
pub struct Speaker {
    messages: Sender<Message>,
}

impl Speaker {
    /// `tuning` vaut jusqu'au premier [`SoundOutput::apply_settings`].
    pub fn new(tuning: SoundSettings) -> Self {
        let (messages, inbox) = mpsc::channel();
        // Sans fil, l'envoi échoue et rien ne sonne : ce n'est pas une raison de ne pas démarrer.
        let _ = std::thread::Builder::new()
            .name("archibald-sound".into())
            .spawn(move || play_messages(&inbox, tuning));
        Self { messages }
    }
}

impl SoundOutput for Speaker {
    fn play(&self, sound: Sound) {
        let _ = self.messages.send(Message::Play(sound, Instant::now()));
    }

    fn apply_settings(&self, tuning: SoundSettings) {
        let _ = self.messages.send(Message::Tune(tuning));
    }
}

fn play_messages(inbox: &Receiver<Message>, mut tuning: SoundSettings) {
    let mut device: Option<OpenDevice> = None;
    let mut refused_at: Option<Instant> = None;
    let mut repetitions = RepetitionGuard::default();
    loop {
        let message = if device.is_some() {
            inbox.recv_timeout(IDLE_TIMEOUT)
        } else {
            inbox.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let (sound, asked) = match message {
            Ok(Message::Play(sound, asked)) => (sound, asked),
            Ok(Message::Tune(new)) => {
                tuning = new;
                // Couper le son fait taire aussi ce qui résonne encore.
                if tuning.volume == 0 {
                    device = None;
                }
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {
                device = None;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if tuning.volume == 0 || !repetitions.allows(sound.cue, asked) {
            continue;
        }
        if device.as_ref().is_some_and(OpenDevice::is_lost) {
            device = None;
        }
        if device.is_none() && refused_at.is_none_or(|at| at.elapsed() >= RETRY_DELAY) {
            device = OpenDevice::open();
            refused_at = device.is_none().then(Instant::now);
        }
        if let Some(device) = &mut device
            && asked.elapsed() < MAX_LATENCY
        {
            device.play(sound, tuning, repetitions.next_variant());
        }
    }
}

/// Niveau pour un volume de 0 à 100 : l'oreille est loin d'être linéaire.
fn loudness(volume: u8) -> f32 {
    (f32::from(volume.min(100)) / 100.0).powi(2) * MAX_GAIN
}

/// Espace les sons identiques et varie leur désaccord.
#[derive(Default)]
struct RepetitionGuard {
    last: HashMap<Cue, Instant>,
    turn: usize,
}

impl RepetitionGuard {
    fn allows(&mut self, cue: Cue, now: Instant) -> bool {
        let gap = Duration::from_secs_f32(cue.min_interval());
        let free = (self.last.get(&cue)).is_none_or(|t| now.saturating_duration_since(*t) >= gap);
        if free {
            self.last.insert(cue, now);
        }
        free
    }

    /// Jamais deux fois de suite la même.
    fn next_variant(&mut self) -> usize {
        self.turn = (self.turn + 3) % VARIANTS.len();
        self.turn
    }
}

/// Périphérique ouvert.
struct OpenDevice {
    /// Le son s'arrête quand il est détruit.
    _stream: Stream,
    voices: Sender<Voice>,
    lost: Arc<AtomicBool>,
    rate: u32,
    rendered: HashMap<(Cue, Timbre, usize, u8), Arc<[f32]>>,
}

impl OpenDevice {
    fn open() -> Option<Self> {
        let device = cpal::default_host().default_output_device()?;
        let supported = device.default_output_config().ok()?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let (voices, arrivals) = mpsc::channel();
        let mixer = Mixer::new(arrivals);
        let lost = Arc::new(AtomicBool::new(false));
        let flag = lost.clone();
        let stream = match format {
            SampleFormat::F32 => open_stream::<f32>(&device, &config, mixer, flag),
            SampleFormat::F64 => open_stream::<f64>(&device, &config, mixer, flag),
            SampleFormat::I16 => open_stream::<i16>(&device, &config, mixer, flag),
            SampleFormat::I32 => open_stream::<i32>(&device, &config, mixer, flag),
            SampleFormat::U16 => open_stream::<u16>(&device, &config, mixer, flag),
            SampleFormat::U8 => open_stream::<u8>(&device, &config, mixer, flag),
            _ => None,
        }?;
        stream.play().ok()?;
        Some(Self {
            _stream: stream,
            voices,
            lost,
            rate: config.sample_rate,
            rendered: HashMap::new(),
        })
    }

    fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    fn play(&mut self, sound: Sound, tuning: SoundSettings, variant: usize) {
        let key = (sound.cue, tuning.timbre, variant, sound.degree);
        let rate = self.rate;
        let samples = (self.rendered.entry(key))
            .or_insert_with(|| render(sound.cue, tuning.timbre, variant, sound.degree, rate).into())
            .clone();
        let gain = sound.gain * loudness(tuning.volume);
        let _ = self
            .voices
            .send(Voice::new(samples, gain, sound.pan * 0.35));
    }
}

fn open_stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut mixer: Mixer,
    lost: Arc<AtomicBool>,
) -> Option<Stream> {
    let channels = usize::from(config.channels).max(1);
    let fill = move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
        mixer.take_arrivals();
        for frame in data.chunks_mut(channels) {
            let [left, right] = mixer.next_sample();
            if let [only] = frame {
                *only = T::from_sample((left + right) / 2.0);
                continue;
            }
            for (channel, sample) in frame.iter_mut().enumerate() {
                *sample = T::from_sample(match channel {
                    0 => left,
                    1 => right,
                    _ => 0.0,
                });
            }
        }
    };
    let failed = move |error| {
        // Un tampon en retard s'entend à peine ; le reste demande de rouvrir le périphérique.
        if !matches!(error, StreamError::BufferUnderrun) {
            lost.store(true, Ordering::Relaxed);
        }
    };
    device.build_output_stream(config, fill, failed, None).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fast_gesture_does_not_rattle() {
        let mut repetitions = RepetitionGuard::default();
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        assert!(repetitions.allows(Cue::Tick, start));
        assert!(!repetitions.allows(Cue::Tick, after(20)));
        assert!(
            repetitions.allows(Cue::Drop, after(20)),
            "un autre son passe"
        );
        assert!(repetitions.allows(Cue::Tick, after(45)));
    }

    #[test]
    fn two_sounds_in_a_row_are_never_tuned_alike() {
        let mut repetitions = RepetitionGuard::default();
        let turns: Vec<_> = (0..9).map(|_| repetitions.next_variant()).collect();
        assert!(turns.windows(2).all(|w| w[0] != w[1]));
    }

    #[test]
    fn volume_goes_from_nothing_to_loud() {
        assert_eq!(loudness(0), 0.0);
        assert!(loudness(50) < loudness(100) / 2.0);
        assert_eq!(loudness(255), loudness(100));
    }

    #[test]
    fn asking_for_sound_never_waits() {
        // Muet : aucun périphérique n'est ouvert, quelle que soit la machine de test.
        let speaker = Speaker::new(SoundSettings {
            volume: 0,
            timbre: Timbre::Wood,
        });
        let start = Instant::now();
        (0..1000).for_each(|_| speaker.play(Sound::new(Cue::Drop)));
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    /// À lancer à la main sur une machine qui a des haut-parleurs ; le volume est inaudible.
    #[test]
    #[ignore = "demande un périphérique audio"]
    fn this_machine_can_play() {
        let mut device = OpenDevice::open().expect("un périphérique de sortie");
        let tuning = SoundSettings {
            volume: 1,
            timbre: Timbre::Wood,
        };
        device.play(Sound::new(Cue::Drop), tuning, 0);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!device.is_lost());
    }
}
