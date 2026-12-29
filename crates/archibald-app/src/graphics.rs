//! Choix du moteur et de la carte graphiques.
//!
//! La bibliothèque prend d'elle-même la carte la plus puissante. Sur un portable à deux cartes,
//! c'est rarement celle de l'écran : chaque image passe de l'une à l'autre, et la puissante
//! s'endort dès que rien ne bouge. ArchiBald dessine peu et souvent sans avoir le focus : il y
//! gagnait des images perdues au réveil et payait deux pilotes en mémoire.

use eframe::{
    egui_wgpu::{SurfaceErrorAction, WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew},
    wgpu::{Backends, CurrentSurfaceTexture, PowerPreference},
};
use egui::Context;
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// Celui du système, sur la carte la plus économe : d'ordinaire celle de l'écran.
    Preferred,
    /// N'importe lequel, si le premier ne démarre pas.
    Any,
}

/// Les images que le système n'a pas laissé montrer. La bibliothèque en oublie certaines sans en
/// redemander : la fenêtre resterait telle quelle, parfois vide, jusqu'au prochain mouvement.
#[derive(Clone, Default)]
pub struct LostFrames(Arc<Lost>);

#[derive(Default)]
struct Lost {
    count: AtomicU32,
    ctx: OnceLock<Context>,
}

/// Avant de redemander une image refusée, pour ne pas insister sans fin.
const RETRY_AFTER: Duration = Duration::from_millis(100);

impl LostFrames {
    pub fn repaint_with(&self, ctx: &Context) {
        let _ = self.0.ctx.set(ctx.clone());
    }

    fn note(&self, status: &CurrentSurfaceTexture, action: SurfaceErrorAction) {
        // Fenêtre cachée : il n'y a rien à montrer, et elle se redessine en revenant.
        if matches!(status, CurrentSurfaceTexture::Occluded) {
            return;
        }
        let count = self.0.count.fetch_add(1, Ordering::Relaxed) + 1;
        if is_worth_logging(count) {
            log::warn!("image perdue ({count}) : {status:?}");
        }
        if let (SurfaceErrorAction::SkipFrame, Some(ctx)) = (action, self.0.ctx.get()) {
            ctx.request_repaint_after(RETRY_AFTER);
        }
    }
}

/// Les premières une par une, puis de loin en loin.
fn is_worth_logging(count: u32) -> bool {
    count <= 20 || count.is_multiple_of(100)
}

/// Note dans le journal la carte et le moteur retenus.
pub fn log_card(cc: &eframe::CreationContext<'_>) {
    if let Some(state) = &cc.wgpu_render_state {
        let card = state.adapter.get_info();
        log::info!(
            "carte graphique : {}, {:?}, {:?}, pilote {} {}",
            card.name,
            card.device_type,
            card.backend,
            card.driver,
            card.driver_info
        );
    }
}

/// `WGPU_BACKEND` et `WGPU_POWER_PREF` gardent le dernier mot, pour dépanner une machine.
pub fn configure(options: &mut WgpuConfiguration, engine: Engine) -> LostFrames {
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup {
        choose(
            setup,
            engine,
            Backends::from_env(),
            PowerPreference::from_env(),
        );
    }
    let lost = LostFrames::default();
    let (seen, decide) = (lost.clone(), options.on_surface_status.clone());
    options.on_surface_status = Arc::new(move |status| {
        let action = decide(status);
        seen.note(status, action);
        action
    });
    lost
}

fn choose(
    setup: &mut WgpuSetupCreateNew,
    engine: Engine,
    asked_backends: Option<Backends>,
    asked_power: Option<PowerPreference>,
) {
    if engine == Engine::Any {
        setup.instance_descriptor.backends = Backends::all();
        setup.power_preference = PowerPreference::None;
        return;
    }
    // Sous Windows, DirectX 12 est toujours là et n'a qu'un pilote à charger ; ailleurs, le choix
    // de la bibliothèque est déjà le moteur du système.
    let preferred = cfg!(windows).then_some(Backends::DX12);
    if let Some(backends) = asked_backends.or(preferred) {
        setup.instance_descriptor.backends = backends;
    }
    setup.power_preference = asked_power.unwrap_or(PowerPreference::LowPower);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(
        engine: Engine,
        backends: Option<Backends>,
        power: Option<PowerPreference>,
    ) -> (Backends, PowerPreference) {
        let mut setup = WgpuSetupCreateNew::without_display_handle();
        choose(&mut setup, engine, backends, power);
        (setup.instance_descriptor.backends, setup.power_preference)
    }

    #[test]
    fn the_card_of_the_screen_is_preferred() {
        let (backends, power) = chosen(Engine::Preferred, None, None);
        assert_eq!(power, PowerPreference::LowPower);
        if cfg!(windows) {
            assert_eq!(backends, Backends::DX12);
        } else {
            assert!(backends.contains(Backends::PRIMARY));
        }
    }

    #[test]
    fn the_user_can_impose_an_engine() {
        let asked = (Backends::VULKAN, PowerPreference::HighPerformance);
        let got = chosen(Engine::Preferred, Some(asked.0), Some(asked.1));
        assert_eq!(got, asked);
    }

    #[test]
    fn a_lost_frame_is_asked_again_unless_the_window_is_hidden() {
        let mut options = WgpuConfiguration::default();
        let lost = configure(&mut options, Engine::Preferred);
        let ctx = Context::default();
        lost.repaint_with(&ctx);
        let asked = Arc::new(AtomicU32::new(0));
        let counter = asked.clone();
        ctx.set_request_repaint_callback(move |_| {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        (options.on_surface_status)(&CurrentSurfaceTexture::Occluded);
        assert_eq!(asked.load(Ordering::Relaxed), 0);
        (options.on_surface_status)(&CurrentSurfaceTexture::Timeout);
        assert_eq!(asked.load(Ordering::Relaxed), 1);
        assert_eq!(lost.0.count.load(Ordering::Relaxed), 1);
    }

    /// Le second essai ne doit rien exclure, pas même ce qui a été imposé : sans fenêtre, plus
    /// rien ne marche.
    #[test]
    fn the_second_try_accepts_everything() {
        let (backends, _) = chosen(Engine::Any, Some(Backends::empty()), None);
        assert_eq!(backends, Backends::all());
    }
}
