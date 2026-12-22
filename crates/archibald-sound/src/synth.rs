//! Calcul des sons. Fonction pure : mêmes paramètres, mêmes échantillons.

use crate::{
    Sound,
    score::{Timbre, semitones},
};
use std::f32::consts::TAU;

/// Une façon de jouer le même son. Comme une main qui ne tape jamais deux fois pareil : la hauteur
/// ne suffit pas, l'éclat et la durée changent aussi.
pub(crate) struct Variant {
    /// Désaccord, en centièmes de demi-ton.
    cents: f32,
    /// Durée, rapportée à la normale.
    length: f32,
    /// Niveau des harmoniques et du souffle, rapporté à la normale.
    brightness: f32,
    level: f32,
}

const fn variant(cents: f32, length: f32, brightness: f32, level: f32) -> Variant {
    Variant {
        cents,
        length,
        brightness,
        level,
    }
}

pub(crate) const VARIANTS: [Variant; 6] = [
    variant(0.0, 1.0, 1.0, 1.0),
    variant(-38.0, 1.12, 0.6, 0.96),
    variant(24.0, 0.88, 1.2, 0.9),
    variant(-16.0, 0.94, 0.8, 0.86),
    variant(42.0, 0.84, 0.7, 0.94),
    variant(-55.0, 1.08, 1.1, 0.9),
];

const LONGEST: f32 = 1.6;
/// Extinction finale : couper une résonance net ferait un clic.
const FADE: f32 = 0.06;
/// Niveau sous lequel on n'entend plus rien.
const FLOOR: f32 = 1e-4;

/// Son en mono, à son niveau normal : `gain` et `pan` se règlent au mélange. `variant` choisit la
/// façon de le jouer.
pub(crate) fn render(sound: Sound, timbre: Timbre, variant: usize, rate: u32) -> Vec<f32> {
    let notes = || sound.cue.notes_on(sound.family);
    let voicing = timbre.voicing();
    let variant = &VARIANTS[variant % VARIANTS.len()];
    let length = voicing.length * variant.length;
    let rate = rate as f32;
    let tail = notes()
        .map(|n| n.delay + n.decay * length * 7.0)
        .fold(0.0, f32::max);
    let len = (rate * (tail.min(LONGEST) + 0.09)).ceil() as usize;
    let mut out = vec![0.0f32; len];
    let detune = (variant.cents / 1200.0 + semitones(sound.degree) / 12.0).exp2();
    for note in notes() {
        let start = ((note.delay * rate) as usize).min(len);
        let decay = note.decay * length;
        let gain = note.gain * variant.level;
        for (rank, &(ratio, level, span)) in voicing.partials.iter().enumerate() {
            let level = if rank == 0 {
                level
            } else {
                level * variant.brightness
            };
            let target = note.hertz * ratio * detune;
            // Au-delà de la moitié de la fréquence d'échantillonnage, la note se replierait.
            if target >= rate * 0.45 {
                continue;
            }
            let glide = if note.from < 1.0 {
                voicing.rise
            } else {
                voicing.fall
            };
            let from = note.from.powf(glide);
            let mut phase = 0.0f32;
            for (i, sample) in out[start..].iter_mut().enumerate() {
                let t = i as f32 / rate;
                let envelope = (t / voicing.attack).min(1.0) * (-t / (decay * span)).exp();
                if t > 0.01 && envelope < FLOOR {
                    break;
                }
                let hertz = target * (1.0 + (from - 1.0) * (-t / 0.018).exp());
                phase = (phase + hertz / rate).fract();
                *sample += (TAU * phase).sin() * gain * level * envelope;
            }
        }
        add_breath(
            &mut out[start..],
            gain * note.breath * voicing.breath * variant.brightness,
            decay,
            voicing.cutoff,
            rate,
        );
    }
    add_reflections(&mut out, rate);
    out
}

/// Souffle filtré de l'attaque.
fn add_breath(out: &mut [f32], gain: f32, decay: f32, cutoff: f32, rate: f32) {
    if gain <= 0.0 {
        return;
    }
    let smoothing = 1.0 - (-TAU * cutoff / rate).exp();
    let mut seed = 0x9E37_79B9u32;
    let mut low = 0.0;
    for (i, sample) in out.iter_mut().enumerate() {
        let t = i as f32 / rate;
        let envelope = (t / 0.001).min(1.0) * (-t / (0.012 + decay * 0.18)).exp();
        if t > 0.01 && envelope < FLOOR {
            break;
        }
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let white = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
        low += smoothing * (white - low);
        *sample += low * gain * envelope * 1.6;
    }
}

