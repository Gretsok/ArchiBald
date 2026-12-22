//! Petits mouvements de l'interface : une fenêtre qui s'ouvre, un bouton qu'on presse, un message
//! qui arrive. Ils accompagnent un changement sans jamais le retarder : l'action est faite à
//! l'image où elle est demandée, seul l'affichage la rejoint. Réglage « Animations » sur
//! « Réduites » : tout se pose directement à sa place.
//!
//! Les durées se comptent avec l'horloge d'egui, jamais celle du système : les tests avancent le
//! temps eux-mêmes et voient toujours la même image. Une image suivante n'est demandée que tant
//! qu'un mouvement est en cours.

use archibald_canvas::theme::motion::{QUICK_DURATION, ease_out, spring};
use egui::{Context, Id, Pos2, Response, Ui, emath::TSTransform, layers::ShapeIdx, vec2};

/// Ouverture d'une fenêtre ou d'un menu.
pub const OPEN: f32 = 0.2;
/// Enfoncement d'un bouton : presque immédiat, c'est le retour qui rebondit.
const PRESS: f32 = 0.08;
/// Profondeur de l'enfoncement.
const PRESSED_SCALE: f32 = 0.96;

fn enabled_id() -> Id {
    Id::unique("archibald-motion")
}

/// Active ou coupe les animations, celles d'egui comprises (fondus, dépliages, défilements).
pub fn set_animations_enabled(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(enabled_id(), on));
    ctx.all_styles_mut(|style| style.animation_time = if on { QUICK_DURATION } else { 0.0 });
}

pub fn are_animations_enabled(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(enabled_id())).unwrap_or(true)
}

fn now(ctx: &Context) -> f64 {
    ctx.input(|i| i.time)
}

/// Avancement de 0 à 1, au bout de `duration` secondes depuis `start`. Demande l'image suivante
/// tant qu'il n'est pas arrivé.
fn progress(ctx: &Context, start: f64, duration: f32) -> f32 {
    if !are_animations_enabled(ctx) || duration <= 0.0 {
        return 1.0;
    }
    let t = ((now(ctx) - start) as f32 / duration).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    t
}

/// Avancement de l'apparition de `id`, à appeler à chaque image où il est montré : repart de zéro
/// quand il revient après une absence.
pub fn appearance_progress(ctx: &Context, id: Id, duration: f32) -> f32 {
    let key = id.with("appear");
    let pass = ctx.cumulative_pass_nr();
    let time = now(ctx);
    let start = ctx.data_mut(|d| {
        let start = match d.get_temp::<(u64, f64)>(key) {
            // Une image peut être recommencée : un trou d'une passe n'est pas une absence.
            Some((last, start)) if last + 2 >= pass => start,
            _ => time,
        };
        d.insert_temp(key, (pass, start));
        start
    });
    progress(ctx, start, duration)
}

/// Secondes écoulées depuis l'apparition de `id` (voir [`appearance_progress`]), sans dépasser `until` ;
/// l'image suivante n'est demandée que jusque-là. Sans animations : toujours `until`.
pub fn seconds_since_appearance(ctx: &Context, id: Id, until: f32) -> f32 {
    appearance_progress(ctx, id, until) * until
}

/// Battement déclenché quand `count` augmente : avancement de 0 à 1, `None` au repos.
pub fn pulse(ctx: &Context, id: Id, count: usize, duration: f32) -> Option<f32> {
    let key = id.with("pulse");
    let time = now(ctx);
    let start = ctx.data_mut(|d| {
        let (last, start) = d.get_temp::<(usize, f64)>(key).unwrap_or((count, f64::MIN));
        let start = if count > last { time } else { start };
        d.insert_temp(key, (count, start));
        start
    });
    let t = progress(ctx, start, duration);
    (t < 1.0).then_some(t)
}

/// Valeur qui glisse vers 1 quand `on`, vers 0 sinon (survol, focus, dépliage).
pub fn toggle_progress(ctx: &Context, id: Id, on: bool, duration: f32) -> f32 {
    let duration = if are_animations_enabled(ctx) {
        duration
    } else {
        0.0
    };
    ctx.animate_bool_with_time_and_easing(id, on, duration, ease_out)
}

