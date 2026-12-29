//! Textes mis en forme par egui, gardés tant que ni le zoom, ni les couleurs, ni l'atlas de
//! polices ne changent.

use crate::{
    layout::{Face, LABEL_SPACING, Line, Measure, NodeLayout, wrap},
    paint::tone_color,
    theme::{self, Palette},
};
use egui::{
    Align, Color32, Context, FontFamily, FontId, Galley, TextFormat, emath::Vec2, text::LayoutJob,
};
use std::{collections::HashMap, sync::Arc};

/// Paliers de taille par doublement du zoom : assez fins pour ne pas se voir, assez rares pour ne
/// pas remplir l'atlas pendant un zoom continu.
const STEPS_PER_OCTAVE: f32 = 12.0;

/// Palier immédiatement inférieur : un texte n'est jamais plus large que prévu.
pub fn zoom_step(zoom: f32) -> i32 {
    (zoom.max(0.01).log2() * STEPS_PER_OCTAVE + 0.01).floor() as i32
}

pub fn step_zoom(step: i32) -> f32 {
    (step as f32 / STEPS_PER_OCTAVE).exp2()
}

pub fn family(face: Face) -> FontFamily {
    match face {
        Face::Sans => FontFamily::Proportional,
        Face::Medium => theme::medium_font(),
        Face::Strong | Face::Label => theme::semibold_font(),
        Face::Title => theme::title_font(),
        Face::Mono => FontFamily::Monospace,
    }
}

/// Textes d'un nœud au palier `step`.
#[derive(Default)]
pub struct NodeText {
    step: Option<(i32, bool)>,
    pub galleys: Vec<Arc<Galley>>,
}

impl NodeText {
    /// Toutes les lignes du nœud, une galley par ligne.
    pub fn full(&mut self, ctx: &Context, layout: &NodeLayout, step: i32, p: &Palette) {
        if self.step == Some((step, false)) {
            return;
        }
        let zoom = step_zoom(step);
        let lines = layout
            .lines
            .iter()
            .map(|line| layout_line(ctx, line, zoom, p));
        self.galleys = lines.collect();
        self.step = Some((step, false));
    }

    /// De loin : le nom seul, à une taille lisible, centré dans `room` (en pixels d'écran).
    /// Le nom de loin est déjà prêt pour ce palier.
    pub fn named_at(&self, step: i32) -> bool {
        self.step == Some((step, true))
    }

    pub fn name(
        &mut self,
        m: &mut FontMeasure<'_>,
        name: &str,
        face: Face,
        step: i32,
        room: Vec2,
        color: Color32,
    ) {
        if self.step == Some((step, true)) {
            return;
        }
        self.step = Some((step, true));
        self.galleys.clear();
        let size = (step_zoom(step) * 24.0).clamp(9.0, 15.0).round();
        let Some((lines, size, _)) = fit_name(name, face, size, room, m) else {
            return;
        };
        let font = FontId::new(size, family(face));
        let mut job = LayoutJob::simple(lines.join("\n"), font, color, f32::INFINITY);
        job.halign = Align::Center;
        self.galleys.push(m.ctx.fonts_mut(|f| f.layout_job(job)));
    }
}

/// Vrai si `name` s'écrit en entier dans `room` à ce palier, sans rien abréger.
pub fn fits_whole(m: &mut dyn Measure, name: &str, face: Face, step: i32, room: Vec2) -> bool {
    let size = (step_zoom(step) * 24.0).clamp(9.0, 15.0).round();
    matches!(fit_name(name, face, size, room, m), Some((_, _, true)))
}

/// Le nom entier, quitte à l'écrire un peu plus petit ; abrégé seulement si rien d'autre ne tient.
/// Le booléen dit si le nom est entier.
fn fit_name(
    name: &str,
    face: Face,
    wanted: f32,
    room: Vec2,
    m: &mut dyn Measure,
) -> Option<(Vec<String>, f32, bool)> {
    const SMALLEST: f32 = 7.0;
    let mut fallback = None;
    let mut size = wanted;
    while size >= SMALLEST {
        // Le jambage peut mordre d'un pixel sur la marge.
        let rows = (((room.y + 2.0) / (size * 1.3)).floor() as usize).min(3);
        if rows > 0 && room.x >= size * 2.2 {
            let (lines, cut) = wrap(name, face, size, room.x - 0.5, rows, m);
            let whole = !cut && !is_torn(name, &lines);
            if whole {
                return Some((lines, size, true));
            }
            fallback.get_or_insert((lines, size));
        }
        size -= 1.0;
    }
    let (_, size) = fallback?;
    // Un mot abrégé se lit mieux qu'un mot déchiré sur deux lignes.
    let rows = (((room.y + 2.0) / (size * 1.3)).floor() as usize).clamp(1, 3);
    let found = (1..=rows).rev().find_map(|rows| {
        let (lines, _) = wrap(name, face, size, room.x - 0.5, rows, m);
        let clean = rows == 1 || !is_torn(name, &lines);
        clean.then_some(lines)
    });
    found.map(|lines| (lines, size, false))
}

