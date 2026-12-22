//! Ressorts des cartes et petits effets autour des gestes : ce qui bouge, et jusqu'à quand.
//!
//! Tout ici n'est qu'affichage : la place d'une carte est toujours sa place finale, dont elle
//! s'écarte un instant à l'écran. Chaque mouvement est une formule du temps écoulé, donc une image
//! lente ne le dérègle pas. Le dessin est dans `flourish`.

use crate::{
    content::NodeKind, gesture_report::EffectsIntensity, scene::Scene, theme::motion::ease_out,
};
use archibald_core::{DependencyId, NodeId, SystemId};
use egui::{Pos2, Rect, Vec2, vec2};
use std::collections::{HashMap, HashSet};

/// Au-delà, seule la carte sous le pointeur se soulève : le reste de la sélection suit sobrement.
const MANY_HELD: usize = 12;
/// Jusque-là, chaque carte nouvelle jaillit ; au-delà c'est un lot, qui arrive en cascade.
const FEW_NEW: usize = 3;
/// Ondes d'un lot, au plus.
const BATCH_WAVES: usize = 6;
const MAX_WAVES: usize = 8;
const MAX_BURSTS: usize = 5;
/// Au-delà, des cartes supprimées ensemble s'en vont sans fantôme.
const MAX_DEPARTED: usize = 12;
/// Flèches nouvelles qui se tracent ensemble, au plus.
const MAX_TRACES: usize = 8;
const MAX_NEIGHBOURS: usize = 16;
/// Portée d'une secousse, de bord à bord, et vitesse à laquelle elle se propage.
const SHAKE_REACH: f32 = 240.0;
const SHAKE_SPEED: f32 = 1400.0;
/// Une carte qui vient de plus loin ne parcourt que cette distance à l'écran.
const MAX_SLIDE: f32 = 900.0;

pub const WAVE_TIME: f64 = 0.42;
pub const BURST_TIME: f64 = 0.5;
pub const DEPARTURE_TIME: f64 = 0.2;
pub const TRACE_TIME: f64 = 0.26;
/// L'onde de la cible part quand la flèche l'atteint presque.
const ARRIVAL: f64 = 0.19;

/// Raideur et amortissement d'un ressort. L'amortissement reste sous 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SpringLaw {
    /// Pulsation propre : plus elle est grande, plus le ressort est raide.
    frequency: f32,
    damping: f32,
}

/// Carte qui se soulève ou se pose : un rebond net.
const TOUCH: SpringLaw = SpringLaw {
    frequency: 23.0,
    damping: 0.48,
};
const POP: SpringLaw = SpringLaw {
    frequency: 22.0,
    damping: 0.6,
};
/// Glissement vers une nouvelle place : presque sans dépassement.
const SLIDE: SpringLaw = SpringLaw {
    frequency: 18.0,
    damping: 0.84,
};
const SHIVER: SpringLaw = SpringLaw {
    frequency: 19.0,
    damping: 0.42,
};
/// Ombre et trame : aucun rebond visible.
const CALM: SpringLaw = SpringLaw {
    frequency: 20.0,
    damping: 0.95,
};

/// Ressort amorti qui rejoint `target`, écrit comme une formule du temps : ni pas de calcul à
/// choisir, ni dérive quand une image tarde, contrairement à une intégration image par image.
#[derive(Clone, Copy, Debug)]
struct Spring {
    target: f32,
    gap: f32,
    speed: f32,
    /// Peut être à venir : jusque-là, rien ne bouge.
    since: f64,
    law: SpringLaw,
}

impl Spring {
    const fn at_rest(target: f32) -> Self {
        Self {
            target,
            gap: 0.0,
            speed: 0.0,
            since: 0.0,
            law: TOUCH,
        }
    }

    /// Solution de l'oscillateur amorti à cet instant : amortissement, pulsation, amplitudes en
    /// cosinus et en sinus, part restante de ces amplitudes.
    fn oscillation(&self, now: f64) -> (f32, f32, f32, f32, f32) {
        let t = (now - self.since).max(0.0) as f32;
        let SpringLaw { frequency, damping } = self.law;
        let decay = damping * frequency;
        let turn = frequency * (1.0 - damping * damping).sqrt();
        let (a, b) = (self.gap, (self.speed + decay * self.gap) / turn);
        (decay, turn, a, b, (-decay * t).exp())
    }

    /// Écart à la cible et vitesse.
    fn gap_and_speed(&self, now: f64) -> (f32, f32) {
        let (decay, turn, a, b, fall) = self.oscillation(now);
        let t = (now - self.since).max(0.0) as f32;
        let (sin, cos) = (turn * t).sin_cos();
        (
            fall * (a * cos + b * sin),
            fall * ((b * turn - decay * a) * cos - (a * turn + decay * b) * sin),
        )
    }

