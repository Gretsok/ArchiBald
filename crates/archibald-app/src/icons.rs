//! Icônes au trait fin, dessinées sur une grille de 16 × 16 : nettes à toutes les échelles et
//! toujours de la couleur du texte voisin.

use archibald_canvas::theme::Palette;
use egui::{Color32, IconData, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    System,
    Class,
    /// Accolades d'une structure, comme sur le graphe ; de même pour les trois suivants.
    Struct,
    Enumeration,
    /// « Prise » : d'autres se branchent à une interface.
    Interface,
    /// « Anneaux mêlés » d'un trait.
    Trait,
    Undo,
    Redo,
    Search,
    Export,
    More,
    Plus,
    Close,
    ChevronRight,
    ChevronDown,
    ArrowRight,
    ArrowLeft,
    Swap,
    Inspector,
    Warning,
    Check,
    Sync,
    Folder,
    Database,
    /// Genres de nœuds (maquette « Catalogue des genres ») : fenêtre d'une application.
    Application,
    /// Nuage d'un système externe.
    External,
    /// « Exécuter » : une action.
    Action,
    /// Horloge d'une tâche.
    Task,
    /// « Entrer » : un endpoint HTTP.
    Endpoint,
    /// « Sortir » : un appel HTTP, le pendant de l'endpoint.
    HttpCall,
    /// Feuille au coin plié : un fichier écrit.
    File,
    /// Enveloppe : un message publié.
    Message,
    /// Cloche : quelqu'un est prévenu.
    Notification,
    /// Flèche courbe d'un renvoi.
    Reference,
}

type Line = &'static [(f32, f32)];

