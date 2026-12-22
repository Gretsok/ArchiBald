//! La partition : ce que fait entendre chaque geste, et la couleur de chaque timbre.
//!
//! Valeurs réglées à l'oreille sur la maquette. Les sons fréquents (cran, sélection) sont les plus
//! courts et les plus discrets.

use serde::{Deserialize, Serialize};

/// Geste à faire entendre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cue {
    Select,
    /// Un bloc quitte la table.
    Lift,
    /// Un cran de la trame franchi pendant un déplacement.
    Tick,
    /// Le « poc » d'un bloc qu'on pose.
    Drop,
    /// Un bloc créé : système, structure de données.
    Create,
    CreateAction,
    CreateEntry,
    CreateExit,
    Link,
    Delete,
    Undo,
    Redo,
    /// Entrer dans un bloc.
    Enter,
    /// Remonter d'un niveau.
    Leave,
    /// Une transaction rejoint la version principale.
    Done,
    Refuse,
}

impl Cue {
    pub const ALL: [Self; 16] = [
        Self::Select,
        Self::Lift,
        Self::Tick,
        Self::Drop,
        Self::Create,
        Self::CreateAction,
        Self::CreateEntry,
        Self::CreateExit,
        Self::Link,
        Self::Delete,
        Self::Undo,
        Self::Redo,
        Self::Enter,
        Self::Leave,
        Self::Done,
        Self::Refuse,
    ];

    pub(crate) fn notes(self) -> &'static [Note] {
        match self {
            Self::Select => const { &[note(0.0, 784.0, 0.1, 0.03, 1.0, 0.1)] },
            Self::Lift => const { &[note(0.0, 392.0, 0.2, 0.045, 0.8, 0.3)] },
            Self::Tick => const { &[note(0.0, 1174.0, 0.035, 0.011, 1.0, 0.3)] },
            Self::Drop => {
                const {
                    &[
                        note(0.0, 131.0, 0.7, 0.075, 1.8, 1.0),
                        note(0.004, 262.0, 0.2, 0.04, 1.3, 0.0),
                    ]
                }
            }
            Self::Create => const { &[note(0.0, 523.0, 0.42, 0.085, 0.6, 0.3)] },
            Self::CreateAction => const { &[note(0.0, 659.0, 0.38, 0.07, 0.6, 0.3)] },
            Self::CreateEntry => {
                const {
                    &[
                        note(0.0, 440.0, 0.3, 0.06, 0.7, 0.2),
                        note(0.075, 659.0, 0.34, 0.09, 0.8, 0.1),
                    ]
                }
            }
            Self::CreateExit => {
                const {
                    &[
                        note(0.0, 659.0, 0.3, 0.06, 0.8, 0.2),
                        note(0.075, 440.0, 0.34, 0.1, 1.2, 0.1),
                    ]
                }
            }
            Self::Link => {
                const {
                    &[
                        note(0.0, 392.0, 0.24, 0.05, 0.9, 0.4),
                        note(0.07, 587.0, 0.32, 0.1, 1.0, 0.2),
                    ]
                }
            }
            Self::Delete => const { &[note(0.0, 330.0, 0.3, 0.08, 1.9, 0.9)] },
            Self::Undo => {
                const {
                    &[
                        note(0.0, 587.0, 0.2, 0.05, 1.0, 0.2),
                        note(0.06, 440.0, 0.22, 0.07, 1.0, 0.1),
                    ]
                }
            }
            Self::Redo => {
                const {
                    &[
                        note(0.0, 440.0, 0.2, 0.05, 1.0, 0.2),
                        note(0.06, 587.0, 0.22, 0.07, 1.0, 0.1),
                    ]
                }
            }
            Self::Enter => {
                const {
                    &[
                        note(0.0, 262.0, 0.2, 0.12, 0.8, 0.8),
                        note(0.07, 392.0, 0.22, 0.14, 0.9, 0.3),
                    ]
                }
            }
            Self::Leave => {
                const {
                    &[
                        note(0.0, 392.0, 0.2, 0.1, 1.1, 0.6),
                        note(0.07, 262.0, 0.24, 0.14, 1.1, 0.3),
                    ]
                }
            }
            Self::Done => {
                const {
                    &[
                        note(0.0, 523.0, 0.24, 0.12, 1.0, 0.1),
                        note(0.08, 659.0, 0.24, 0.12, 1.0, 0.0),
                        note(0.16, 784.0, 0.24, 0.14, 1.0, 0.0),
                        note(0.24, 1047.0, 0.26, 0.3, 1.0, 0.0),
                    ]
                }
            }
            Self::Refuse => {
                const {
                    &[
                        note(0.0, 165.0, 0.4, 0.05, 1.1, 0.5),
                        note(0.1, 147.0, 0.4, 0.07, 1.1, 0.5),
                    ]
                }
            }
        }
    }

    /// Écart minimal, en secondes, entre deux fois le même son : un geste vif ne mitraille pas.
    pub(crate) fn gap(self) -> f32 {
        match self {
            Self::Tick => 0.042,
            _ => 0.03,
        }
    }
}