    /// Écart maximal encore à venir.
    fn max_remaining_gap(&self, now: f64) -> f32 {
        let (.., a, b, fall) = self.oscillation(now);
        fall * a.hypot(b)
    }

    fn is_settled(&self, now: f64, tolerance: f32) -> bool {
        self.max_remaining_gap(now) < tolerance
    }

    /// Valeur à cet instant ; exactement la cible une fois posé.
    fn value(&self, now: f64, tolerance: f32) -> f32 {
        if self.is_settled(now, tolerance) {
            self.target
        } else {
            self.target + self.gap_and_speed(now).0
        }
    }

    /// Change de cible sans à-coup, avec une impulsion.
    fn retarget(&mut self, now: f64, target: f32, law: SpringLaw, kick: f32) {
        let (gap, speed) = self.gap_and_speed(now);
        *self = Self {
            target,
            gap: gap + self.target - target,
            speed: speed + kick,
            since: now,
            law,
        };
    }

    /// Impulsion à venir dans `delay` ; tout de suite si le ressort bouge déjà.
    fn push(&mut self, now: f64, delay: f64, law: SpringLaw, speed: f32, tolerance: f32) {
        if self.is_settled(now, tolerance) {
            *self = Self {
                target: self.target,
                gap: 0.0,
                speed,
                since: now + delay,
                law,
            };
        } else {
            self.retarget(now, self.target, law, speed);
        }
    }
}

const OFFSET_REST: f32 = 0.3;
const SCALE_REST: f32 = 0.0015;
const LEVEL_REST: f32 = 0.01;

/// Ce qui écarte une carte de son état posé.
#[derive(Clone, Copy, Debug)]
struct CardSprings {
    x: Spring,
    y: Spring,
    scale: Spring,
    raise: Spring,
    /// Écart entre le pointeur et la trame tant qu'on tient la carte : elle le suit exactement.
    drift: Vec2,
    held: bool,
}

impl CardSprings {
    const REST: Self = Self {
        x: Spring::at_rest(0.0),
        y: Spring::at_rest(0.0),
        scale: Spring::at_rest(1.0),
        raise: Spring::at_rest(0.0),
        drift: Vec2::ZERO,
        held: false,
    };

    fn is_moving(&self, now: f64) -> bool {
        !(self.x.is_settled(now, OFFSET_REST)
            && self.y.is_settled(now, OFFSET_REST)
            && self.scale.is_settled(now, SCALE_REST)
            && self.raise.is_settled(now, LEVEL_REST))
    }

    /// Part de `by` plus loin, pour revenir à sa place.
    fn slide_from(&mut self, now: f64, by: Vec2) {
        let by = if by.length() > MAX_SLIDE {
            by.normalized() * MAX_SLIDE
        } else {
            by
        };
        for (spring, by) in [(&mut self.x, by.x), (&mut self.y, by.y)] {
            spring.retarget(now, 0.0, SLIDE, 0.0);
            spring.gap += by;
        }
    }
}

/// Écart d'une carte à sa place, à l'affichage seulement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// En unités du graphe.
    pub offset: Vec2,
    pub scale: f32,
    /// 0 posée, 1 tenue en main.
    pub held: f32,
}

impl Pose {
    pub const REST: Self = Self {
        offset: Vec2::ZERO,
        scale: 1.0,
        held: 0.0,
    };
}

/// Contour d'une carte qui s'élargit et s'efface.
#[derive(Clone, Copy, Debug)]
pub struct Wave {
    pub rect: Rect,
    pub kind: NodeKind,
    /// De combien elle s'élargit, en unités du graphe.
    pub reach: f32,
    pub start: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Burst {
    /// Couronne d'éclats qui jaillit d'une carte créée.
    Crown,
    /// Poussière aux coins du bas d'une carte posée.
    Dust,
    /// Éclats qui rentrent dans une carte supprimée.
    Inward,
}

/// Poignée d'éclats : chacun se déduit de `seed` et de son rang.
#[derive(Clone, Copy, Debug)]
pub struct Sparks {
    pub burst: Burst,
    pub rect: Rect,
    pub kind: NodeKind,
    pub count: u32,
    pub seed: u32,
    pub start: f64,
}

/// Carte qui vient de quitter le graphe.
#[derive(Clone, Copy, Debug)]
pub struct DepartedCard {
    /// Rang dans la scène des fantômes.
    pub rank: usize,
    /// Où elle en était au départ.
    pub pose: Pose,
    /// Centre du système du graphe où elle vient d'être rangée.
    pub goal: Option<Pos2>,
}

/// Cartes parties ensemble, encore peintes un instant.
pub struct DepartedCards {
    pub scene: Box<Scene>,
    pub cards: Vec<DepartedCard>,
    start: f64,
}

impl DepartedCards {
    pub fn progress(&self, now: f64) -> f32 {
        ((now - self.start) / DEPARTURE_TIME).clamp(0.0, 1.0) as f32
    }
}

/// Trame éclairée autour de la carte tenue.
#[derive(Clone, Copy, Debug)]
struct Glow {
    rect: Rect,
    level: Spring,
}

/// Carte telle que la scène la place.
#[derive(Clone, Copy, Debug)]
pub struct Card {
    pub id: NodeId,
    pub rect: Rect,
    pub kind: NodeKind,
}

/// Dépendance affichée et le nœud qu'elle atteint.
#[derive(Clone, Copy, Debug)]
pub struct Arrow {
    pub id: DependencyId,
    pub to: NodeId,
}

/// Comment un déplacement vient de s'achever.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    Here,
    /// Rangées dans ce système du graphe.
    Into(SystemId),
}