/// Deux réflexions sourdes : le son semble posé dans une petite pièce, et non dans l'oreille.
fn add_reflections(out: &mut [f32], rate: f32) {
    let dry = out.to_vec();
    let (near, far) = ((0.023 * rate) as usize, (0.037 * rate) as usize);
    let back = |i: usize, delay: usize| i.checked_sub(delay).map_or(0.0, |i| dry[i]);
    let mut low = 0.0;
    let last = out.len().saturating_sub(1);
    for (i, sample) in out.iter_mut().enumerate() {
        low += 0.35 * (back(i, near) * 0.16 + back(i, far) * 0.11 - low);
        let fade = ((last - i) as f32 / (FADE * rate)).min(1.0);
        *sample = (*sample + low).tanh() * fade;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::score::{BlockFamily, Cue};

    const RATES: [u32; 3] = [16_000, 44_100, 48_000];

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    fn each(mut check: impl FnMut(Cue, Timbre, u32, &[f32])) {
        for cue in Cue::ALL {
            for timbre in Timbre::ALL {
                for rate in RATES {
                    for family in BlockFamily::ALL {
                        let sound = Sound {
                            degree: 4,
                            ..Sound::new(cue).on(family)
                        };
                        check(cue, timbre, rate, &render(sound, timbre, 2, rate));
                    }
                }
            }
        }
    }

    #[test]
    fn every_sound_is_audible_and_never_saturates() {
        each(|cue, timbre, rate, s| {
            let peak = peak(s);
            assert!(s.iter().all(|v| v.is_finite()));
            assert!(
                (0.01..0.9).contains(&peak),
                "{cue:?} {timbre:?} {rate}: {peak}"
            );
        });
    }

    #[test]
    fn sounds_start_and_end_without_a_click() {
        each(|cue, timbre, rate, s| {
            assert!(s[0].abs() < 0.05, "{cue:?} {timbre:?} {rate}: {}", s[0]);
            assert!(s[s.len() - 1].abs() < 1e-3, "{cue:?} {timbre:?} {rate}");
        });
    }

    #[test]
    fn sounds_are_short() {
        each(|cue, _, rate, s| {
            let seconds = s.len() as f32 / rate as f32;
            assert!(seconds < 1.75, "{cue:?}: {seconds} s");
        });
    }

    #[test]
    fn the_sound_heard_all_the_time_is_the_quietest() {
        for timbre in Timbre::ALL {
            let level = |cue| peak(&render(Sound::new(cue), timbre, 0, 48_000));
            let tick = level(Cue::Tick);
            for cue in Cue::ALL.into_iter().filter(|c| *c != Cue::Tick) {
                assert!(level(cue) > tick * 1.5, "{cue:?} {timbre:?}");
            }
            assert!(level(Cue::Drop) > level(Cue::Lift));
        }
    }

    /// Énergie au-dessous de `hertz`, rapportée au total.
    fn bass(samples: &[f32], hertz: f32, rate: f32) -> f32 {
        let smoothing = 1.0 - (-TAU * hertz / rate).exp();
        let (mut one, mut two, mut low, mut all) = (0.0, 0.0, 0.0, 0.0);
        for s in samples {
            one += smoothing * (s - one);
            two += smoothing * (one - two);
            low += two * two;
            all += s * s;
        }
        low / all
    }

    #[test]
    fn a_block_lands_like_a_tile_not_like_a_drum() {
        for timbre in Timbre::ALL {
            for family in BlockFamily::ALL {
                let sound = render(Sound::new(Cue::Drop).on(family), timbre, 0, 48_000);
                let bass = bass(&sound, 200.0, 48_000.0);
                assert!(bass < 0.05, "{timbre:?} {family:?}: {bass}");
                assert!(peak(&sound) < 0.45, "{timbre:?} {family:?}");
            }
            // Sec : passé 90 ms, il n'en reste presque rien.
            if timbre != Timbre::Glass {
                let sound = render(Sound::new(Cue::Drop), timbre, 0, 48_000);
                assert!(peak(&sound[4_320..]) < peak(&sound) * 0.15, "{timbre:?}");
            }
        }
    }

    #[test]
    fn handling_a_block_sounds_like_its_kind() {
        for cue in [Cue::Select, Cue::Lift, Cue::Drop, Cue::Delete] {
            let of = |f| render(Sound::new(cue).on(f), Timbre::Soft, 0, 48_000);
            for (i, a) in BlockFamily::ALL.into_iter().enumerate() {
                for b in &BlockFamily::ALL[i + 1..] {
                    assert_ne!(of(a), of(*b), "{cue:?} {a:?} {b:?}");
                }
            }
        }
        let of = |f| render(Sound::new(Cue::Undo).on(f), Timbre::Soft, 0, 48_000);
        assert_eq!(of(BlockFamily::Container), of(BlockFamily::Exit));
    }

    #[test]
    fn touching_the_panel_stays_in_the_background() {
        for timbre in Timbre::ALL {
            let level = |cue| peak(&render(Sound::new(cue), timbre, 0, 48_000));
            for cue in [Cue::Press, Cue::Field, Cue::Toggle, Cue::Confirm] {
                assert!(level(cue) < level(Cue::Create) * 0.5, "{cue:?} {timbre:?}");
            }
        }
    }

    #[test]
    fn repeats_and_steps_change_the_pitch() {
        let of = |variant, degree| {
            let tick = Sound {
                degree,
                ..Sound::new(Cue::Tick)
            };
            render(tick, Timbre::Wood, variant, 48_000)
        };
        assert_ne!(of(0, 0), of(1, 0));
        assert_ne!(of(0, 0), of(0, 1));
        assert_eq!(of(0, 0), of(0, 0));
    }
}
