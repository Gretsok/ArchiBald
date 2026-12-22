//! Ce que les gestes font ressentir : intensité des effets visuels, et gestes signalés à
//! l'application pour qu'elle les fasse entendre. Le graphe ne connaît aucun son.

use archibald_core::NodeId;

/// Petits effets décoratifs autour d'un geste (ondes, éclats, trame éclairée, voisins qui
/// frémissent). Sans animations (`CanvasInput::motion`), il n'y en a aucun.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EffectsIntensity {
    /// Aucun effet autour des blocs ; ils gardent leurs animations.
    None,
    #[default]
    Light,
    Generous,
}

/// Moment d'un geste. Ce qui modifie le projet (créer, relier, supprimer) n'y est pas :
/// l'application l'apprend par la commande elle-même.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GestureMoment {
    /// Un élément vient d'être sélectionné par un geste dans le graphe.
    Selected,
    /// Des blocs quittent la table.
    Lifted,
    /// Un cran de la trame franchi en déplaçant ; le degré varie avec la place.
    GridCellCrossed { degree: u8 },
    /// Des blocs sont posés, au même endroit ou ailleurs.
    Dropped,
    /// Un lien ou des blocs tenus viennent d'atteindre une cible possible.
    TargetReached,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReportedGesture {
    pub moment: GestureMoment,
    /// Place dans la vue : -1 au bord gauche, 1 au bord droit.
    pub pan: f32,
    /// Bloc concerné ; aucun pour un lien, ou pour un cran de la trame.
    pub node: Option<NodeId>,
}
