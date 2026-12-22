//! Calcul des sons. Fonction pure : mêmes paramètres, mêmes échantillons.

use crate::score::{Cue, Timbre, semitones};
use std::f32::consts::TAU;

/// Désaccords, en centièmes de demi-ton : le même geste ne sonne jamais deux fois tout à fait
/// pareil, ce qui évite la lassitude.
pub(crate) const VARIANTS: [f32; 4] = [-14.0, -4.0, 6.0, 15.0];

const LONGEST: f32 = 1.6;
/// Extinction finale : couper une résonance net ferait un clic.
const FADE: f32 = 0.06;
/// Niveau sous lequel on n'entend plus rien.
const FLOOR: f32 = 1e-4;

/// Son en mono. `variant` choisit le désaccord, `degree` la hauteur dans la gamme.
pub(crate) fn render(cue: Cue, timbre: Timbre, variant: usize, degree: u8, rate: u32) -> Vec<f32> {
    let voicing = timbre.voicing();
    let rate = rate as f32;
    let tail = cue
        .notes()
        .map(|n| n.delay + n.decay * voicing.length * 7.0)
        .fold(0.0, f32::max);
    let len = (rate * (tail.min(LONGEST) + 0.09)).ceil() as usize;
    let mut out = vec![0.0f32; len];
    let detune = (VARIANTS[variant % VARIANTS.len()] / 1200.0 + semitones(degree) / 12.0).exp2();
    for note in cue.notes() {
        let start = ((note.delay * rate) as usize).min(len);
        let decay = note.decay * voicing.length;
        for &(ratio, level, span) in voicing.partials {
            let target = note.hertz * ratio * detune;
            // Au-delà de la moitié de la fréquence d'échantillonnage, la note se replierait.
            if target >= rate * 0.45 {
                continue;
            }
            let from = if note.from < 1.0 {
                note.from.powf(voicing.rise)
            } else {
                note.from
            };
            let mut phase = 0.0f32;
            for (i, sample) in out[start..].iter_mut().enumerate() {
                let t = i as f32 / rate;
                let envelope = (t / 0.0025).min(1.0) * (-t / (decay * span)).exp();
                if t > 0.01 && envelope < FLOOR {
                    break;
                }
                let hertz = target * (1.0 + (from - 1.0) * (-t / 0.018).exp());
                phase = (phase + hertz / rate).fract();
                *sample += (TAU * phase).sin() * note.gain * level * envelope;
            }
        }
        add_breath(
            &mut out[start..],
            note.gain * note.breath * voicing.breath,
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

    const RATES: [u32; 3] = [16_000, 44_100, 48_000];

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    fn each(mut check: impl FnMut(Cue, Timbre, u32, &[f32])) {
        for cue in Cue::ALL {
            for timbre in Timbre::ALL {
                for rate in RATES {
                    check(cue, timbre, rate, &render(cue, timbre, 2, 4, rate));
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
            let level = |cue| peak(&render(cue, timbre, 0, 0, 48_000));
            let tick = level(Cue::Tick);
            for cue in Cue::ALL.into_iter().filter(|c| *c != Cue::Tick) {
                assert!(level(cue) > tick * 1.5, "{cue:?} {timbre:?}");
            }
            assert!(level(Cue::Drop) > level(Cue::Lift));
        }
    }

    #[test]
    fn repeats_and_steps_change_the_pitch() {
        let of = |variant, degree| render(Cue::Tick, Timbre::Wood, variant, degree, 48_000);
        assert_ne!(of(0, 0), of(1, 0));
        assert_ne!(of(0, 0), of(0, 1));
        assert_eq!(of(0, 0), of(0, 0));
    }
}