/// Ce que l'image en cours sait des gestes et du graphe.
pub struct EffectsFrame<'a> {
    pub now: f64,
    pub motion: bool,
    pub effects: EffectsIntensity,
    pub graph: SystemId,
    /// Change dès qu'une carte arrive, part ou se déplace.
    pub revision: u64,
    /// Assez près pour que les effets se voient.
    pub near: bool,
    /// Un geste est en cours : rien ne jaillit.
    pub gesture: bool,
    /// Cartes tenues, celle sous le pointeur d'abord, et leur écart à la trame.
    pub held: &'a [NodeId],
    pub drift: Vec2,
    pub landing: Option<Landing>,
    /// Le projet montré a changé de nature (relecture) : tout se pose d'emblée.
    pub quiet: bool,
}

#[derive(Default)]
pub struct GestureEffects {
    graph: Option<SystemId>,
    revision: u64,
    known: HashMap<NodeId, Card>,
    arrows: HashSet<DependencyId>,
    springs: HashMap<NodeId, CardSprings>,
    held: Vec<NodeId>,
    waves: Vec<Wave>,
    sparks: Vec<Sparks>,
    departed: Vec<DepartedCards>,
    traces: HashMap<DependencyId, f64>,
    glow: Option<Glow>,
    /// Système où des cartes viennent d'être déposées, le temps qu'elles quittent ce graphe.
    dropped_into: Option<(SystemId, f64)>,
    seed: u32,
    now: f64,
    motion: bool,
    effects: EffectsIntensity,
    near: bool,
}

impl GestureEffects {
    /// Prend en compte l'image en cours. Cartes et flèches ne sont parcourues que si la scène a
    /// changé.
    pub fn update(
        &mut self,
        frame: &EffectsFrame<'_>,
        cards: impl Iterator<Item = Card>,
        arrows: impl Iterator<Item = Arrow>,
    ) {
        self.now = frame.now;
        self.motion = frame.motion;
        self.effects = frame.effects;
        self.near = frame.near;
        let opened = self.graph != Some(frame.graph);
        let changed = opened || self.revision != frame.revision;
        self.graph = Some(frame.graph);
        self.revision = frame.revision;
        let still = !frame.motion || opened || frame.quiet;
        if still {
            self.clear();
        }
        self.expire();
        if changed {
            let known = cards.map(|c| (c.id, c)).collect();
            let known = std::mem::replace(&mut self.known, known);
            let arrows: Vec<Arrow> = arrows.collect();
            if !still {
                self.animate_changes(frame, &known, &arrows);
            }
            self.arrows = arrows.iter().map(|a| a.id).collect();
            let known = &self.known;
            self.springs.retain(|id, _| known.contains_key(id));
        }
        if frame.motion {
            self.update_held_cards(frame);
            self.update_grid_glow(frame);
        }
    }

    /// Oublie tout mouvement : chaque carte est à sa place.
    fn clear(&mut self) {
        self.springs.clear();
        self.held.clear();
        self.waves.clear();
        self.sparks.clear();
        self.departed.clear();
        self.traces.clear();
        self.glow = None;
        self.dropped_into = None;
    }

    /// Les textes déjà mis en forme ne valent plus rien (atlas, couleurs).
    pub fn forget_departed(&mut self) {
        self.departed.clear();
    }

    fn expire(&mut self) {
        let now = self.now;
        self.springs.retain(|_, b| b.held || b.is_moving(now));
        self.waves.retain(|w| now < w.start + WAVE_TIME);
        self.sparks.retain(|s| now < s.start + BURST_TIME);
        self.departed.retain(|g| now < g.start + DEPARTURE_TIME);
        self.traces.retain(|_, start| now < *start + TRACE_TIME);
    }

