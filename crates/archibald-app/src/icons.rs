//! Icônes au trait fin, dessinées sur une grille de 16 × 16 : nettes à toutes les échelles et
//! toujours de la couleur du texte voisin.

use archibald_canvas::theme::Palette;
use egui::{Color32, IconData, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    System,
    Class,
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
            _ => {}
        }
    }
}

/// Marque d'ArchiBald : une pièce vue en plan, murs épais, porte ouverte, et le repère jaune.
/// Coordonnées sur 16 ; chaque rectangle est `[gauche, haut, droite, bas]`.
const MARK_WALLS: [[f32; 4]; 5] = [
    [1.0, 1.0, 15.0, 3.5],
    [1.0, 1.0, 3.5, 15.0],
    [1.0, 12.5, 15.0, 15.0],
    [12.5, 1.0, 15.0, 5.5],
    [12.5, 10.5, 15.0, 15.0],
];
const MARK_ACCENT: [f32; 4] = [5.5, 6.5, 9.5, 10.5];

pub fn paint_mark(painter: &Painter, rect: Rect, palette: &Palette) {
    let unit = rect.width() / 16.0;
    let part = |[l, t, r, b]: [f32; 4]| {
        Rect::from_min_max(rect.min + vec2(l, t) * unit, rect.min + vec2(r, b) * unit)
    };
    for wall in MARK_WALLS {
        painter.rect_filled(part(wall), 0.0, palette.ink);
    }
    painter.rect_filled(part(MARK_ACCENT), 0.0, palette.accent);
}

/// La même marque en pixels, sur fond de papier, pour la fenêtre et la barre des tâches.
pub fn window_icon() -> IconData {
    const SIDE: u32 = 64;
    let palette = &Palette::LIGHT;
    let inside = |p: Pos2, [l, t, r, b]: [f32; 4]| p.x >= l && p.x < r && p.y >= t && p.y < b;
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let scale = 16.0 / SIDE as f32;
            let p = pos2((x as f32 + 0.5) * scale, (y as f32 + 0.5) * scale);
            let color = if MARK_WALLS.iter().any(|wall| inside(p, *wall)) {
                palette.ink
            } else if inside(p, MARK_ACCENT) {
                palette.accent
            } else {
                palette.sheet
            };
            rgba.extend(color.to_array());
        }
    }
    IconData {
        rgba,
        width: SIDE,
        height: SIDE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_icon_is_complete_and_opaque() {
        let icon = window_icon();
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert!(icon.rgba.chunks(4).all(|pixel| pixel[3] == 255));
    }
}
