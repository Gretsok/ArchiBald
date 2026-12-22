//! Animations décoratives des cartes : apparition, ressort de la sélection, survol.
//!
//! Tout dépend de l'instant de l'image et de ce qui a changé depuis la précédente. Sans `motion`,
//! chaque valeur est d'emblée à sa cible et rien ne demande de nouvelle image.

use crate::{
    effects::Pose,
    theme::motion::{QUICK, SPRING, ease_out, spring},
};
use archibald_core::{NodeId, SystemId};
use egui::Pos2;
use std::collections::{BTreeSet, HashMap, HashSet};

/// Durée totale de la cascade d'apparition d'un graphe qu'on ouvre : la dernière carte part au
/// plus tard après ce délai.
pub const CASCADE: f64 = 0.3;
/// Écart entre deux cartes de la cascade, réduit s'il y en a beaucoup.
const STAGGER: f64 = 0.06;
/// Retour d'une carte désélectionnée : doux, sans rebond.
const SETTLE: f32 = 0.24;

/// Aspect animé d'une carte à cet instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// 0 posée, 1 soulevée par la sélection ; dépasse un peu 1 pendant le ressort.
    pub lift: f32,
    /// 0 au repos, 1 survolée.
    pub hover: f32,
    /// 0 pas encore là, 1 en place.
    pub appear: f32,
    /// Anneau qui part d'un point d'entrée qu'on vient de survoler : de 0 à 1, puis 1 (fini).
    pub pulse: f32,
    /// Écart à la place finale : ressorts et glissements.
    pub pose: Pose,
}

impl Look {
    pub const fn still(selected: bool, hovered: bool) -> Self {
        Self {
            lift: if selected { 1.0 } else { 0.0 },
            hover: if hovered { 1.0 } else { 0.0 },
            appear: 1.0,
            pulse: 1.0,
            pose: Pose::REST,
        }
    }
}

/// Passage d'un état à l'autre, depuis la valeur atteinte au moment du changement.
#[derive(Clone, Copy, Debug)]
struct Tween {
    on: bool,
    from: f32,
    since: f64,
}

/// Courbe et durée d'un sens de passage.
#[derive(Clone, Copy)]
struct Curve {
    ease: fn(f32) -> f32,
    time: f32,
}

const LIFT_ON: Curve = Curve {
    ease: spring,
    time: SPRING,
};
const LIFT_OFF: Curve = Curve {
    ease: ease_out,
    time: SETTLE,
};
const HOVER: Curve = Curve {
    ease: ease_out,
    time: QUICK,
};

impl Tween {
    fn progress(&self, now: f64, curve: Curve) -> f32 {
        ((now - self.since) as f32 / curve.time).clamp(0.0, 1.0)
    }

    fn value(&self, now: f64, on: Curve, off: Curve) -> f32 {
        let (target, curve) = if self.on { (1.0, on) } else { (0.0, off) };
        let t = (curve.ease)(self.progress(now, curve));
        self.from + (target - self.from) * t
    }

    fn done(&self, now: f64, on: Curve, off: Curve) -> bool {
        let curve = if self.on { on } else { off };
        self.progress(now, curve) >= 1.0
    }
}

/// Ce que l'image en cours sait du graphe.
pub struct Frame<'a> {
    pub now: f64,
    pub motion: bool,
    pub graph: SystemId,
    /// Change à chaque reconstruction de la scène : la liste des nœuds n'est relue qu'alors.
    pub generation: u64,
    /// Un geste (glisser, lien, sélection rectangulaire) est en cours.
    pub gesture: bool,
    pub selected: &'a BTreeSet<NodeId>,
    pub hovered: Option<NodeId>,
}

#[derive(Default)]
pub struct Animations {
    graph: Option<SystemId>,
    generation: u64,
    known: HashSet<NodeId>,
    /// Instant où chaque carte commence à apparaître.
    appear: HashMap<NodeId, f64>,
    lift: HashMap<NodeId, Tween>,
    hover: HashMap<NodeId, Tween>,
    now: f64,
    motion: bool,
}