    fn shows_decorations(&self) -> bool {
        self.near && self.effects != EffectsIntensity::None
    }

    /// Plus fort avec des effets généreux.
    fn strength(&self) -> f32 {
        match self.effects {
            EffectsIntensity::None => 0.0,
            EffectsIntensity::Light => 1.0,
            EffectsIntensity::Generous => 1.6,
        }
    }

    // --- Tenir et poser ---

    fn update_held_cards(&mut self, frame: &EffectsFrame<'_>) {
        let now = self.now;
        let few = frame.held.len() <= MANY_HELD;
        let lifted = match frame.held {
            [first, ..] if !few => std::slice::from_ref(first),
            held => held,
        };
        for id in std::mem::take(&mut self.held) {
            if lifted.contains(&id) {
                continue;
            }
            if let Some(springs) = self.springs.get_mut(&id) {
                springs.held = false;
                let drift = std::mem::take(&mut springs.drift);
                springs.slide_from(now, drift);
                springs.scale.retarget(now, 1.0, TOUCH, 0.0);
                springs.raise.retarget(now, 0.0, CALM, 0.0);
            }
            if frame.landing == Some(Landing::Here) {
                self.bounce_on_landing(id);
            }
        }
        if let Some(Landing::Into(into)) = frame.landing {
            self.dropped_into = Some((into, now));
        }
        for id in lifted {
            let Some(card) = self.known.get(id) else {
                continue;
            };
            let springs = self.springs.entry(*id).or_insert(CardSprings::REST);
            // Une grande sélection s'accroche à la trame d'un bloc.
            springs.drift = if few { frame.drift } else { Vec2::ZERO };
            if !springs.held {
                springs.held = true;
                // Quelques pixels au plus, même pour une grande carte.
                let grow = f32::min(0.04, 11.0 / longest(card.rect));
                springs.scale.retarget(now, 1.0 + grow, TOUCH, 0.0);
                springs.raise.retarget(now, 1.0, CALM, 0.0);
            }
        }
        self.held = lifted.to_vec();
    }

    /// « Poc » : un petit écrasement, un rebond, une onde, un peu de poussière.
    fn bounce_on_landing(&mut self, id: NodeId) {
        let Some(card) = self.known.get(&id).copied() else {
            return;
        };
        if let Some(springs) = self.springs.get_mut(&id) {
            springs
                .scale
                .retarget(self.now, 1.0, TOUCH, -2.3 * size_factor(card.rect));
        }
        self.add_wave(card, 14.0, 0.0);
        self.add_sparks(Burst::Dust, card, 8);
        self.shake_neighbours(card, 130.0);
    }

    // --- Ce qui a changé dans le graphe ---

    /// Rapproche le graphe de ce qu'il était : `before`.
    fn animate_changes(
        &mut self,
        frame: &EffectsFrame<'_>,
        before: &HashMap<NodeId, Card>,
        arrows: &[Arrow],
    ) {
        let now = self.now;
        let mut fresh = Vec::new();
        for card in self.known.values() {
            match before.get(&card.id) {
                None => fresh.push(*card),
                Some(was) if was.rect.min != card.rect.min && !frame.held.contains(&card.id) => {
                    let springs = self.springs.entry(card.id).or_insert(CardSprings::REST);
                    springs.slide_from(now, was.rect.min - card.rect.min);
                }
                Some(_) => {}
            }
        }
        if frame.gesture {
            return;
        }
        // De haut en bas et de gauche à droite, comme leur apparition.
        fresh.sort_by(|a, b| {
            let key = |c: &Card| c.rect.min.x + c.rect.min.y;
            key(a).total_cmp(&key(b)).then(a.id.cmp(&b.id))
        });
        if fresh.len() <= FEW_NEW {
            fresh.iter().for_each(|card| self.spring_in(*card));
            if let [card] = fresh[..] {
                self.shake_neighbours(card, 100.0);
            }
        } else {
            for (i, card) in fresh.iter().take(BATCH_WAVES).enumerate() {
                self.add_wave(*card, 10.0, 0.05 * i as f64);
            }
        }
        let is_new = |a: &&Arrow| !self.arrows.contains(&a.id);
        let traces: Vec<Arrow> = arrows.iter().filter(is_new).copied().collect();
        if traces.len() > MAX_TRACES {
            return;
        }
        self.traces.extend(traces.iter().map(|a| (a.id, now)));
        // Une flèche tracée seule touche sa cible ; revenue avec sa carte, elle reste discrète.
        if let ([arrow], true) = (&traces[..], fresh.is_empty())
            && let Some(card) = self.known.get(&arrow.to)
        {
            self.pulse_on_arrival(*card, ARRIVAL);
        }
    }

