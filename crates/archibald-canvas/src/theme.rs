//! Identité visuelle « Atelier clair ».
//!
//! Un atelier lumineux : fond gris très clair, cartes blanches aux coins généreux posées sur des
//! ombres douces, un seul accent vif (vermillon) pour l'action principale et la sélection, un bleu
//! franc pour le focus clavier et les liens. Le sombre en est la version de nuit, mêmes rôles.
//! Les mouvements sont des ressorts courts : ils accompagnent un changement, jamais ne le retardent.

use crate::ChangeMark;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak,
    Shadow, Stroke, TextStyle, Theme, Visuals,
    epaint::{Margin, text::VariationCoords},
    style::WidgetVisuals,
    vec2,
};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    /// Fond du graphe.
    pub canvas_background: Color32,
    /// Trame discrète du graphe.
    pub grid: Color32,
    /// Barres, inspecteur, menus, fenêtres.
    pub panel: Color32,
    /// Nœuds, champs de saisie.
    pub card_background: Color32,
    /// Survol, entête de nœud, lignes alternées.
    pub alternate_card_background: Color32,
    /// Fond des champs de saisie, un ton sous le panneau qui les porte.
    pub field: Color32,
    /// Texte principal, murs, flèches de dépendance.
    pub text: Color32,
    /// Texte secondaire.
    pub secondary_text: Color32,
    /// Filets et bordures de séparation (décoratif).
    pub separator: Color32,
    /// Contour des contrôles interactifs.
    pub control_outline: Color32,
    /// Vermillon : action principale et sélection. Toujours avec `on_accent` dessus.
    pub accent: Color32,
    pub accent_hover: Color32,
    pub on_accent: Color32,
    /// Anneau de focus clavier, liens, flèches de type (attribut → classe).
    pub project_type: Color32,
    pub warning: Color32,
    pub error: Color32,
    /// Relecture d'une transaction. Toujours avec un signe : « + », « ~ », « − ».
    pub added: Color32,
    pub modified: Color32,
    pub removed: Color32,
    /// Points d'entrée (tâches, endpoints HTTP) : contour, pastille, étiquette. Toujours doublé
    /// d'une forme (flèche), d'une pastille et d'une étiquette écrite.
    pub entry: Color32,
    /// Glyphe posé sur une pastille `entry`.
    pub on_entry: Color32,
    /// Point de sortie : contour, pastille, étiquette.
    pub exit: Color32,
    /// Glyphe posé sur une pastille `exit`.
    pub on_exit: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Palette {
    pub const LIGHT: Self = Self {
        dark: false,
        canvas_background: rgb(0xF3F4F6),
        grid: rgb(0xE4E6EA),
        panel: rgb(0xFFFFFF),
        card_background: rgb(0xFFFFFF),
        alternate_card_background: rgb(0xF1F2F5),
        field: rgb(0xF7F8FA),
        text: rgb(0x15171C),
        secondary_text: rgb(0x4B5260),
        separator: rgb(0xE3E5EA),
        control_outline: rgb(0x828996),
        accent: rgb(0xFF6B3D),
        accent_hover: rgb(0xFF8257),
        on_accent: rgb(0x1C0F09),
        project_type: rgb(0x1F5BD8),
        warning: rgb(0xA14A07),
        error: rgb(0xC2261C),
        added: rgb(0x0E7A3D),
        modified: rgb(0x7C3AED),
        removed: rgb(0xB42318),
        entry: rgb(0x0E7490),
        on_entry: rgb(0xFFFFFF),
        exit: rgb(0x9D2C7A),
        on_exit: rgb(0xFFFFFF),
    };

    pub const DARK: Self = Self {
        dark: true,
        canvas_background: rgb(0x101216),
        grid: rgb(0x1B1E24),
        panel: rgb(0x16181D),
        card_background: rgb(0x1C1F26),
        alternate_card_background: rgb(0x262A33),
        field: rgb(0x121419),
        text: rgb(0xECEEF2),
        secondary_text: rgb(0xA6ACB8),
        separator: rgb(0x2A2E37),
        control_outline: rgb(0x737B88),
        accent: rgb(0xFF7A4D),
        accent_hover: rgb(0xFF9068),
        on_accent: rgb(0x1C0F09),
        project_type: rgb(0x7AA7FF),
        warning: rgb(0xF5B651),
        error: rgb(0xFF8A80),
        added: rgb(0x4ADE80),
        modified: rgb(0xC4A5FF),
        removed: rgb(0xFF9A8F),
        entry: rgb(0x3DC6E0),
        on_entry: rgb(0x06222A),
        exit: rgb(0xF08FCB),
        on_exit: rgb(0x35062A),
    };

    /// Ombre douce : légère sur le clair, plus dense la nuit pour détacher les cartes du fond.
    pub fn soft_shadow(&self, strength: f32) -> Shadow {
        let alpha = if self.dark { 0.42 } else { 0.07 } * strength;
        Shadow {
            offset: [0, (6.0 * strength).round() as i8],
            blur: (18.0 * strength).round().clamp(0.0, 255.0) as u8,
            spread: 0,
            color: Color32::from_black_alpha((alpha * 255.0).round().clamp(0.0, 255.0) as u8),
        }
    }

    /// Ombre de contact, serrée sous une carte : elle la pose sur la table avant que l'ombre
    /// douce ne la détache.
    pub fn contact_shadow(&self) -> Shadow {
        let alpha = if self.dark { 0.45 } else { 0.06 };
        Shadow {
            offset: [0, 1],
            blur: 3,
            spread: 0,
            color: Color32::from_black_alpha((alpha * 255.0_f32).round() as u8),
        }
    }

    /// Halo de sélection autour d'une carte : l'accent, très allégé.
    pub fn selection_halo(&self) -> Color32 {
        self.accent
            .gamma_multiply(if self.dark { 0.22 } else { 0.16 })
    }

    /// Flèche de type au repos : lisible sans disputer l'attention aux dépendances.
    pub fn pencil_faint(&self) -> Color32 {
        self.canvas_background
            .lerp_to_gamma(self.project_type, 0.55)
    }

    /// Fond d'une référence : entre la table et la carte, elle « n'est pas ici ».
    pub fn reference_fill(&self) -> Color32 {
        self.canvas_background
            .lerp_to_gamma(self.card_background, 0.5)
    }

    /// Onde et éclats autour d'une carte sans couleur propre. Décoratif, et bref.
    pub fn echo(&self) -> Color32 {
        self.canvas_background
            .lerp_to_gamma(self.secondary_text, 0.75)
    }

    /// Points de la trame éclairés autour d'une carte tenue. Décoratif.
    pub fn grid_lit(&self) -> Color32 {
        self.canvas_background
            .lerp_to_gamma(self.accent, if self.dark { 0.75 } else { 0.85 })
    }

    /// Hachures d'un système externe. Décoratives : le genre se lit aussi à l'icône, à
    /// l'étiquette et au fond.
    pub fn hatch(&self) -> Color32 {
        self.separator.lerp_to_gamma(self.control_outline, 0.45)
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

/// Rayons des coins : contrôles, cartes (nœuds, menus, notifications), fenêtres.
pub const RADIUS_CONTROL: u8 = 10;
pub const RADIUS_CARD: u8 = 14;
pub const RADIUS_WINDOW: u8 = 16;

/// Durées et courbes communes, pour que tout bouge de la même façon.
pub mod motion {
    /// Survols, focus, changements de couleur.
    pub const QUICK_DURATION: f32 = 0.14;
    /// Sélection, apparition d'une carte, glissement d'une notification.
    pub const SPRING_DURATION: f32 = 0.38;

    /// Ressort court : dépasse un peu sa cible puis s'y pose (même courbe que
    /// `cubic-bezier(.34, 1.56, .64, 1)` de la maquette).
    pub fn spring(t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let c1 = 1.70158 * 1.2;
        let c3 = c1 + 1.0;
        1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
    }

    /// Décélération douce, sans dépassement.
    pub fn ease_out(t: f32) -> f32 {
        1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
    }
}

/// Polices nommées, en plus de `Proportional` (Inter) et `Monospace` (IBM Plex Mono).
pub fn medium_font() -> FontFamily {
    FontFamily::Name("medium".into())
}
pub fn semibold_font() -> FontFamily {
    FontFamily::Name("semibold".into())
}
/// Titres (Plus Jakarta Sans) : noms des nœuds, de l'élément inspecté, titres de section et de
/// fenêtre. Le texte courant, y compris ses mises en valeur, reste en Inter.
pub fn title_font() -> FontFamily {
    FontFamily::Name("display".into())
}

/// Installe polices, styles clair et foncé. À appeler une fois au démarrage.
pub fn install_theme(ctx: &Context) {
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
            (TextStyle::Button, FontId::new(14.0, medium_font())),
            (TextStyle::Heading, FontId::new(18.0, title_font())),
            (
                TextStyle::Monospace,
                FontId::new(13.0, FontFamily::Monospace),
            ),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.interact_size.y = 32.0;
        style.spacing.menu_margin = Margin::same(8);
        style.spacing.window_margin = Margin::same(20);
        style.animation_time = motion::QUICK_DURATION;
    });
}

