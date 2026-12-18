//! Identité visuelle : la table à dessin d'un architecte.
//!
//! Papier calque froid, encre pétrole, et un seul accent : le jaune du mètre pliant. Les systèmes
//! sont des *pièces* (mur épais, portes là où passent les dépendances), les classes des *fiches*
//! (trait fin). Angles droits ou presque, aucune ombre floue, aucun dégradé.

use crate::ChangeMark;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke,
    TextStyle, Theme, Visuals, epaint::Margin, style::WidgetVisuals, vec2,
};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    /// Fond du graphe.
    pub table: Color32,
    /// Trame discrète du graphe.
    pub grid: Color32,
    /// Panneaux, barres, menus.
    pub panel: Color32,
    /// Nœuds, champs de saisie.
    pub sheet: Color32,
    /// Survol, entête de nœud, lignes alternées.
    pub sheet_alt: Color32,
    /// Texte principal, murs, flèches de dépendance.
    pub ink: Color32,
    /// Texte secondaire.
    pub ink_soft: Color32,
    /// Filets et bordures de séparation (décoratif).
    pub rule: Color32,
    /// Contour des contrôles interactifs.
    pub control: Color32,
    /// Jaune mètre pliant : action principale et sélection. Toujours avec `on_accent` dessus.
    pub accent: Color32,
    pub accent_hover: Color32,
    pub on_accent: Color32,
    /// Anneau de focus clavier, liens, flèches de type (attribut → classe).
    pub pencil: Color32,
    pub warning: Color32,
    pub error: Color32,
    /// Relecture d'une transaction. Toujours avec un signe : « + », « ~ », « − ».
    pub added: Color32,
    pub modified: Color32,
    pub removed: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Palette {
    pub const LIGHT: Self = Self {
        dark: false,
        table: rgb(0xDCE3E2),
        grid: rgb(0xC9D3D2),
        panel: rgb(0xEDF1F0),
        sheet: rgb(0xFAFCFB),
        sheet_alt: rgb(0xE3EAE9),
        ink: rgb(0x14262B),
        ink_soft: rgb(0x4A5D62),
        rule: rgb(0xC2CDCC),
        control: rgb(0x71858A),
        accent: rgb(0xF3C01C),
        accent_hover: rgb(0xFFD23F),
        on_accent: rgb(0x14262B),
        pencil: rgb(0x1F5FA8),
        warning: rgb(0x8A5300),
        error: rgb(0xB3261E),
        added: rgb(0x1B6538),
        modified: rgb(0x6A3D9A),
        removed: rgb(0xA32A20),
    };

    pub const DARK: Self = Self {
        dark: true,
        table: rgb(0x10191C),
        grid: rgb(0x1C282C),
        panel: rgb(0x172226),
        sheet: rgb(0x1F2C31),
        sheet_alt: rgb(0x2A3A40),
        ink: rgb(0xE6ECEA),
        ink_soft: rgb(0xA3B3B6),
        rule: rgb(0x33444A),
        control: rgb(0x78909A),
        accent: rgb(0xF3C01C),
        accent_hover: rgb(0xFFD75A),
        on_accent: rgb(0x14262B),
        pencil: rgb(0x8CBDF2),
        warning: rgb(0xF0B05A),
        error: rgb(0xFF9A8F),
        added: rgb(0x86D6A2),
        modified: rgb(0xCDB0F5),
        removed: rgb(0xFFA398),
    };

    /// Flèche de type au repos : lisible sans disputer l'attention aux dépendances.
    pub fn pencil_faint(&self) -> Color32 {
        self.table.lerp_to_gamma(self.pencil, 0.55)
    }

    /// Encre d'un changement relu.
    pub fn mark(&self, mark: ChangeMark) -> Color32 {
        match mark {
            ChangeMark::Added => self.added,
            ChangeMark::Modified => self.modified,
            ChangeMark::Removed => self.removed,
        }
    }

    pub fn of(ctx: &Context) -> &'static Self {
        match ctx.theme() {
            Theme::Dark => &Self::DARK,
            Theme::Light => &Self::LIGHT,
        }
    }
}