    /// La carte jaillit et dépasse un peu sa taille.
    fn spring_in(&mut self, card: Card) {
        let size_factor = size_factor(card.rect);
        let springs = self.springs.entry(card.id).or_insert(CardSprings::REST);
        springs.scale = Spring {
            target: 1.0,
            gap: -0.5 * size_factor,
            speed: 2.0 * size_factor,
            since: self.now,
            law: POP,
        };
        self.add_wave(card, 24.0, 0.03);
        self.add_sparks(Burst::Crown, card, 14);
    }

    /// Une carte reçoit quelque chose : une flèche, ou d'autres cartes.
    fn pulse_on_arrival(&mut self, card: Card, delay: f64) {
        let springs = self.springs.entry(card.id).or_insert(CardSprings::REST);
        let speed = 0.8 * size_factor(card.rect);
        (springs.scale).push(self.now, delay, TOUCH, speed, SCALE_REST);
        self.add_wave(card, 10.0, delay);
    }

    /// Cartes qui viennent de quitter le graphe, à annoncer avant [`Self::update`]. `exists` : la
    /// carte vit encore, ailleurs.
    pub fn add_departed(&mut self, scene: Box<Scene>, now: f64, exists: impl Fn(NodeId) -> bool) {
        // Un dépôt refusé ne doit pas attirer une suppression plus tardive.
        let into = (self.dropped_into.take())
            .filter(|(_, since)| now - since < DEPARTURE_TIME)
            .and_then(|(into, _)| self.known.get(&NodeId::System(into)).copied());
        let count = scene.rects.len();
        if !self.motion || count == 0 || count > MAX_DEPARTED {
            return;
        }
        self.now = now;
        let mut cards = Vec::with_capacity(count);
        for (rank, node) in scene.content.nodes.iter().enumerate() {
            let away = exists(node.id);
            if !away && count <= FEW_NEW {
                let card = Card {
                    id: node.id,
                    rect: scene.rects[rank],
                    kind: node.kind(),
                };
                self.add_sparks(Burst::Inward, card, 10);
            }
            cards.push(DepartedCard {
                rank,
                pose: self.pose(node.id),
                goal: into.filter(|_| away).map(|c| c.rect.center()),
            });
        }
        if let Some(card) = into {
            self.pulse_on_arrival(card, DEPARTURE_TIME * 0.8);
        }
        self.departed.push(DepartedCards {
            scene,
            cards,
            start: now,
        });
    }

    // --- Effets ---

    fn add_wave(&mut self, card: Card, reach: f32, delay: f64) {
        if !self.shows_decorations() {
            return;
        }
        let wave = Wave {
            rect: card.rect,
            kind: card.kind,
            reach: reach * self.strength(),
            start: self.now + delay,
        };
        push_dropping_oldest(&mut self.waves, MAX_WAVES, wave);
    }

    fn add_sparks(&mut self, burst: Burst, card: Card, count: u32) {
        if !self.shows_decorations() {
            return;
        }
        self.seed = self.seed.wrapping_add(1);
        let sparks = Sparks {
            burst,
            rect: card.rect,
            kind: card.kind,
            count: (count as f32 * self.strength()) as u32,
            seed: self.seed,
            start: self.now,
        };
        push_dropping_oldest(&mut self.sparks, MAX_BURSTS, sparks);
    }

    /// Fait frémir les cartes proches, d'autant moins et plus tard qu'elles sont loin.
    fn shake_neighbours(&mut self, source: Card, speed: f32) {
        if !self.shows_decorations() {
            return;
        }
        let mut near: Vec<(f32, Card)> = (self.known.values())
            .filter(|c| c.id != source.id && !self.held.contains(&c.id))
            .map(|c| (gap(source.rect, c.rect), *c))
            .filter(|(d, _)| *d < SHAKE_REACH)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
        let force = speed * self.strength();
        for (distance, card) in near.into_iter().take(MAX_NEIGHBOURS) {
            let away = (card.rect.center() - source.rect.center()).normalized();
            let push = away * force * (1.0 - distance / SHAKE_REACH);
            let delay = f64::from(distance / SHAKE_SPEED);
            let springs = self.springs.entry(card.id).or_insert(CardSprings::REST);
            (springs.x).push(self.now, delay, SHIVER, push.x, OFFSET_REST);
            (springs.y).push(self.now, delay, SHIVER, push.y, OFFSET_REST);
        }
    }