/// Avancement du survol, de 0 à 1 ; un contrôle désactivé reste à 0.
pub fn hover_progress(response: &Response) -> f32 {
    let id = response.id.with("hover");
    toggle_progress(&response.ctx, id, response.hovered(), QUICK_DURATION)
}

/// État d'un bouton pressé, gardé d'une image à l'autre : relâché en plein enfoncement, il repart de
/// l'échelle où il en était au lieu de sauter.
#[derive(Clone, Copy)]
struct PressMotion {
    down: bool,
    since: f64,
    /// Échelle au moment du dernier changement.
    from: f32,
}

/// Échelle d'un bouton : s'enfonce à l'appui, revient en rebondissant au relâchement.
pub fn press_scale(ctx: &Context, id: Id, down: bool) -> f32 {
    if !are_animations_enabled(ctx) {
        return 1.0;
    }
    let key = id.with("press");
    let time = now(ctx);
    let state = ctx.data(|d| d.get_temp::<PressMotion>(key));
    let state = state.unwrap_or(PressMotion {
        down: false,
        since: f64::MIN,
        from: 1.0,
    });
    let scale_of = |state: PressMotion| {
        if state.down {
            let t = progress(ctx, state.since, PRESS);
            state.from + (PRESSED_SCALE - state.from) * ease_out(t)
        } else {
            let t = progress(
                ctx,
                state.since,
                archibald_canvas::theme::motion::SPRING_DURATION,
            );
            state.from + (1.0 - state.from) * spring(t)
        }
    };
    let state = if state.down == down {
        state
    } else {
        let changed = PressMotion {
            down,
            since: time,
            from: scale_of(state),
        };
        ctx.data_mut(|d| d.insert_temp(key, changed));
        changed
    };
    scale_of(state)
}

/// Agrandissement de `scale` autour de `center`.
pub fn scaled_about(center: Pos2, scale: f32) -> TSTransform {
    TSTransform::new(center.to_vec2() * (1.0 - scale), scale)
}

/// Fenêtre ou menu qui s'ouvre : léger agrandissement depuis `origin`, et une montée de quelques
/// points. `t` va de 0 à 1.
pub fn opening(origin: Pos2, t: f32) -> TSTransform {
    let eased = ease_out(t);
    let rise = TSTransform::from_translation(vec2(0.0, 6.0 * (1.0 - eased)));
    rise * scaled_about(origin, 0.96 + 0.04 * eased)
}