impl Animations {
    /// Prend en compte l'image en cours. `nodes` (identifiant et coin haut-gauche) n'est parcouru
    /// que si le graphe ou la scène ont changé.
    pub fn update(&mut self, frame: &Frame<'_>, nodes: impl Iterator<Item = (NodeId, Pos2)>) {
        let now = frame.now;
        self.now = now;
        self.motion = frame.motion;
        let opened = self.graph != Some(frame.graph);
        let rebuilt = opened || self.generation != frame.generation;
        self.graph = Some(frame.graph);
        self.generation = frame.generation;
        if !frame.motion {
            self.appear.clear();
            self.lift.clear();
            self.hover.clear();
            if rebuilt {
                self.known = nodes.map(|(id, _)| id).collect();
            }
            return;
        }
        if rebuilt {
            let nodes: Vec<(NodeId, Pos2)> = nodes.collect();
            if opened {
                self.lift.clear();
                self.hover.clear();
                self.appear.clear();
                self.cascade(nodes.iter().copied(), now);
            } else if !frame.gesture {
                let known = &self.known;
                let fresh: Vec<_> = (nodes.iter().copied())
                    .filter(|(id, _)| !known.contains(id))
                    .collect();
                self.cascade(fresh.into_iter(), now);
            }
            self.known = nodes.iter().map(|(id, _)| *id).collect();
            let known = &self.known;
            self.appear.retain(|id, _| known.contains(id));
        }
        follow(&mut self.lift, frame.selected.iter().copied(), now, |t| {
            t.value(now, LIFT_ON, LIFT_OFF)
        });
        follow(&mut self.hover, frame.hovered, now, |t| {
            t.value(now, HOVER, HOVER)
        });
        self.lift
            .retain(|_, t| t.on || !t.done(now, LIFT_ON, LIFT_OFF));
        self.hover.retain(|_, t| t.on || !t.done(now, HOVER, HOVER));
        self.appear
            .retain(|_, start| now - *start < f64::from(SPRING));
    }

    /// Fait apparaître ces cartes l'une après l'autre, de haut en bas et de gauche à droite.
    fn cascade(&mut self, nodes: impl Iterator<Item = (NodeId, Pos2)>, now: f64) {
        let mut nodes: Vec<(NodeId, Pos2)> = nodes.collect();
        nodes.sort_by(|a, b| (a.1.x + a.1.y).total_cmp(&(b.1.x + b.1.y)));
        let gaps = nodes.len().saturating_sub(1).max(1) as f64;
        let step = STAGGER.min(CASCADE / gaps);
        for (i, (id, _)) in nodes.into_iter().enumerate() {
            self.appear.insert(id, now + step * i as f64);
        }
    }

    pub fn look(&self, id: NodeId, selected: bool, hovered: bool) -> Look {
        let still = Look::still(selected, hovered);
        if !self.motion {
            return still;
        }
        let now = self.now;
        let lift = self.lift.get(&id).map(|t| t.value(now, LIFT_ON, LIFT_OFF));
        let hover = self.hover.get(&id).map(|t| t.value(now, HOVER, HOVER));
        // Rien avant son tour.
        let appear =
            (self.appear.get(&id)).map(|start| ((now - start) as f32 / SPRING).clamp(0.0, 1.0));
        // Une fois par entrée de survol, sur la durée d'un ressort.
        let pulse = (self.hover.get(&id))
            .filter(|t| t.on)
            .map_or(1.0, |t| ((now - t.since) as f32 / SPRING).clamp(0.0, 1.0));
        Look {
            lift: lift.unwrap_or(still.lift),
            hover: hover.unwrap_or(still.hover),
            appear: appear.unwrap_or(1.0),
            pulse,
            pose: Pose::REST,
        }
    }

    /// Une animation est en cours : il faut une autre image.
    pub fn busy(&self) -> bool {
        let now = self.now;
        !self.appear.is_empty()
            || self.lift.values().any(|t| !t.done(now, LIFT_ON, LIFT_OFF))
            || self.hover.values().any(|t| !t.done(now, HOVER, HOVER))
            || (self.hover.values()).any(|t| t.on && now - t.since < f64::from(SPRING))
    }