impl Icon {
    fn lines(self) -> &'static [Line] {
        match self {
            // Une pièce et sa porte.
            Self::System => &[&[
                (13.0, 6.0),
                (13.0, 3.0),
                (3.0, 3.0),
                (3.0, 13.0),
                (13.0, 13.0),
                (13.0, 10.0),
            ]],
            // Une fiche et son en-tête.
            Self::Class => &[
                &[
                    (3.0, 2.5),
                    (13.0, 2.5),
                    (13.0, 13.5),
                    (3.0, 13.5),
                    (3.0, 2.5),
                ],
                &[(3.0, 6.0), (13.0, 6.0)],
                &[(5.5, 8.5), (10.5, 8.5)],
                &[(5.5, 11.0), (9.0, 11.0)],
            ],
            Self::Struct => &[
                &[
                    (6.0, 2.5),
                    (4.4, 3.4),
                    (4.4, 7.0),
                    (2.5, 8.0),
                    (4.4, 9.0),
                    (4.4, 12.6),
                    (6.0, 13.5),
                ],
                &[
                    (10.0, 2.5),
                    (11.6, 3.4),
                    (11.6, 7.0),
                    (13.5, 8.0),
                    (11.6, 9.0),
                    (11.6, 12.6),
                    (10.0, 13.5),
                ],
            ],
            Self::Enumeration => &[
                &[(6.5, 4.0), (13.5, 4.0)],
                &[(6.5, 8.0), (13.5, 8.0)],
                &[(6.5, 12.0), (13.5, 12.0)],
            ],
            Self::Interface => &[&[(1.5, 8.0), (6.5, 8.0)]],
            Self::Trait => &[],
            Self::Undo => &[
                &[(6.0, 3.0), (2.5, 6.5), (6.0, 10.0)],
                &[
                    (2.5, 6.5),
                    (10.0, 6.5),
                    (12.4, 7.5),
                    (13.5, 9.7),
                    (12.4, 12.0),
                    (10.0, 13.0),
                    (6.5, 13.0),
                ],
            ],
            Self::Redo => &[
                &[(10.0, 3.0), (13.5, 6.5), (10.0, 10.0)],
                &[
                    (13.5, 6.5),
                    (6.0, 6.5),
                    (3.6, 7.5),
                    (2.5, 9.7),
                    (3.6, 12.0),
                    (6.0, 13.0),
                    (9.5, 13.0),
                ],
            ],
            Self::Search => &[&[(10.4, 10.4), (14.0, 14.0)]],
            Self::Export => &[
                &[(8.0, 10.0), (8.0, 2.5)],
                &[(5.0, 5.5), (8.0, 2.5), (11.0, 5.5)],
                &[
                    (5.0, 8.0),
                    (2.5, 8.0),
                    (2.5, 13.5),
                    (13.5, 13.5),
                    (13.5, 8.0),
                    (11.0, 8.0),
                ],
            ],
            Self::More => &[],
            Self::Plus => &[&[(8.0, 3.0), (8.0, 13.0)], &[(3.0, 8.0), (13.0, 8.0)]],
            Self::Close => &[&[(4.0, 4.0), (12.0, 12.0)], &[(12.0, 4.0), (4.0, 12.0)]],
            Self::ChevronRight => &[&[(6.0, 3.5), (10.5, 8.0), (6.0, 12.5)]],
            Self::ChevronDown => &[&[(3.5, 6.0), (8.0, 10.5), (12.5, 6.0)]],
            Self::ArrowRight => &[
                &[(2.5, 8.0), (13.0, 8.0)],
                &[(9.5, 4.5), (13.0, 8.0), (9.5, 11.5)],
            ],
            Self::ArrowLeft => &[
                &[(13.5, 8.0), (3.0, 8.0)],
                &[(6.5, 4.5), (3.0, 8.0), (6.5, 11.5)],
            ],
            Self::Swap => &[
                &[(2.5, 5.5), (13.0, 5.5)],
                &[(10.0, 2.5), (13.0, 5.5), (10.0, 8.5)],
                &[(13.5, 11.0), (3.0, 11.0)],
                &[(6.0, 8.0), (3.0, 11.0), (6.0, 14.0)],
            ],
            Self::Inspector => &[
                &[
                    (2.5, 3.0),
                    (13.5, 3.0),
                    (13.5, 13.0),
                    (2.5, 13.0),
                    (2.5, 3.0),
                ],
                &[(9.5, 3.0), (9.5, 13.0)],
            ],
            Self::Warning => &[
                &[(8.0, 2.5), (14.0, 13.5), (2.0, 13.5), (8.0, 2.5)],
                &[(8.0, 6.5), (8.0, 10.0)],
                &[(8.0, 11.4), (8.0, 12.2)],
            ],
            Self::Check => &[&[(3.0, 8.5), (6.5, 12.0), (13.0, 4.5)]],
            Self::Sync => &[
                &[(3.0, 7.0), (4.6, 4.4), (8.0, 3.2), (11.4, 4.4), (13.0, 7.0)],
                &[(13.2, 3.6), (13.0, 7.0), (9.8, 6.4)],
                &[
                    (13.0, 9.0),
                    (11.4, 11.6),
                    (8.0, 12.8),
                    (4.6, 11.6),
                    (3.0, 9.0),
                ],
                &[(2.8, 12.4), (3.0, 9.0), (6.2, 9.6)],
            ],
            Self::Folder => &[&[
                (2.0, 13.0),
                (2.0, 3.5),
                (6.5, 3.5),
                (8.0, 5.5),
                (14.0, 5.5),
                (14.0, 13.0),
                (2.0, 13.0),
            ]],
            Self::Database => &[
                &[(3.0, 4.0), (3.0, 12.5)],
                &[(13.0, 4.0), (13.0, 12.5)],
                &[
                    (3.0, 8.0),
                    (5.0, 9.6),
                    (8.0, 10.1),
                    (11.0, 9.6),
                    (13.0, 8.0),
                ],
                &[
                    (3.0, 12.5),
                    (5.0, 14.0),
                    (8.0, 14.5),
                    (11.0, 14.0),
                    (13.0, 12.5),
                ],
            ],
            Self::Application => &[
                &[
                    (2.0, 3.0),
                    (14.0, 3.0),
                    (14.0, 13.0),
                    (2.0, 13.0),
                    (2.0, 3.0),
                ],
                &[(2.0, 6.0), (14.0, 6.0)],
            ],
            // Polygone approché du nuage de la maquette.
            Self::External => &[&[
                (4.5, 12.5),
                (12.0, 12.5),
                (14.2, 11.2),
                (14.6, 9.0),
                (13.6, 7.3),
                (12.0, 6.9),
                (11.0, 4.6),
                (8.6, 3.5),
                (6.0, 4.2),
                (4.4, 7.6),
                (2.4, 8.6),
                (2.0, 10.6),
                (3.0, 12.1),
                (4.5, 12.5),
            ]],
            Self::Action => &[
                &[(2.0, 8.0), (9.0, 8.0)],
                &[(6.0, 5.0), (9.0, 8.0), (6.0, 11.0)],
                &[(13.0, 3.0), (13.0, 13.0)],
            ],
            Self::Task => &[&[(8.0, 5.0), (8.0, 8.0), (10.0, 9.5)]],
            Self::Endpoint => &[
                &[(2.0, 8.0), (10.0, 8.0)],
                &[(7.0, 5.0), (10.0, 8.0), (7.0, 11.0)],
                &[(11.0, 3.0), (13.5, 3.0), (13.5, 13.0), (11.0, 13.0)],
            ],
            Self::HttpCall => &[
                &[(5.0, 3.0), (2.5, 3.0), (2.5, 13.0), (5.0, 13.0)],
                &[(6.0, 8.0), (14.0, 8.0)],
                &[(11.0, 5.0), (14.0, 8.0), (11.0, 11.0)],
            ],
            Self::File => &[
                &[
                    (4.0, 2.0),
                    (9.5, 2.0),
                    (12.5, 5.0),
                    (12.5, 14.0),
                    (4.0, 14.0),
                    (4.0, 2.0),
                ],
                &[(9.5, 2.0), (9.5, 5.0), (12.5, 5.0)],
                &[(6.5, 8.5), (10.0, 8.5)],
                &[(6.5, 11.0), (10.0, 11.0)],
            ],
            Self::Message => &[
                &[
                    (2.5, 4.0),
                    (13.5, 4.0),
                    (13.5, 12.0),
                    (2.5, 12.0),
                    (2.5, 4.0),
                ],
                &[(2.5, 4.5), (8.0, 9.0), (13.5, 4.5)],
            ],
            // Le haut de la cloche est un demi-cercle de rayon 4, échantillonné.
            Self::Notification => &[
                &[
                    (4.0, 11.0),
                    (4.0, 7.5),
                    (4.54, 5.5),
                    (6.0, 4.04),
                    (8.0, 3.5),
                    (10.0, 4.04),
                    (11.46, 5.5),
                    (12.0, 7.5),
                    (12.0, 11.0),
                    (13.2, 12.0),
                    (2.8, 12.0),
                    (4.0, 11.0),
                ],
                &[(6.8, 14.0), (9.2, 14.0)],
                &[(8.0, 2.2), (8.0, 3.4)],
            ],
            // Courbe quadratique (3,13) → (11,6), contrôle (3,6), échantillonnée.
            Self::Reference => &[
                &[
                    (3.0, 13.0),
                    (3.5, 9.94),
                    (5.0, 7.75),
                    (7.5, 6.44),
                    (11.0, 6.0),
                ],
                &[(8.5, 3.0), (11.5, 6.0), (8.5, 9.0)],
            ],
        }
    }

    /// Icône d'un genre de nœud ; le système classique garde celle des systèmes.
    pub fn of_kind(kind: archibald_core::SystemKind) -> Self {
        use archibald_core::SystemKind;
        match kind {
            SystemKind::Standard => Self::System,
            SystemKind::Application => Self::Application,
            SystemKind::External => Self::External,
            SystemKind::Action => Self::Action,
            SystemKind::Task => Self::Task,
            SystemKind::HttpEndpoint => Self::Endpoint,
            SystemKind::HttpCall => Self::HttpCall,
            SystemKind::File => Self::File,
            SystemKind::Message => Self::Message,
            SystemKind::Notification => Self::Notification,
            SystemKind::Reference => Self::Reference,
        }
    }

    /// Icône d'un genre de structure de données, la même que sur le graphe.
    pub fn of_class(kind: archibald_core::ClassKind) -> Self {
        use archibald_core::ClassKind;
        match kind {
            ClassKind::Class => Self::Class,
            ClassKind::Struct => Self::Struct,
            ClassKind::Enumeration => Self::Enumeration,
            ClassKind::Interface => Self::Interface,
            ClassKind::Trait => Self::Trait,
        }
    }

    /// Dessine l'icône, carrée et centrée dans `rect`.
    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        let side = rect.width().min(rect.height());
        let origin = rect.center() - vec2(side, side) / 2.0;
        let unit = side / 16.0;
        let at = |x: f32, y: f32| -> Pos2 { origin + vec2(x, y) * unit };
        let stroke = Stroke::new((1.35 * unit).max(1.0), color);
        for line in self.lines() {
            let points = line.iter().map(|(x, y)| at(*x, *y)).collect();
            painter.add(Shape::line(points, stroke));
        }
        match self {
            Self::Search => {
                painter.circle_stroke(at(6.8, 6.8), 4.4 * unit, stroke);
            }
            Self::Enumeration => {
                for y in [4.0, 8.0, 12.0] {
                    painter.circle_filled(at(3.0, y), 1.0 * unit, color);
                }
            }
            Self::Interface => {
                painter.circle_stroke(at(10.25, 8.0), 3.75 * unit, stroke);
            }
            Self::Trait => {
                for x in [5.75, 10.25] {
                    painter.circle_stroke(at(x, 8.0), 3.75 * unit, stroke);
                }
            }
            Self::More => {
                for x in [3.5, 8.0, 12.5] {
                    painter.circle_filled(at(x, 8.0), 1.25 * unit, color);
                }
            }
            Self::Database => {
                let ellipse = egui::epaint::EllipseShape {
                    center: at(8.0, 4.0),
                    radius: vec2(5.0, 2.0) * unit,
                    fill: Color32::TRANSPARENT,
                    stroke,
                    angle: 0.0,
                };
                painter.add(ellipse);
            }
            Self::Application => {
                for x in [4.0, 5.8] {
                    painter.circle_filled(at(x, 4.5), 0.55 * unit, color);
                }
            }
            Self::Task => {
                painter.circle_stroke(at(8.0, 8.0), 5.5 * unit, stroke);
            }
            _ => {}
        }
    }
}