/// Inter est variable : ses trois graisses viennent du même fichier, réglé par l'axe `wght`.
static INTER: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");

fn inter(weight: f32) -> FontData {
    let tweak = FontTweak {
        coords: VariationCoords::new([(b"wght", weight)]),
        ..FontTweak::default()
    };
    FontData::from_static(INTER).tweak(tweak)
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    // Les polices d'origine d'egui restent en secours (symboles, emoji).
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let mut add = |name: &str, data: FontData, family: FontFamily| {
        fonts.font_data.insert(name.to_owned(), Arc::new(data));
        let list = fonts.families.entry(family).or_insert(fallback.clone());
        list.insert(0, name.to_owned());
    };
    add("inter", inter(400.0), FontFamily::Proportional);
    add("inter-medium", inter(500.0), medium_font());
    add("inter-semibold", inter(600.0), semibold_font());
    let jakarta = include_bytes!("../assets/fonts/PlusJakartaSans-Bold.ttf");
    add("jakarta", FontData::from_static(jakarta), title_font());
    let mono = include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf");
    add(
        "plex-mono",
        FontData::from_static(mono),
        FontFamily::Monospace,
    );
    fonts
}

fn visuals(p: &Palette) -> Visuals {
    let mut v = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    let radius = CornerRadius::same(RADIUS_CONTROL);
    let widget = |fill: Color32, border: Color32, text: Color32| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0, border),
        corner_radius: radius,
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    };
    v.widgets.noninteractive = widget(p.panel, p.separator, p.text);
    v.widgets.inactive = widget(p.field, p.control_outline, p.text);
    v.widgets.hovered = widget(p.alternate_card_background, p.secondary_text, p.text);
    v.widgets.active = widget(p.alternate_card_background, p.project_type, p.text);
    v.widgets.active.bg_stroke.width = 2.0;
    v.widgets.open = widget(p.alternate_card_background, p.secondary_text, p.text);
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, p.on_accent);
    v.hyperlink_color = p.project_type;
    v.weak_text_color = Some(p.secondary_text);
    v.faint_bg_color = p.alternate_card_background;
    v.extreme_bg_color = p.field;
    v.code.bg_color = p.alternate_card_background;
    v.warn_fg_color = p.warning;
    v.error_fg_color = p.error;
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.window_stroke = Stroke::new(1.0, p.separator);
    v.window_corner_radius = CornerRadius::same(RADIUS_WINDOW);
    v.menu_corner_radius = CornerRadius::same(RADIUS_CARD);
    v.window_shadow = p.soft_shadow(2.0);
    v.popup_shadow = p.soft_shadow(1.4);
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
                ("sheet", p.card_background),
                ("sheet_alt", p.alternate_card_background),
                ("field", p.field),
            ];
            for (ground_name, ground) in grounds {
                for (name, c) in [
                    ("ink", p.text),
                    ("ink_soft", p.secondary_text),
                    ("pencil", p.project_type),
                    ("warning", p.warning),
                    ("error", p.error),
                    ("added", p.added),
                    ("modified", p.modified),
                    ("removed", p.removed),
                    ("entry", p.entry),
                    ("exit", p.exit),
                ] {
                    let r = contrast(c, ground);
                    assert!(r >= 4.5, "dark={} {name} on {ground_name}: {r:.2}", p.dark);
                }
                let r = contrast(p.control_outline, ground);
                assert!(r >= 3.0, "dark={} control on {ground_name}: {r:.2}", p.dark);
            }
            assert!(contrast(p.on_accent, p.accent) >= 4.5);
            assert!(contrast(p.on_accent, p.accent_hover) >= 4.5);
            assert!(contrast(p.text, p.canvas_background) >= 4.5);
            assert!(
                contrast(p.on_entry, p.entry) >= 4.5,
                "dark={} on_entry",
                p.dark
            );
            assert!(
                contrast(p.on_exit, p.exit) >= 4.5,
                "dark={} on_exit",
                p.dark
            );
            for c in [
                p.project_type,
                p.added,
                p.modified,
                p.removed,
                p.entry,
                p.exit,
            ] {
                assert!(contrast(c, p.canvas_background) >= 4.5);
            }
        }
    }

    #[test]
    fn the_spring_starts_and_ends_on_its_marks_and_overshoots_between() {
        assert!(motion::spring(0.0).abs() < 1e-6);
        assert!((motion::spring(1.0) - 1.0).abs() < 1e-6);
        let peak = (0..=100)
            .map(|i| motion::spring(i as f32 / 100.0))
            .fold(0.0, f32::max);
        assert!(peak > 1.02 && peak < 1.15, "{peak}");
        assert!((motion::ease_out(1.0) - 1.0).abs() < 1e-6);
    }

    /// Chaque famille nommée a sa propre graisse : une coordonnée de variation oubliée
    /// rendrait silencieusement tout en Inter normal.
    #[test]
    fn each_named_family_has_its_own_weight() {
        let ctx = Context::default();
        install_theme(&ctx);
        // Une image suffit à charger les polices ; ses textures ne vont nulle part.
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let width = |family: FontFamily| {
            ctx.fonts_mut(|f| {
                f.layout_no_wrap(
                    "Architecture".into(),
                    FontId::new(40.0, family),
                    Color32::WHITE,
                )
                .size()
                .x
            })
        };
        let (regular, medium, semibold, display) = (
            width(FontFamily::Proportional),
            width(medium_font()),
            width(semibold_font()),
            width(title_font()),
        );
        assert!(
            regular < medium && medium < semibold,
            "{regular} {medium} {semibold}"
        );
        assert!(
            (display - semibold).abs() > 0.5,
            "titres : même police que le texte"
        );
    }
}
