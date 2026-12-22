//! Mélange des sons en cours. Tourne dans le fil audio : ni verrou ni attente.

use std::sync::{Arc, mpsc::Receiver};

/// Au-delà, le plus ancien laisse sa place : on ne distingue plus rien.
const MAX_VOICES: usize = 24;

pub(crate) struct Voice {
    pub samples: Arc<[f32]>,
    /// Échantillons déjà joués.
    pub position: usize,
    pub left: f32,
    pub right: f32,
}

impl Voice {
    /// `pan` de -1 à 1, à puissance constante.
    pub fn new(samples: Arc<[f32]>, gain: f32, pan: f32) -> Self {
        let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
        // Au centre, chaque côté garde son niveau.
        let level = gain * std::f32::consts::SQRT_2;
        Self {
            samples,
            position: 0,
            left: angle.cos() * level,
            right: angle.sin() * level,
        }
    }
}

pub(crate) struct Mixer {
    arrivals: Receiver<Voice>,
    voices: Vec<Voice>,
}

impl Mixer {
    pub fn new(arrivals: Receiver<Voice>) -> Self {
        Self {
            arrivals,
            voices: Vec::with_capacity(MAX_VOICES),
        }
    }

    /// Prend les sons arrivés depuis le dernier tampon.
    pub fn take_arrivals(&mut self) {
        while let Ok(voice) = self.arrivals.try_recv() {
            if self.voices.len() == MAX_VOICES {
                self.voices.remove(0);
            }
            self.voices.push(voice);
        }
        self.voices.retain(|v| v.position < v.samples.len());
    }

    /// Échantillon suivant, à gauche et à droite.
    pub fn next_sample(&mut self) -> [f32; 2] {
        let mut sum = [0.0f32; 2];
        for voice in &mut self.voices {
            if let Some(sample) = voice.samples.get(voice.position) {
                sum[0] += sample * voice.left;
                sum[1] += sample * voice.right;
                voice.position += 1;
            }
        }
        // Plusieurs sons ensemble s'écrasent en douceur au lieu de grésiller.
        sum.map(f32::tanh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn one(level: f32, len: usize) -> Arc<[f32]> {
        vec![level; len].into()
    }

    #[test]
    fn voices_add_up_then_leave() {
        let (send, receive) = mpsc::channel();
        let mut mixer = Mixer::new(receive);
        send.send(Voice::new(one(0.1, 2), 1.0, 0.0)).unwrap();
        send.send(Voice::new(one(0.1, 1), 1.0, 0.0)).unwrap();
        mixer.take_arrivals();
        let both = mixer.next_sample();
        let alone = mixer.next_sample();
        assert!(both[0] > alone[0] && alone[0] > 0.09);
        assert_eq!(mixer.next_sample(), [0.0, 0.0]);
        mixer.take_arrivals();
        assert!(mixer.voices.is_empty());
    }

    #[test]
    fn a_sound_comes_from_its_side() {
        let left = Voice::new(one(0.1, 1), 1.0, -1.0);
        assert!(left.left > 0.9 && left.right.abs() < 1e-6);
        let middle = Voice::new(one(0.1, 1), 1.0, 0.0);
        assert!((middle.left - 1.0).abs() < 1e-5 && (middle.right - 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_crowd_stays_bounded() {
        let (send, receive) = mpsc::channel();
        let mut mixer = Mixer::new(receive);
        for _ in 0..500 {
            send.send(Voice::new(one(0.9, 10), 1.0, 0.0)).unwrap();
        }
        mixer.take_arrivals();
        assert_eq!(mixer.voices.len(), MAX_VOICES);
        assert!(mixer.next_sample().iter().all(|s| s.abs() <= 1.0));
    }
}