    fn update_grid_glow(&mut self, frame: &EffectsFrame<'_>) {
        let now = self.now;
        let card = (frame.held.first())
            .filter(|_| self.shows_decorations())
            .and_then(|id| self.known.get(id));
        if let Some(card) = card {
            let rect = card.rect.translate(frame.drift);
            let glow = self.glow.get_or_insert(Glow {
                rect,
                level: Spring::at_rest(0.0),
            });
            glow.rect = rect;
            if glow.level.target != 1.0 {
                glow.level.retarget(now, 1.0, CALM, 0.0);
            }
        } else if let Some(glow) = &mut self.glow {
            if glow.level.target != 0.0 {
                glow.level.retarget(now, 0.0, CALM, 0.0);
            }
            if glow.level.is_settled(now, LEVEL_REST) {
                self.glow = None;
            }
        }
    }

    // --- Lecture ---

    pub fn pose(&self, id: NodeId) -> Pose {
        let Some(springs) = self.springs.get(&id) else {
            return Pose::REST;
        };
        let now = self.now;
        let slid = vec2(
            springs.x.value(now, OFFSET_REST),
            springs.y.value(now, OFFSET_REST),
        );
        Pose {
            offset: springs.drift + slid,
            scale: springs.scale.value(now, SCALE_REST).max(0.05),
            held: springs.raise.value(now, LEVEL_REST).max(0.0),
        }
    }

    /// Ondes en cours et leur avancée.
    pub fn waves(&self) -> impl Iterator<Item = (&Wave, f32)> {
        (self.waves.iter()).filter_map(|w| Some((w, progress(self.now, w.start, WAVE_TIME)?)))
    }

    pub fn sparks(&self) -> impl Iterator<Item = (&Sparks, f32)> {
        (self.sparks.iter()).filter_map(|s| Some((s, progress(self.now, s.start, BURST_TIME)?)))
    }

    pub fn departed_mut(&mut self) -> &mut [DepartedCards] {
        &mut self.departed
    }

    /// Flèches en train de se tracer, et la part déjà tracée.
    pub fn traces(&self) -> impl Iterator<Item = (DependencyId, f32)> + '_ {
        (self.traces.iter()).filter_map(|(id, start)| {
            Some((*id, ease_out(progress(self.now, *start, TRACE_TIME)?)))
        })
    }

    /// Carte autour de laquelle la trame s'éclaire, et combien.
    pub fn glow(&self) -> Option<(Rect, f32)> {
        let glow = self.glow.as_ref()?;
        let level = glow.level.value(self.now, LEVEL_REST);
        Some((glow.rect, level.clamp(0.0, 1.0)))
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn now(&self) -> f64 {
        self.now
    }

    /// Quelque chose bouge encore : il faut une autre image.
    pub fn is_running(&self) -> bool {
        let now = self.now;
        !self.waves.is_empty()
            || !self.sparks.is_empty()
            || !self.departed.is_empty()
            || !self.traces.is_empty()
            || self.springs.values().any(|b| b.is_moving(now))
            || (self.glow.as_ref()).is_some_and(|g| !g.level.is_settled(now, LEVEL_REST))
    }
}

/// Ajoute à une liste bornée : le plus ancien laisse sa place.
pub fn push_dropping_oldest<T>(list: &mut Vec<T>, max: usize, new: T) {
    if list.len() >= max {
        list.remove(0);
    }
    list.push(new);
}

/// Avancée de 0 à 1 ; `None` avant le départ et après la fin.
fn progress(now: f64, start: f64, time: f64) -> Option<f32> {
    let t = (now - start) / time;
    (0.0..1.0).contains(&t).then_some(t as f32)
}

fn longest(rect: Rect) -> f32 {
    rect.width().max(rect.height()).max(1.0)
}

/// Les grandes cartes bougent moins, en proportion : le même geste pour l'œil.
fn size_factor(rect: Rect) -> f32 {
    (240.0 / longest(rect)).clamp(0.3, 1.0)
}

