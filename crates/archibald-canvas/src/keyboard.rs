//! Raccourcis du graphe. La correspondance touche → action est pure ; l'application des actions
//! est dans `interaction`.

use egui::{Key, Modifiers, Vec2, vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Élément voisin dans cette direction ; `extend` l'ajoute à la sélection.
    SelectNeighbor {
        dir: Vec2,
        extend: bool,
    },
    /// Déplacer la sélection d'un cran.
    MoveTargets(Vec2),
    Open,
    Parent,
    Rename,
    Delete,
    SelectAll,
    Cancel,
    NewSystem,
    NewClass,
    /// Nouvelle action (genre de système), touche A.
    NewActionSystem,
    /// Menu de tous les nœuds qu'on peut créer ici.
    NewMenu,
    Link,
    /// Dépendance suivante ou précédente de l'élément courant.
    NextEdge {
        back: bool,
    },
    Fit,
    /// Multiplie le zoom.
    Zoom(f32),
    ActualSize,
    Menu,
}

pub const ZOOM_STEP: f32 = 1.2;

pub fn action_for_key(key: Key, m: Modifiers) -> Option<Action> {
    let plain = !m.ctrl && !m.command && !m.alt && !m.shift;
    let no_command = !m.ctrl && !m.command && !m.alt;
    let command = m.command && !m.alt;
    let direction = match key {
        Key::ArrowLeft => Some(vec2(-1.0, 0.0)),
        Key::ArrowRight => Some(vec2(1.0, 0.0)),
        Key::ArrowUp => Some(vec2(0.0, -1.0)),
        Key::ArrowDown => Some(vec2(0.0, 1.0)),
        _ => None,
    };
    if let Some(dir) = direction {
        return if command {
            Some(Action::MoveTargets(dir))
        } else if no_command {
            Some(Action::SelectNeighbor {
                dir,
                extend: m.shift,
            })
        } else if m.alt && key == Key::ArrowUp {
            Some(Action::Parent)
        } else {
            None
        };
    }
    // Selon le clavier, +, - et 0 demandent Maj : on l'ignore pour ces trois touches.
    match key {
        Key::Plus | Key::Equals if no_command => return Some(Action::Zoom(ZOOM_STEP)),
        Key::Minus if no_command => return Some(Action::Zoom(1.0 / ZOOM_STEP)),
        Key::Num0 if no_command => return Some(Action::ActualSize),
        Key::F10 if m.shift && no_command => return Some(Action::Menu),
        Key::L if no_command => return Some(Action::NextEdge { back: m.shift }),
        Key::A if command => return Some(Action::SelectAll),
        _ => {}
    }
    if !plain {
        return None;
    }
    Some(match key {
        Key::Enter => Action::Open,
        Key::Backspace => Action::Parent,
        Key::F2 => Action::Rename,
        Key::Delete => Action::Delete,
        Key::Escape => Action::Cancel,
        Key::S => Action::NewSystem,
        Key::C => Action::NewClass,
        Key::A => Action::NewActionSystem,
        Key::N => Action::NewMenu,
        Key::D => Action::Link,
        Key::F => Action::Fit,
        Key::Menu => Action::Menu,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_depend_on_modifiers() {
        let up = vec2(0.0, -1.0);
        let key = |m| action_for_key(Key::ArrowUp, m);
        let go = |extend| Some(Action::SelectNeighbor { dir: up, extend });
        assert_eq!(key(Modifiers::NONE), go(false));
        assert_eq!(key(Modifiers::SHIFT), go(true));
        assert_eq!(key(Modifiers::COMMAND), Some(Action::MoveTargets(up)));
        assert_eq!(key(Modifiers::ALT), Some(Action::Parent));
        assert_eq!(action_for_key(Key::ArrowDown, Modifiers::ALT), None);
    }

    #[test]
    fn letters_never_shadow_application_shortcuts() {
        for key in [Key::S, Key::C, Key::N, Key::D, Key::F, Key::L] {
            assert!(action_for_key(key, Modifiers::NONE).is_some());
            assert_eq!(action_for_key(key, Modifiers::COMMAND), None);
            assert_eq!(action_for_key(key, Modifiers::ALT), None);
        }
        assert_eq!(action_for_key(Key::Z, Modifiers::COMMAND), None);
        assert_eq!(
            action_for_key(Key::A, Modifiers::NONE),
            Some(Action::NewActionSystem)
        );
        assert_eq!(action_for_key(Key::A, Modifiers::ALT), None);
        // Ctrl+A garde « tout choisir », Ctrl+E l'export de l'application.
        assert_eq!(
            action_for_key(Key::A, Modifiers::COMMAND),
            Some(Action::SelectAll)
        );
        assert_eq!(action_for_key(Key::E, Modifiers::COMMAND), None);
    }

    #[test]
    fn zoom_keys_accept_shift() {
        assert_eq!(
            action_for_key(Key::Num0, Modifiers::SHIFT),
            Some(Action::ActualSize)
        );
        assert_eq!(
            action_for_key(Key::Plus, Modifiers::SHIFT),
            Some(Action::Zoom(ZOOM_STEP))
        );
        assert_eq!(
            action_for_key(Key::F10, Modifiers::SHIFT),
            Some(Action::Menu)
        );
        assert_eq!(action_for_key(Key::F10, Modifiers::NONE), None);
    }
}