/// Marque d'ArchiBald : un carré d'encre aux coins arrondis, un chevron clair qui monte comme un
/// toit, et le point vermillon posé dessous. Coordonnées sur une grille de 28.
const MARK_RADIUS: f32 = 8.0;
const MARK_CHEVRON: [(f32, f32); 3] = [(8.0, 19.0), (14.0, 8.0), (20.0, 19.0)];
const MARK_STROKE: f32 = 2.4;
const MARK_DOT: ((f32, f32), f32) = ((14.0, 19.0), 2.5);

pub fn paint_mark(painter: &Painter, rect: Rect, palette: &Palette) {
    let unit = rect.width() / 28.0;
    let at = |(x, y): (f32, f32)| rect.min + vec2(x, y) * unit;
    painter.rect_filled(rect, MARK_RADIUS * unit, palette.text);
    let width = MARK_STROKE * unit;
    let points: Vec<Pos2> = MARK_CHEVRON.iter().map(|p| at(*p)).collect();
    painter.add(Shape::line(
        points.clone(),
        Stroke::new(width, palette.panel),
    ));
    // Bouts et sommet arrondis : un trait d'egui finit à angle droit.
    for point in points {
        painter.circle_filled(point, width / 2.0, palette.panel);
    }
    let (center, radius) = MARK_DOT;
    painter.circle_filled(at(center), radius * unit, palette.accent);
}

