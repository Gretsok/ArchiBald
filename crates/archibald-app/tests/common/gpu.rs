//! Le rendu des captures : un seul périphérique graphique pour tout le programme de test.
//!
//! Par défaut, chaque harnais crée le sien, et commence par chercher les cartes graphiques. Sous
//! Linux, en CI, c'est lavapipe (rendu logiciel) qui dessine : pendant cette recherche, le chargeur
//! Vulkan décharge une bibliothèque de pilote alors qu'un test voisin, dans un autre fil, s'en sert
//! encore, et le programme plante (SIGSEGV). La recherche n'a donc lieu qu'une fois ; chaque
//! harnais garde son propre `Renderer`, donc ses propres textures.

use eframe::egui_wgpu::{RenderState, Renderer, RendererOptions};
use egui_kittest::{
    LazyRenderer,
    wgpu::{WgpuTestRenderer, create_render_state, default_wgpu_setup},
};
use std::sync::{Arc, OnceLock};

/// À donner à `HarnessBuilder::renderer` : rien n'est créé tant que le test ne prend pas de capture.
pub fn renderer() -> LazyRenderer {
    LazyRenderer::new(|| WgpuTestRenderer::from_render_state(render_state()))
}

fn render_state() -> RenderState {
    static SHARED: OnceLock<RenderState> = OnceLock::new();
    let shared = SHARED
        .get_or_init(|| create_render_state(default_wgpu_setup(), RendererOptions::PREDICTABLE));
    let renderer = Renderer::new(
        &shared.device,
        shared.target_format,
        RendererOptions::PREDICTABLE,
    );
    RenderState {
        renderer: Arc::new(egui::epaint::mutex::RwLock::new(renderer)),
        ..shared.clone()
    }
}