/// Dessine avec `paint`, puis déplace ce qui a été dessiné. Ne change que l'image : les clics
/// tombent toujours à la place finale, si bien que rien n'attend la fin du mouvement.
pub fn paint_transformed<R>(
    ui: &mut Ui,
    transform: TSTransform,
    paint: impl FnOnce(&mut Ui) -> R,
) -> R {
    if transform == TSTransform::IDENTITY {
        return paint(ui);
    }
    let layer = ui.layer_id();
    let next =
        |ctx: &Context| ctx.graphics(|g| g.get(layer).map_or(ShapeIdx(0), |list| list.next_idx()));
    let start = next(ui.ctx());
    let out = paint(ui);
    let end = next(ui.ctx());
    ui.ctx()
        .graphics_mut(|g| g.entry(layer).transform_range(start, end, transform));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fait tourner une image au temps `time` ; renvoie la valeur calculée et si une image
    /// suivante a été demandée.
    fn frame<R>(ctx: &Context, time: f64, f: impl FnOnce(&Context) -> R) -> (R, bool) {
        let input = egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        let mut f = Some(f);
        let mut out = None;
        let mut output = ctx.run_ui(input, |ui| {
            if let Some(f) = f.take() {
                out = Some(f(ui.ctx()));
            }
        });
        // Aucune carte graphique ici pour recevoir les textures.
        output.textures_delta.clear();
        let wants = output
            .viewport_output
            .values()
            .any(|v| v.repaint_delay.is_zero());
        (out.unwrap_or_else(|| unreachable!()), wants)
    }

    /// Un contexte dont les premières images, qui en demandent toujours une suivante, sont passées.
    fn settled() -> Context {
        let ctx = Context::default();
        for _ in 0..3 {
            frame(&ctx, 0.0, |_| ());
        }
        ctx
    }

    #[test]
    fn an_appearance_runs_then_rests() {
        let ctx = settled();
        let id = Id::unique("fenêtre");
        let (start, busy) = frame(&ctx, 1.0, |ctx| appearance_progress(ctx, id, OPEN));
        assert!(start < 0.1 && busy);
        let (middle, busy) = frame(&ctx, 1.1, |ctx| appearance_progress(ctx, id, OPEN));
        assert!(middle > 0.3 && middle < 0.7 && busy, "{middle}");
        let (end, _) = frame(&ctx, 1.5, |ctx| appearance_progress(ctx, id, OPEN));
        assert!((end - 1.0).abs() < f32::EPSILON);
        // egui accorde toujours une image de plus après une demande ; plus rien ensuite.
        let (_, busy) = frame(&ctx, 1.6, |ctx| appearance_progress(ctx, id, OPEN));
        assert!(!busy);
    }

    #[test]
    fn reduced_motion_puts_everything_in_place_at_once() {
        let ctx = settled();
        set_animations_enabled(&ctx, false);
        let id = Id::unique("bouton");
        let (shown, busy) = frame(&ctx, 1.0, |ctx| appearance_progress(ctx, id, OPEN));
        assert!((shown - 1.0).abs() < f32::EPSILON && !busy);
        let (scale, busy) = frame(&ctx, 1.0, |ctx| press_scale(ctx, id, true));
        assert!((scale - 1.0).abs() < f32::EPSILON && !busy);
        let (beat, busy) = frame(&ctx, 1.0, |ctx| {
            pulse(ctx, id, 1, 0.5);
            pulse(ctx, id, 2, 0.5)
        });
        assert!(beat.is_none() && !busy);
        assert!(ctx.global_style().animation_time.abs() < f32::EPSILON);
    }

    #[test]
    fn a_pressed_button_sinks_then_bounces_back() {
        let ctx = settled();
        let id = Id::unique("bouton");
        frame(&ctx, 1.0, |ctx| press_scale(ctx, id, true));
        let (down, _) = frame(&ctx, 1.2, |ctx| press_scale(ctx, id, true));
        assert!((down - PRESSED_SCALE).abs() < 1e-4, "{down}");
        frame(&ctx, 1.3, |ctx| press_scale(ctx, id, false));
        let bounced = (1..40)
            .map(|i| {
                frame(&ctx, 1.3 + f64::from(i) * 0.01, |c| {
                    press_scale(c, id, false)
                })
                .0
            })
            .fold(0.0, f32::max);
        assert!(bounced > 1.0, "overshoots a little: {bounced}");
        let (rest, busy) = frame(&ctx, 2.5, |ctx| press_scale(ctx, id, false));
        assert!((rest - 1.0).abs() < 1e-4 && !busy);
    }

    #[test]
    fn a_pulse_beats_only_when_the_count_grows() {
        let ctx = settled();
        let id = Id::unique("compteur");
        let (first, _) = frame(&ctx, 1.0, |ctx| pulse(ctx, id, 2, 0.5));
        assert!(first.is_none(), "already there when first seen");
        let (fewer, _) = frame(&ctx, 1.1, |ctx| pulse(ctx, id, 1, 0.5));
        assert!(fewer.is_none());
        let (more, busy) = frame(&ctx, 1.2, |ctx| pulse(ctx, id, 3, 0.5));
        assert!(more.is_some() && busy);
        let (after, _) = frame(&ctx, 2.0, |ctx| pulse(ctx, id, 3, 0.5));
        assert!(after.is_none());
        let (_, busy) = frame(&ctx, 2.1, |ctx| pulse(ctx, id, 3, 0.5));
        assert!(!busy);
    }
}