/// La même marque en pixels, pour la fenêtre et la barre des tâches ; les coins restent
/// transparents.
pub fn window_icon() -> IconData {
    const SIDE: u32 = 64;
    const SAMPLES: u32 = 4;
    let palette = &Palette::LIGHT;
    let scale = 28.0 / SIDE as f32;
    let color_at = |p: Pos2| -> Option<Color32> {
        if !in_rounded_square(p, 28.0, MARK_RADIUS) {
            return None;
        }
        let (center, radius) = MARK_DOT;
        if p.distance(pos2(center.0, center.1)) <= radius {
            return Some(palette.accent);
        }
        let on_chevron = MARK_CHEVRON.windows(2).any(|pair| {
            let (a, b) = (pos2(pair[0].0, pair[0].1), pos2(pair[1].0, pair[1].1));
            distance_to_segment(p, a, b) <= MARK_STROKE / 2.0
        });
        Some(if on_chevron {
            palette.panel
        } else {
            palette.text
        })
    };
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            // Plusieurs points par pixel : des bords lissés plutôt qu'en escalier.
            let mut sum = [0.0_f32; 4];
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let offset =
                        |v: u32, s: u32| (v as f32 + (s as f32 + 0.5) / SAMPLES as f32) * scale;
                    if let Some(color) = color_at(pos2(offset(x, sx), offset(y, sy))) {
                        for (total, channel) in sum.iter_mut().zip(color.to_array()) {
                            *total += f32::from(channel);
                        }
                    }
                }
            }
            let count = (SAMPLES * SAMPLES) as f32;
            let alpha = sum[3] / count;
            for channel in &sum[..3] {
                // Couleur moyenne des seuls points couverts, l'opacité dit la couverture.
                let value = if alpha > 0.0 {
                    channel / sum[3] * 255.0
                } else {
                    0.0
                };
                rgba.push(value.round().clamp(0.0, 255.0) as u8);
            }
            rgba.push(alpha.round().clamp(0.0, 255.0) as u8);
        }
    }
    IconData {
        rgba,
        width: SIDE,
        height: SIDE,
    }
}