    pub fn motion(&self) -> bool {
        self.motion
    }

    pub fn now(&self) -> f64 {
        self.now
    }
}

/// Allume les passages des éléments actifs, éteint les autres, chacun depuis sa valeur actuelle.
fn follow(
    tweens: &mut HashMap<NodeId, Tween>,
    active: impl IntoIterator<Item = NodeId>,
    now: f64,
    value: impl Fn(&Tween) -> f32,
) {
    let active: HashSet<NodeId> = active.into_iter().collect();
    for (id, tween) in tweens.iter_mut() {
        if tween.on && !active.contains(id) {
            *tween = Tween {
                on: false,
                from: value(tween),
                since: now,
            };
        }
    }
    for id in active {
        let tween = tweens.entry(id).or_insert(Tween {
            on: false,
            from: 0.0,
            since: now,
        });
        if !tween.on {
            *tween = Tween {
                on: true,
                from: value(tween),
                since: now,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    struct World {
        anim: Animations,
        graph: SystemId,
        nodes: Vec<(NodeId, Pos2)>,
        generation: u64,
        selected: BTreeSet<NodeId>,
        hovered: Option<NodeId>,
        gesture: bool,
        motion: bool,
    }

    impl World {
        fn new(count: usize) -> Self {
            let nodes = (0..count)
                .map(|i| (NodeId::System(SystemId::new()), pos2(i as f32 * 300.0, 0.0)))
                .collect();
            Self {
                anim: Animations::default(),
                graph: SystemId::new(),
                nodes,
                generation: 1,
                selected: BTreeSet::new(),
                hovered: None,
                gesture: false,
                motion: true,
            }
        }

        fn frame(&mut self, now: f64) {
            let frame = Frame {
                now,
                motion: self.motion,
                graph: self.graph,
                generation: self.generation,
                gesture: self.gesture,
                selected: &self.selected,
                hovered: self.hovered,
            };
            self.anim.update(&frame, self.nodes.iter().copied());
        }

        fn look(&self, i: usize) -> Look {
            let id = self.nodes[i].0;
            let hovered = self.hovered == Some(id);
            self.anim.look(id, self.selected.contains(&id), hovered)
        }

        fn add(&mut self) -> usize {
            self.nodes
                .push((NodeId::System(SystemId::new()), pos2(0.0, 900.0)));
            self.generation += 1;
            self.nodes.len() - 1
        }
    }

    const SETTLED: f64 = 2.0;

    #[test]
    fn an_opened_graph_cascades_in_quickly_then_settles() {
        let mut w = World::new(6);
        w.frame(0.0);
        assert!(w.anim.busy());
        assert_eq!(w.look(0).appear, 0.0);
        assert!(w.look(5).appear == 0.0);
        // La dernière carte part au plus tard après la cascade.
        w.frame(CASCADE + 0.01);
        assert!(w.look(5).appear > 0.0);
        w.frame(CASCADE + f64::from(SPRING) + 0.01);
        assert!(!w.anim.busy());
        assert!((0..6).all(|i| w.look(i).appear == 1.0));
    }

    #[test]
    fn a_thousand_cards_still_cascade_within_the_same_time() {
        let mut w = World::new(1000);
        w.frame(0.0);
        w.frame(CASCADE + 0.01);
        assert!((0..1000).all(|i| w.look(i).appear > 0.0));
    }

    #[test]
    fn without_motion_everything_is_in_place_at_once() {
        let mut w = World::new(3);
        w.motion = false;
        w.frame(0.0);
        w.selected.insert(w.nodes[1].0);
        w.hovered = Some(w.nodes[2].0);
        w.add();
        w.frame(0.01);
        assert!(!w.anim.busy());
        assert_eq!(w.look(1), Look::still(true, false));
        assert_eq!(w.look(2), Look::still(false, true));
        assert_eq!(w.look(3).appear, 1.0);
    }

    #[test]
    fn a_created_card_springs_in_alone() {
        let mut w = World::new(3);
        w.frame(0.0);
        w.frame(SETTLED);
        let new = w.add();
        w.frame(SETTLED + 0.05);
        assert!(w.anim.busy());
        assert!(w.look(new).appear < 1.0);
        assert_eq!(w.look(0).appear, 1.0);
        w.frame(SETTLED + 1.0);
        assert!(!w.anim.busy());
    }

    #[test]
    fn nothing_appears_on_a_refresh_or_during_a_gesture() {
        let mut w = World::new(3);
        w.frame(0.0);
        w.frame(SETTLED);
        // Scène reconstruite, mêmes nœuds (projet modifié ailleurs, zoom, déplacement).
        w.generation += 1;
        w.nodes[0].1 = pos2(40.0, 40.0);
        w.frame(SETTLED + 0.02);
        assert!(!w.anim.busy());
        // Un nœud arrive pendant un glisser : il est simplement là.
        w.gesture = true;
        let new = w.add();
        w.frame(SETTLED + 0.04);
        assert_eq!(w.look(new).appear, 1.0);
        assert!(!w.anim.busy());
    }

    #[test]
    fn selection_springs_past_its_mark_then_eases_back_without_bouncing() {
        let mut w = World::new(2);
        w.frame(0.0);
        w.frame(SETTLED);
        w.selected.insert(w.nodes[0].0);
        w.frame(SETTLED);
        let start = SETTLED;
        let peak = (1..40)
            .map(|k| {
                w.frame(start + f64::from(k) / 60.0);
                w.look(0).lift
            })
            .fold(0.0, f32::max);
        assert!(peak > 1.0 && peak < 1.2, "{peak}");
        assert!(!w.anim.busy());
        assert_eq!(w.look(0).lift, 1.0);
        assert_eq!(w.look(1).lift, 0.0);

        w.selected.clear();
        let start = start + 1.0;
        w.frame(start);
        let mut last = 1.0;
        for k in 1..30 {
            w.frame(start + f64::from(k) / 60.0);
            let lift = w.look(0).lift;
            assert!(lift <= last && lift >= 0.0, "{lift}");
            last = lift;
        }
        assert_eq!(last, 0.0);
        assert!(!w.anim.busy());
    }

    #[test]
    fn hover_deepens_quickly_and_comes_back() {
        let mut w = World::new(1);
        w.frame(0.0);
        w.frame(SETTLED);
        w.hovered = Some(w.nodes[0].0);
        w.frame(SETTLED);
        w.frame(SETTLED + 0.05);
        let half = w.look(0).hover;
        assert!(half > 0.0 && half < 1.0, "{half}");
        w.frame(SETTLED + 0.5);
        assert_eq!(w.look(0).hover, 1.0);
        assert!(!w.anim.busy());
        w.hovered = None;
        w.frame(SETTLED + 0.55);
        assert!(w.anim.busy());
        w.frame(SETTLED + 1.0);
        assert_eq!(w.look(0).hover, 0.0);
        assert!(!w.anim.busy());
    }

    #[test]
    fn a_hover_sends_one_pulse_then_rests() {
        let mut w = World::new(1);
        w.frame(0.0);
        w.frame(SETTLED);
        assert_eq!(w.look(0).pulse, 1.0);
        w.hovered = Some(w.nodes[0].0);
        w.frame(SETTLED);
        w.frame(SETTLED + 0.2);
        let pulse = w.look(0).pulse;
        assert!(pulse > 0.0 && pulse < 1.0, "{pulse}");
        assert!(w.anim.busy());
        w.frame(SETTLED + 0.5);
        assert_eq!(w.look(0).pulse, 1.0);
        assert!(!w.anim.busy());
        // Sans animations, rien.
        let mut still = World::new(1);
        still.motion = false;
        still.hovered = Some(still.nodes[0].0);
        still.frame(0.0);
        assert_eq!(still.look(0).pulse, 1.0);
    }
}