/// Vrai si un mot est coupé en plein milieu entre deux de ces lignes, tirées de `name`.
fn is_torn(name: &str, lines: &[String]) -> bool {
    let mut rest = name;
    for line in &lines[..lines.len().saturating_sub(1)] {
        rest = rest.get(line.len()..).unwrap_or_default();
        let next = rest.chars().next();
        let before = line.chars().next_back();
        // Une minuscule après une lettre : ni une espace, ni une charnière, ni un idéogramme.
        if next.is_some_and(char::is_lowercase) && before.is_some_and(char::is_alphabetic) {
            return true;
        }
        rest = rest.trim_start();
    }
    false
}

fn layout_line(ctx: &Context, line: &Line, zoom: f32, p: &Palette) -> Arc<Galley> {
    let mut job = LayoutJob {
        break_on_newline: false,
        ..LayoutJob::default()
    };
    for span in &line.spans {
        let color = tone_color(p, span.tone);
        let font = FontId::new(line.size * zoom, family(span.face));
        let mut format = TextFormat::simple(font, color);
        if span.face == Face::Label {
            format.extra_letter_spacing = LABEL_SPACING * line.size * zoom;
        }
        job.append(&span.text, 0.0, format);
    }
    ctx.fonts_mut(|f| f.layout_job(job))
}

/// Détecte la remise à zéro de l'atlas de polices : les galleys gardées y pointent et deviennent
/// alors illisibles. egui vide son propre cache au même moment, donc une galley témoin demandée à
/// chaque image change d'adresse.
#[derive(Default)]
pub struct AtlasWatch {
    witness: Option<Arc<Galley>>,
}

impl AtlasWatch {
    pub fn was_reset(&mut self, ctx: &Context) -> bool {
        let font = FontId::new(12.0, FontFamily::Proportional);
        let now = ctx.fonts_mut(|f| f.layout_no_wrap("·".to_owned(), font, Color32::PLACEHOLDER));
        let same = self.witness.as_ref().is_some_and(|w| Arc::ptr_eq(w, &now));
        self.witness = Some(now);
        !same
    }
}

/// Avances des caractères, lues une fois dans les polices.
#[derive(Default)]
pub struct Advances(HashMap<(Face, char), f32>);

pub struct FontMeasure<'a> {
    pub ctx: &'a Context,
    pub advances: &'a mut Advances,
}

impl Measure for FontMeasure<'_> {
    fn advance(&mut self, face: Face, c: char) -> f32 {
        const SIZE: f32 = 48.0;
        let spacing = if face == Face::Label {
            LABEL_SPACING
        } else {
            0.0
        };
        let advance = *self.advances.0.entry((face, c)).or_insert_with(|| {
            let font = FontId::new(SIZE, family(face));
            let width = self.ctx.fonts_mut(|f| {
                if f.has_glyph(&font, c) {
                    return f.glyph_width(&font, c);
                }
                // Une case vide sera dessinée à sa place : elle n'a rien d'invisible.
                f.layout_no_wrap(c.into(), font, Color32::PLACEHOLDER)
                    .size()
                    .x
            });
            width / SIZE
        });
        advance + spacing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_never_exceed_the_zoom_and_are_exact_at_100_percent() {
        assert_eq!(step_zoom(zoom_step(1.0)), 1.0);
        for i in 10..300 {
            let zoom = i as f32 / 100.0;
            let text = step_zoom(zoom_step(zoom));
            assert!(text <= zoom * 1.001 && text > zoom * 0.94, "{zoom} {text}");
        }
    }

    #[test]
    fn a_character_no_font_can_draw_still_takes_room() {
        let ctx = Context::default();
        theme::install_theme(&ctx);
        let mut measured = [0.0; 3];
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let mut m = FontMeasure {
                ctx: ui.ctx(),
                advances: &mut Advances::default(),
            };
            measured = ['a', 'ت', '語'].map(|c| m.advance(Face::Title, c));
        });
        output.textures_delta.clear();
        assert!(measured.iter().all(|w| *w > 0.2), "{measured:?}");
    }

    #[test]
    fn far_names_shrink_before_they_are_cut() {
        use crate::layout::tests::Fixed;
        let fit = |name, width, height| {
            fit_name(
                name,
                Face::Title,
                10.0,
                egui::vec2(width, height),
                &mut Fixed,
            )
            .map(|(lines, size, _)| (lines, size))
        };
        let lines = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(fit("Stock", 60.0, 14.0), Some((lines(&["Stock"]), 10.0)));
        assert_eq!(
            fit("Catalogue", 40.0, 14.0),
            Some((lines(&["Catalogue"]), 8.0))
        );
        assert_eq!(
            fit("LigneDeCommande", 45.0, 40.0),
            Some((lines(&["LigneDe", "Commande"]), 10.0))
        );
        // Trop long à toute taille : abrégé sur une ligne plutôt que déchiré.
        assert_eq!(
            fit("anticonstitutionnellement", 45.0, 40.0),
            Some((lines(&["anticon…"]), 10.0))
        );
        assert_eq!(fit("Stock", 60.0, 5.0), None);
    }
}