fn in_rounded_square(p: Pos2, side: f32, radius: f32) -> bool {
    let inside = |v: f32| (0.0..=side).contains(&v);
    if !inside(p.x) || !inside(p.y) {
        return false;
    }
    let nearest = |v: f32| v.clamp(radius, side - radius);
    p.distance(pos2(nearest(p.x), nearest(p.y))) <= radius
}

fn distance_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_its_own_icon() {
        let icons: Vec<Icon> = crate::kinds::ALL_SYSTEM_KINDS.map(Icon::of_kind).into();
        for (index, icon) in icons.iter().enumerate() {
            assert!(!icons[..index].contains(icon), "{icon:?} is used twice");
        }
    }

    #[test]
    fn the_window_icon_is_a_rounded_square() {
        let icon = window_icon();
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        let alpha = |x: usize, y: usize| icon.rgba[(y * 64 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0, "transparent corner");
        assert_eq!(alpha(63, 63), 0, "transparent corner");
        assert_eq!(alpha(32, 4), 255, "opaque edge");
        let pixel = |x: usize, y: usize| &icon.rgba[(y * 64 + x) * 4..][..3];
        let ink = Palette::LIGHT.text.to_array();
        assert_eq!(pixel(10, 32), &ink[..3]);
        let accent = Palette::LIGHT.accent.to_array();
        assert_eq!(pixel(32, 43), &accent[..3], "the dot");
    }
}