/// Polices nommées, en plus de `Proportional` (Plex Sans) et `Monospace` (Plex Mono).
pub fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Installe polices, styles clair et foncé. À appeler une fois au démarrage.
pub fn install(ctx: &Context) {
    ctx.set_fonts(fonts());
    for (theme, palette) in [
        (Theme::Light, &Palette::LIGHT),
        (Theme::Dark, &Palette::DARK),
    ] {
        ctx.set_visuals_of(theme, visuals(palette));
    }
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (
                TextStyle::Small,
                FontId::new(12.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, medium())),
            (TextStyle::Heading, FontId::new(18.0, semibold())),
            (
                TextStyle::Monospace,
                FontId::new(13.0, FontFamily::Monospace),
            ),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.spacing.interact_size.y = 28.0;
        style.spacing.menu_margin = Margin::same(6);
        style.spacing.window_margin = Margin::same(16);
    });
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    macro_rules! plex {
        ($name:literal, $file:literal, $family:expr) => {
            let data = FontData::from_static(include_bytes!(concat!("../assets/fonts/", $file)));
            fonts.font_data.insert($name.to_owned(), Arc::new(data));
            let family: FontFamily = $family;
            // Les polices d'origine d'egui restent en secours (symboles, emoji).
            let fallback = fonts.families[&FontFamily::Proportional].clone();
            let list = fonts.families.entry(family).or_insert(fallback);
            list.insert(0, $name.to_owned());
        };
    }
    plex!("plex-medium", "IBMPlexSans-Medium.ttf", medium());
    plex!("plex-semibold", "IBMPlexSans-SemiBold.ttf", semibold());
    plex!(
        "plex-mono",
        "IBMPlexMono-Regular.ttf",
        FontFamily::Monospace
    );
    plex!(
        "plex-sans",
        "IBMPlexSans-Regular.ttf",
        FontFamily::Proportional
    );
    fonts
}

fn visuals(p: &Palette) -> Visuals {
    let mut v = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    let radius = CornerRadius::same(2);
    let widget = |fill: Color32, border: Color32, text: Color32| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0, border),
        corner_radius: radius,
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    };
    v.widgets.noninteractive = widget(p.panel, p.rule, p.ink);
    v.widgets.inactive = widget(p.sheet, p.control, p.ink);
    v.widgets.hovered = widget(p.sheet_alt, p.ink, p.ink);
    v.widgets.active = widget(p.sheet_alt, p.pencil, p.ink);
    v.widgets.active.bg_stroke.width = 2.0;
    v.widgets.open = widget(p.sheet_alt, p.ink, p.ink);
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, p.on_accent);
    v.hyperlink_color = p.pencil;
    v.weak_text_color = Some(p.ink_soft);
    v.faint_bg_color = p.sheet_alt;
    v.extreme_bg_color = p.sheet;
    v.code.bg_color = p.sheet_alt;
    v.warn_fg_color = p.warning;
    v.error_fg_color = p.error;
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.window_stroke = Stroke::new(1.0, p.ink);
    v.window_corner_radius = radius;
    v.menu_corner_radius = radius;
    // Ombre franche et décalée, comme une feuille posée sur une autre.
    let shadow = Shadow {
        offset: [3, 3],
        blur: 0,
        spread: 0,
        color: p.ink.gamma_multiply(0.18),
    };
    v.window_shadow = shadow;
    v.popup_shadow = shadow;
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f32 {
        let f = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// WCAG AA : 4,5 pour le texte, 3 pour les éléments graphiques utiles.
    #[test]
    fn contrasts_meet_wcag_aa() {
        for p in [&Palette::LIGHT, &Palette::DARK] {
            let grounds = [
                ("panel", p.panel),
                ("sheet", p.sheet),
                ("sheet_alt", p.sheet_alt),
            ];
            for (ground_name, ground) in grounds {
                for (name, c) in [
                    ("ink", p.ink),
                    ("ink_soft", p.ink_soft),
                    ("pencil", p.pencil),
                    ("warning", p.warning),
                    ("error", p.error),
                    ("added", p.added),
                    ("modified", p.modified),
                    ("removed", p.removed),
                ] {
                    let r = contrast(c, ground);
                    assert!(r >= 4.5, "dark={} {name} on {ground_name}: {r:.2}", p.dark);
                }
                let r = contrast(p.control, ground);
                assert!(r >= 3.0, "dark={} control on {ground_name}: {r:.2}", p.dark);
            }
            assert!(contrast(p.on_accent, p.accent) >= 4.5);
            assert!(contrast(p.ink, p.table) >= 4.5);
            for c in [p.pencil, p.added, p.modified, p.removed] {
                assert!(contrast(c, p.table) >= 4.5);
            }
        }
    }
}
