//! La partition : ce que fait entendre chaque geste, et la couleur de chaque timbre.
//!
//! Valeurs réglées à l'oreille sur la maquette. Les sons fréquents (cran, sélection) sont les plus
//! courts et les plus discrets.

use serde::{Deserialize, Serialize};

/// Geste à faire entendre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cue {
    /// Un bouton ou un menu.
    Press,
    /// Un champ où l'on entre pour écrire.
    Field,
    /// Une case ou un choix qui bascule.
    Toggle,
    /// Une saisie validée.
    Confirm,
    Select,
    /// Un bloc quitte la table.
    Lift,
    /// Un cran de la trame franchi pendant un déplacement.
    Tick,
    /// Le « toc » d'un bloc qu'on pose.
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
    pub const ALL: [Self; 20] = [
        Self::Press,
        Self::Field,
        Self::Toggle,
        Self::Confirm,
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

    /// Les notes de ce geste sur ce genre de bloc : une action est plus aiguë, une entrée monte, une
    /// sortie descend, comme leurs sons de création.
    pub(crate) fn notes_on(self, family: BlockFamily) -> impl Iterator<Item = Note> {
        let family = if self.depends_on_family() {
            family
        } else {
            BlockFamily::Container
        };
        let (first, then) = match family {
            BlockFamily::Container => (1.0, None),
            BlockFamily::Action => (1.26, None),
            BlockFamily::Entry => (1.0, Some(1.5)),
            BlockFamily::Exit => (1.5, Some(1.0)),
        };
        let shifted = move |note: Note, ratio: f32| Note {
            hertz: note.hertz * ratio,
            ..note
        };
        let second = then.into_iter().flat_map(move |ratio| {
            self.notes().map(move |note| Note {
                delay: note.delay + 0.055,
                gain: note.gain * 0.7,
                ..shifted(note, ratio)
            })
        });
        self.notes().map(move |n| shifted(n, first)).chain(second)
    }

    fn depends_on_family(self) -> bool {
        matches!(self, Self::Select | Self::Lift | Self::Drop | Self::Delete)
    }

    fn notes(self) -> impl Iterator<Item = Note> {
        // Départ, hauteur, niveau, extinction, hauteur de départ, souffle : les champs de `Note`.
        let rows: &'static [[f32; 6]] = match self {
            Self::Press => &[[0.0, 880.0, 0.075, 0.014, 1.0, 0.6]],
            Self::Field => &[[0.0, 523.0, 0.075, 0.022, 1.0, 0.2]],
            Self::Toggle => &[
                [0.0, 659.0, 0.07, 0.014, 1.0, 0.4],
                [0.04, 880.0, 0.07, 0.02, 1.0, 0.1],
            ],
            Self::Confirm => &[[0.0, 587.0, 0.09, 0.04, 1.0, 0.1]],
            Self::Select => &[[0.0, 784.0, 0.09, 0.03, 1.0, 0.1]],
            Self::Lift => &[[0.0, 392.0, 0.13, 0.045, 0.8, 0.3]],
            Self::Tick => &[[0.0, 1174.0, 0.035, 0.011, 1.0, 0.3]],
            Self::Drop => &[
                // « Toc » : une petite tuile sur la table. Sec, et sans basse qui résonne. Un
                // éclat au contact, le corps, puis la tuile qui finit de se coucher.
                [0.0, 1568.0, 0.1, 0.007, 1.0, 1.0],
                [0.0, 523.0, 0.24, 0.02, 1.08, 0.8],
                [0.048, 587.0, 0.05, 0.012, 1.0, 0.4],
            ],
            Self::Create => &[[0.0, 523.0, 0.3, 0.085, 0.6, 0.3]],
            Self::CreateAction => &[[0.0, 659.0, 0.28, 0.07, 0.6, 0.3]],
            Self::CreateEntry => &[
                [0.0, 440.0, 0.3, 0.06, 0.7, 0.2],
                [0.075, 659.0, 0.34, 0.09, 0.8, 0.1],
            ],
            Self::CreateExit => &[
                [0.0, 659.0, 0.3, 0.06, 0.8, 0.2],
                [0.075, 440.0, 0.34, 0.1, 1.2, 0.1],
            ],
            Self::Link => &[
                [0.0, 392.0, 0.24, 0.05, 0.9, 0.4],
                [0.07, 587.0, 0.32, 0.1, 1.0, 0.2],
            ],
            Self::Delete => &[[0.0, 330.0, 0.24, 0.08, 1.7, 0.6]],
            Self::Undo => &[
                [0.0, 587.0, 0.2, 0.05, 1.0, 0.2],
                [0.06, 440.0, 0.22, 0.07, 1.0, 0.1],
            ],
            Self::Redo => &[
                [0.0, 440.0, 0.2, 0.05, 1.0, 0.2],
                [0.06, 587.0, 0.22, 0.07, 1.0, 0.1],
            ],
            Self::Enter => &[
                [0.0, 262.0, 0.2, 0.12, 0.8, 0.8],
                [0.07, 392.0, 0.22, 0.14, 0.9, 0.3],
            ],
            Self::Leave => &[
                [0.0, 392.0, 0.2, 0.1, 1.1, 0.6],
                [0.07, 262.0, 0.24, 0.14, 1.1, 0.3],
            ],
            Self::Done => &[
                [0.0, 523.0, 0.24, 0.12, 1.0, 0.1],
                [0.08, 659.0, 0.24, 0.12, 1.0, 0.0],
                [0.16, 784.0, 0.24, 0.14, 1.0, 0.0],
                [0.24, 1047.0, 0.26, 0.3, 1.0, 0.0],
            ],
            Self::Refuse => &[
                [0.0, 165.0, 0.28, 0.05, 1.1, 0.4],
                [0.1, 147.0, 0.28, 0.07, 1.1, 0.4],
            ],
        };
        rows.iter().copied().map(Note::from_row)
    }

    /// Écart minimal, en secondes, entre deux fois le même son : un geste vif ne mitraille pas.
    pub(crate) fn min_interval(self) -> f32 {
        match self {
            Self::Tick => 0.042,
            _ => 0.03,
        }
    }

    /// Enchaîné, ce son se promène dans la gamme. Un cran a déjà sa hauteur ; une fête et un refus
    /// doivent se reconnaître à coup sûr.
    pub(crate) fn wanders(self) -> bool {
        !matches!(self, Self::Tick | Self::Done | Self::Refuse)
    }
}

