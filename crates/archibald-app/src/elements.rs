//! Un élément du projet, tel qu'on le nomme sur une ligne.

use crate::{icons::Icon, widgets};
use archibald_core::{ClassId, EntityId, Project, SystemKind};
use archibald_export::{display_name, path_label};
use archibald_i18n::Lang;
use egui::{Response, Ui};

pub struct Element {
    pub id: EntityId,
    icon: Icon,
    /// « Commande.lignes » pour un attribut, « Commande.payer() » pour une méthode.
    pub name: String,
    /// Chemin du système qui le contient.
    place: String,
}

impl Element {
    pub fn new(project: &Project, lang: Lang, id: EntityId) -> Self {
        let in_class = |class: ClassId, member: String| {
            let owner = project.class(class);
            let name = display_name(lang, owner.map_or("", |c| &c.name));
            (
                Icon::of_class(owner.map_or_else(Default::default, |c| c.kind)),
                format!("{name}{member}"),
                owner.map(|c| c.system),
            )
        };
        let unknown = || (Icon::Class, display_name(lang, ""), None);
        let (icon, name, within) = match id {
            EntityId::Class(class) => in_class(class, String::new()),
            EntityId::Attribute(id) => project.attribute(id).map_or_else(unknown, |a| {
                in_class(a.class, format!(".{}", display_name(lang, &a.name)))
            }),
            EntityId::Method(id) => project.method(id).map_or_else(unknown, |m| {
                in_class(m.class, format!(".{}()", display_name(lang, &m.name)))
            }),
            EntityId::System(id) => {
                let system = project.system(id);
                // Un renvoi n'a pas de nom : c'est celui de sa cible qu'on lit sur le graphe.
                let named = project.system(project.reference_target_or_self(id));
                (
                    Icon::of_kind(system.map_or(SystemKind::Standard, |s| s.kind)),
                    display_name(lang, named.map_or("", |s| &s.name)),
                    system.and_then(|s| s.parent),
                )
            }
            _ => unknown(),
        };
        let place = within.map_or_else(String::new, |system| path_label(project, system, lang));
        Self {
            id,
            icon,
            name,
            place,
        }
    }

    /// Ligne sur laquelle on clique pour y aller ; `text` la nomme.
    pub fn tile(&self, ui: &mut Ui, text: &str) -> Response {
        let tile = widgets::tile_button(ui, self.icon, text, None);
        tile.on_hover_text(&self.place)
    }
}