/// Distance entre les bords de deux cartes.
fn gap(a: Rect, b: Rect) -> f32 {
    let x = (b.left() - a.right()).max(a.left() - b.right()).max(0.0);
    let y = (b.top() - a.bottom()).max(a.top() - b.bottom()).max(0.0);
    x.hypot(y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::SystemKind;
    use egui::pos2;

    struct World {
        play: GestureEffects,
        graph: SystemId,
        cards: Vec<Card>,
        arrows: Vec<Arrow>,
        revision: u64,
        effects: EffectsIntensity,
        motion: bool,
        near: bool,
        quiet: bool,
        gesture: bool,
        held: Vec<NodeId>,
        drift: Vec2,
    }

    fn card(x: f32) -> Card {
        Card {
            id: NodeId::System(SystemId::new()),
            rect: Rect::from_min_size(pos2(x, 0.0), vec2(240.0, 120.0)),
            kind: NodeKind::System(SystemKind::Standard),
        }
    }

    impl World {
        /// Graphe déjà ouvert et posé.
        fn new(count: usize) -> Self {
            let mut world = Self {
                play: GestureEffects::default(),
                graph: SystemId::new(),
                cards: (0..count).map(|i| card(i as f32 * 300.0)).collect(),
                arrows: Vec::new(),
                revision: 1,
                effects: EffectsIntensity::Light,
                motion: true,
                near: true,
                quiet: false,
                gesture: false,
                held: Vec::new(),
                drift: Vec2::ZERO,
            };
            world.show_at(0.0);
            world
        }

        fn show_at(&mut self, now: f64) {
            self.release(now, None);
        }

        fn release(&mut self, now: f64, landing: Option<Landing>) {
            let frame = EffectsFrame {
                now,
                motion: self.motion,
                effects: self.effects,
                graph: self.graph,
                revision: self.revision,
                near: self.near,
                gesture: self.gesture,
                held: &self.held,
                drift: self.drift,
                landing,
                quiet: self.quiet,
            };
            let (cards, arrows) = (self.cards.iter().copied(), self.arrows.iter().copied());
            self.play.update(&frame, cards, arrows);
        }

        fn pose(&self, i: usize) -> Pose {
            self.play.pose(self.cards[i].id)
        }

        fn add(&mut self, count: usize) {
            let n = self.cards.len();
            let new = (n..n + count).map(|i| card(i as f32 * 300.0));
            self.cards.extend(new);
            self.revision += 1;
        }

        fn take(&mut self, i: usize) {
            self.held = vec![self.cards[i].id];
            self.gesture = true;
        }

        fn put(&mut self, now: f64) {
            self.held.clear();
            self.gesture = false;
            self.release(now, Some(Landing::Here));
        }
    }

    #[test]
    fn a_swing_ends_on_its_target_whatever_the_frame_rate() {
        let mut spring = Spring::at_rest(1.0);
        spring.retarget(0.0, 2.0, TOUCH, 3.0);
        assert!((spring.value(0.0, 0.001) - 1.0).abs() < 1e-5);
        // Une seule image de 200 ms ou douze petites : la même place.
        let long = spring.value(0.2, 0.001);
        let mut steps = spring;
        for k in 1..=12 {
            steps.retarget(f64::from(k) / 60.0, 2.0, TOUCH, 0.0);
        }
        assert!((steps.value(0.2, 0.001) - long).abs() < 1e-3);
        assert_eq!(spring.value(2.0, 0.001), 2.0);
        assert!(spring.is_settled(2.0, 0.001));
    }

    #[test]
    fn a_swing_changes_course_without_a_jump() {
        let mut spring = Spring::at_rest(0.0);
        spring.retarget(0.0, 10.0, SLIDE, 0.0);
        let (before, speed) = (spring.value(0.05, 0.01), spring.gap_and_speed(0.05).1);
        spring.retarget(0.05, -4.0, SLIDE, 0.0);
        assert!((spring.value(0.05, 0.01) - before).abs() < 1e-3);
        assert!((spring.gap_and_speed(0.05).1 - speed).abs() < 1e-2);
    }

    #[test]
    fn a_graph_opens_without_waves_nor_sparks() {
        let w = World::new(200);
        assert!(!w.play.is_running());
    }

    #[test]
    fn a_held_card_grows_then_squashes_and_settles() {
        let mut w = World::new(3);
        w.take(1);
        w.drift = vec2(3.0, -2.0);
        w.show_at(1.0);
        assert!(w.play.is_running() && w.play.glow().is_some());
        w.show_at(2.0);
        let held = w.pose(1);
        assert!((held.scale - 1.04).abs() < 1e-3 && held.held == 1.0);
        assert_eq!(held.offset, vec2(3.0, -2.0));
        // Tenue sans bouger : plus rien à redessiner.
        assert!(!w.play.is_running());

        w.put(3.0);
        // Aucun saut au relâchement, même après une longue pause.
        assert!((w.pose(1).offset - vec2(3.0, -2.0)).length() < 1e-3);
        assert_eq!(w.play.waves().count(), 1);
        assert_eq!(w.play.sparks().count(), 1);
        let mut least = 1.0_f32;
        for k in 1..90 {
            w.show_at(3.0 + f64::from(k) / 60.0);
            least = least.min(w.pose(1).scale);
        }
        assert!(least < 0.985 && least > 0.93, "{least}");
        assert_eq!(w.pose(1), Pose::REST);
        assert!(!w.play.is_running() && w.play.glow().is_none());
    }

    #[test]
    fn neighbours_shiver_a_few_pixels_and_the_far_ones_do_not() {
        let mut w = World::new(6);
        w.take(0);
        w.show_at(1.0);
        w.put(1.5);
        let mut most = [0.0_f32; 6];
        for k in 1..90 {
            w.show_at(1.5 + f64::from(k) / 60.0);
            for (i, most) in most.iter_mut().enumerate() {
                *most = most.max(w.pose(i).offset.length());
            }
        }
        assert!(most[1] > 1.0 && most[1] < 8.0, "{most:?}");
        assert_eq!(most[4], 0.0);
        assert!(!w.play.is_running());
    }

    #[test]
    fn a_created_card_pops_past_its_size_with_one_wave() {
        let mut w = World::new(2);
        w.add(1);
        w.show_at(1.0);
        assert!(w.pose(2).scale < 0.6);
        let mut most = 0.0_f32;
        for k in 1..90 {
            w.show_at(1.0 + f64::from(k) / 60.0);
            most = most.max(w.pose(2).scale);
            assert!(w.play.waves().count() <= 1);
        }
        assert!(most > 1.02 && most < 1.1, "{most}");
        assert!(!w.play.is_running());
    }

    #[test]
    fn a_batch_stays_sober() {
        let mut w = World::new(2);
        w.add(200);
        w.show_at(1.0);
        assert!(w.play.waves.len() <= BATCH_WAVES);
        assert!(w.play.sparks.is_empty());
        assert_eq!(w.pose(50), Pose::REST);
        // Des créations en rafale ne s'accumulent pas non plus.
        for k in 0..60 {
            w.add(1);
            w.show_at(2.0 + f64::from(k) / 60.0);
            assert!(w.play.waves.len() <= MAX_WAVES && w.play.sparks.len() <= MAX_BURSTS);
        }
    }

    #[test]
    fn a_big_selection_lifts_only_the_card_in_hand() {
        let mut w = World::new(40);
        w.held = w.cards.iter().map(|c| c.id).collect();
        w.gesture = true;
        w.show_at(1.0);
        w.show_at(2.0);
        assert!(w.pose(0).scale > 1.0);
        assert_eq!(w.pose(1), Pose::REST);
        w.put(3.0);
        assert_eq!(w.play.waves.len(), 1);
    }

    #[test]
    fn a_card_moved_without_a_gesture_slides_to_its_place() {
        let mut w = World::new(2);
        w.cards[1].rect = w.cards[1].rect.translate(vec2(0.0, 80.0));
        w.revision += 1;
        w.show_at(1.0);
        assert!((w.pose(1).offset - vec2(0.0, -80.0)).length() < 1e-3);
        w.show_at(1.1);
        let left = -w.pose(1).offset.y;
        assert!(left > 5.0 && left < 75.0, "{left}");
        w.show_at(3.0);
        assert_eq!(w.pose(1), Pose::REST);
    }

    #[test]
    fn a_new_arrow_is_drawn_then_nudges_its_target() {
        let mut w = World::new(2);
        let id = DependencyId::new();
        w.arrows.push(Arrow {
            id,
            to: w.cards[1].id,
        });
        w.revision += 1;
        w.show_at(1.0);
        assert_eq!(w.play.traces().next(), Some((id, 0.0)));
        assert_eq!(w.play.waves().count(), 0, "la flèche n'est pas arrivée");
        w.show_at(1.25);
        assert_eq!(w.play.waves().count(), 1);
        assert!(w.pose(1).scale > 1.0);
        w.show_at(3.0);
        assert_eq!(w.play.traces().count(), 0);
        assert!(!w.play.is_running());
    }

    #[test]
    fn without_effects_only_the_cards_move() {
        let mut w = World::new(3);
        w.effects = EffectsIntensity::None;
        w.take(1);
        w.show_at(1.0);
        w.show_at(1.3);
        assert!(w.pose(1).scale > 1.0);
        assert!(w.play.glow().is_none());
        w.put(2.0);
        w.add(1);
        w.show_at(2.05);
        assert!(w.play.waves.is_empty() && w.play.sparks.is_empty());
        assert_eq!(w.pose(0), Pose::REST);
        assert!(w.pose(3).scale < 1.0);
    }

    #[test]
    fn from_afar_nothing_decorates() {
        let mut w = World::new(3);
        w.near = false;
        w.add(1);
        w.show_at(1.0);
        assert!(w.play.waves.is_empty() && w.play.sparks.is_empty());
    }

    #[test]
    fn without_motion_or_during_a_review_everything_is_in_place() {
        for motion in [true, false] {
            let mut w = World::new(3);
            w.motion = motion;
            w.quiet = motion;
            w.cards[0].rect = w.cards[0].rect.translate(vec2(90.0, 0.0));
            w.add(1);
            w.show_at(1.0);
            assert!(!w.play.is_running());
            assert!((0..4).all(|i| w.pose(i) == Pose::REST));
            // Rien ne se rattrape plus tard.
            (w.motion, w.quiet) = (true, false);
            w.show_at(1.1);
            assert!(!w.play.is_running());
        }
    }
}