/// Ce que représente le bloc manipulé.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlockFamily {
    /// Système, application, classe… : ce qui contient ou décrit.
    #[default]
    Container,
    Action,
    /// Par où l'on entre dans le programme.
    Entry,
    /// Par où il agit sur le dehors.
    Exit,
}

impl BlockFamily {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 4] = [Self::Container, Self::Action, Self::Entry, Self::Exit];
}

/// Couleur commune à tous les sons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Timbre {
    /// Feutré : peu d'attaque, presque pas de glissement de hauteur. Rien de cartoon.
    #[default]
    Soft,
    /// Chaud et mat, comme des pièces de bois qu'on pose.
    Wood,
    /// Rond, presque sans attaque.
    Bubble,
    /// Clair, avec une longue résonance.
    Glass,
}

impl Timbre {
    pub const ALL: [Self; 4] = [Self::Soft, Self::Wood, Self::Bubble, Self::Glass];

    pub(crate) fn voicing(self) -> &'static Voicing {
        match self {
            Self::Soft => &Voicing {
                partials: &[(1.0, 1.0, 1.0), (2.0, 0.14, 0.5)],
                breath: 0.2,
                cutoff: 700.0,
                length: 0.9,
                rise: 0.35,
                fall: 0.4,
                attack: 0.005,
            },
            Self::Wood => &Voicing {
                partials: &[(1.0, 1.0, 1.0), (2.76, 0.24, 0.42), (5.4, 0.06, 0.2)],
                breath: 0.4,
                cutoff: 1400.0,
                length: 1.0,
                rise: 0.8,
                fall: 0.8,
                attack: 0.0035,
            },
            Self::Bubble => &Voicing {
                partials: &[(1.0, 1.0, 1.0), (2.0, 0.07, 0.6)],
                breath: 0.06,
                cutoff: 900.0,
                length: 0.95,
                rise: 1.7,
                fall: 1.0,
                attack: 0.003,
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
                fall: 1.0,
                attack: 0.003,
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

impl Note {
    fn from_row([delay, hertz, gain, decay, from, breath]: [f32; 6]) -> Self {
        Self {
            delay,
            hertz,
            gain,
            decay,
            from,
            breath,
        }
    }
}

pub(crate) struct Voicing {
    /// Rapport à la fondamentale, niveau, durée relative.
    pub partials: &'static [(f32, f32, f32)],
    pub breath: f32,
    /// Coupure du souffle, en hertz.
    pub cutoff: f32,
    pub length: f32,
    /// Ampleur du glissement des notes qui montent, puis de celles qui tombent : 1 suit la
    /// partition, 0 le supprime. C'est lui qui fait « cartoon ».
    pub rise: f32,
    pub fall: f32,
    /// Montée du son, en secondes : plus elle est lente, plus le contact est doux.
    pub attack: f32,
}

/// Demi-tons d'une gamme pentatonique majeure.
pub(crate) fn semitones(degree: u8) -> f32 {
    const SCALE: [f32; 5] = [0.0, 2.0, 4.0, 7.0, 9.0];
    SCALE[usize::from(degree) % SCALE.len()]
}