/// Couleur commune à tous les sons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Timbre {
    /// Chaud et mat, comme des pièces de bois qu'on pose.
    #[default]
    Wood,
    /// Rond, presque sans attaque.
    Bubble,
    /// Clair, avec une longue résonance.
    Glass,
}

impl Timbre {
    pub const ALL: [Self; 3] = [Self::Wood, Self::Bubble, Self::Glass];

    pub(crate) fn voicing(self) -> &'static Voicing {
        match self {
            Self::Wood => &Voicing {
                partials: &[(1.0, 1.0, 1.0), (2.76, 0.32, 0.42), (5.4, 0.1, 0.2)],
                breath: 0.5,
                cutoff: 1700.0,
                length: 1.0,
                rise: 1.0,
            },
            Self::Bubble => &Voicing {
                partials: &[(1.0, 1.0, 1.0), (2.0, 0.07, 0.6)],
                breath: 0.06,
                cutoff: 900.0,
                length: 0.95,
                rise: 1.7,
            },
            Self::Glass => &Voicing {
                partials: &[
                    (1.0, 1.0, 1.0),
                    (2.0, 0.22, 0.8),
                    (3.01, 0.14, 0.55),
                    (5.2, 0.04, 0.3),
                ],
                breath: 0.04,
                cutoff: 4200.0,
                length: 2.3,
                rise: 1.0,
            },
        }
    }
}

/// Une note : elle s'éteint d'elle-même.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Note {
    /// Départ, en secondes.
    pub delay: f32,
    pub hertz: f32,
    pub gain: f32,
    /// Temps d'extinction, en secondes.
    pub decay: f32,
    /// Hauteur de départ, rapportée à `hertz` : au-dessous de 1 la note monte (« pop »), au-dessus
    /// elle tombe (« poc »).
    pub from: f32,
    /// Part de souffle à l'attaque : le contact.
    pub breath: f32,
}

const fn note(delay: f32, hertz: f32, gain: f32, decay: f32, from: f32, breath: f32) -> Note {
    Note {
        delay,
        hertz,
        gain,
        decay,
        from,
        breath,
    }
}

pub(crate) struct Voicing {
    /// Rapport à la fondamentale, niveau, durée relative.
    pub partials: &'static [(f32, f32, f32)],
    pub breath: f32,
    /// Coupure du souffle, en hertz.
    pub cutoff: f32,
    pub length: f32,
    /// Accentue la montée des notes qui montent.
    pub rise: f32,
}

/// Demi-tons d'une gamme pentatonique majeure.
pub(crate) fn semitones(degree: u8) -> f32 {
    const SCALE: [f32; 5] = [0.0, 2.0, 4.0, 7.0, 9.0];
    SCALE[usize::from(degree) % SCALE.len()]
}
