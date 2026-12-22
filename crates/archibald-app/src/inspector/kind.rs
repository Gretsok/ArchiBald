//! Genre d'un système ou d'une classe : seuls les choix permis sont proposés, et ce qu'un
//! changement effacerait est annoncé avant d'être fait.

use super::InspectorView;
use crate::{
    action::Action,
    icons::Icon,
    kinds, rank,
    widgets::{self, ButtonStyle},
};
use archibald_core::{
    Class, ClassKind, HttpMethod, IoDirection, MetadataScope, Project, System, SystemId, SystemKind,
};
use archibald_export::path_label;
use egui::{Id, Ui};

/// Tous les genres de système, dans l'ordre où on les propose : par famille, sous son titre
/// quand elle en a un. Onze genres à la suite ne se parcourraient plus d'un coup d'œil.
const FAMILIES: [(Option<&str>, &[SystemKind]); 3] = [
    (
        None,
        &[
            SystemKind::Standard,
            SystemKind::Application,
            SystemKind::External,
            SystemKind::Action,
            SystemKind::Reference,
        ],
    ),
    (
        Some("inspecting.family_entries"),
        &[SystemKind::Task, SystemKind::HttpEndpoint],
    ),
    (
        Some("inspecting.family_exits"),
        &[
            SystemKind::HttpCall,
            SystemKind::File,
            SystemKind::Message,
            SystemKind::Notification,
        ],
    ),
];

const CLASS_KINDS: [ClassKind; 3] = [ClassKind::Class, ClassKind::Struct, ClassKind::Enumeration];

/// Cibles proposées à la fois : le filtre fait le reste.
const MAX_TARGETS: usize = 8;

pub(super) fn system_kind_key(kind: SystemKind) -> &'static str {
    match kind {
        SystemKind::Standard => "common.system",
        SystemKind::Application => "inspecting.kind_application",
        SystemKind::External => "inspecting.kind_external",
        SystemKind::Action => "inspecting.kind_action",
        SystemKind::Task => "inspecting.kind_task",
        SystemKind::HttpEndpoint => "inspecting.kind_http_endpoint",
        SystemKind::HttpCall
        | SystemKind::File
        | SystemKind::Message
        | SystemKind::Notification => kinds::label_key(kind),
        SystemKind::Reference => "inspecting.kind_reference",
    }
}

pub(super) fn class_kind_key(kind: ClassKind) -> &'static str {
    match kind {
        ClassKind::Class => "common.class",
        ClassKind::Struct => "inspecting.kind_struct",
        ClassKind::Enumeration => "inspecting.kind_enumeration",
    }
}

/// Pourquoi certains genres ne sont pas proposés.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExclusionReason {
    /// Le parent (un système externe) n'accepte que des actions.
    ParentAcceptsActionsOnly,
    /// Des sous-systèmes ou des classes : pas de genre feuille.
    HasContent,
    /// D'autres renvois le visent : il ne peut pas devenir lui-même un renvoi.
    Referenced,
}

/// Genres que `system` peut prendre (le sien compris), et ce qui écarte les autres.
pub(super) fn allowed_kinds(
    project: &Project,
    system: &System,
) -> (Vec<SystemKind>, Vec<ExclusionReason>) {
    let parent = system.parent.and_then(|p| project.system(p));
    let children: Vec<_> = project.child_systems(system.id).map(|c| c.kind).collect();
    let has_classes = project.classes_of(system.id).next().is_some();
    let referenced = !project.references_to(system.id).is_empty();
    let mut reasons = Vec::new();
    let mut note = |reason| {
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    };
    let mut allowed = Vec::new();
    for kind in FAMILIES.iter().flat_map(|(_, kinds)| kinds.iter().copied()) {
        let fits_parent = parent.is_none_or(|p| p.kind.accepts_child(kind));
        let holds_content = children.iter().all(|c| kind.accepts_child(*c))
            && (!has_classes || kind.accepts_classes());
        let can_refer = kind != SystemKind::Reference || !referenced;
        match (kind == system.kind, fits_parent, holds_content, can_refer) {
            (true, ..) | (false, true, true, true) => allowed.push(kind),
            (_, false, ..) => note(ExclusionReason::ParentAcceptsActionsOnly),
            (_, _, false, _) => note(ExclusionReason::HasContent),
            (_, _, _, false) => note(ExclusionReason::Referenced),
        }
    }
    (allowed, reasons)
}

/// Ce qu'un changement de genre efface, à annoncer avant de le faire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ErasedContent {
    /// Entrée et sortie : texte libre et valeurs typées.
    Io,
    /// La sortie seule : le nouveau genre garde l'entrée.
    Output,
    Schedule,
    Route,
    /// Chemin, canal ou destinataire d'un point de sortie.
    Destination,
    Target,
    Dependencies(usize),
    /// Valeurs de métadonnées du système et champs qu'il définit.
    Metadata(usize),
}

pub(super) fn erased_contents(
    project: &Project,
    system: &System,
    new: SystemKind,
) -> Vec<ErasedContent> {
    let mut out = Vec::new();
    if new == system.kind {
        return out;
    }
    let lost = |direction, text: &str| {
        let filled = !text.is_empty() || !project.io_values(system.id, direction).is_empty();
        filled && !new.accepts_io(direction)
    };
    let input = lost(IoDirection::Input, &system.input);
    let output = lost(IoDirection::Output, &system.output);
    if input || (output && !new.has_io()) {
        out.push(ErasedContent::Io);
    } else if output {
        out.push(ErasedContent::Output);
    }
    if new != SystemKind::Task && !(system.schedule.is_empty() && system.recurrence.is_empty()) {
        out.push(ErasedContent::Schedule);
    }
    if !new.has_route()
        && (!system.route.is_empty() || system.http_method != HttpMethod::Unspecified)
    {
        out.push(ErasedContent::Route);
    }
    if !new.has_destination() && !system.destination.is_empty() {
        out.push(ErasedContent::Destination);
    }
    if system.target.is_some() && new != SystemKind::Reference {
        out.push(ErasedContent::Target);
    }
    if new == SystemKind::Reference {
        let id = system.id;
        let links = project
            .dependencies()
            .filter(|d| d.from == id || d.to == id);
        let count = links.count();
        if count > 0 {
            out.push(ErasedContent::Dependencies(count));
        }
        let values = project.metadata_values().filter(|v| v.system == id).count();
        let fields = [MetadataScope::Descendants, MetadataScope::Own]
            .into_iter()
            .map(|scope| project.fields_with_scope(id, scope).len())
            .sum::<usize>();
        if values + fields > 0 {
            out.push(ErasedContent::Metadata(values + fields));
        }
    }
    out
}

/// Pourquoi `candidate` ne peut pas être la cible d'un renvoi placé dans `parent`. `None` : il
/// le peut. Mêmes règles que `Workspace::execute`, dites à l'avance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetRefusal {
    Root,
    Itself,
    IsReference,
    /// Le renvoi serait au niveau de sa cible ou plus haut dans sa branche.
    ReferenceAboveTarget,
}

pub(crate) fn target_refusal(
    project: &Project,
    reference: Option<SystemId>,
    parent: Option<SystemId>,
    candidate: &System,
) -> Option<TargetRefusal> {
    if candidate.parent.is_none() {
        return Some(TargetRefusal::Root);
    }
    if Some(candidate.id) == reference {
        return Some(TargetRefusal::Itself);
    }
    if candidate.kind == SystemKind::Reference {
        return Some(TargetRefusal::IsReference);
    }
    match (parent, candidate.parent) {
        (Some(place), Some(target_place)) if project.is_ancestor_or_self(place, target_place) => {
            Some(TargetRefusal::ReferenceAboveTarget)
        }
        _ => None,
    }
}

/// Changement de genre en attente : une confirmation, ou le choix d'une cible.
#[derive(Clone, Default)]
struct PendingKindChange {
    kind: Option<SystemKind>,
    /// Le choix de la cible est ouvert (nouveau renvoi, ou changement de cible).
    choosing: bool,
    filter: String,
}

impl InspectorView<'_> {
    fn pending_id(id: SystemId) -> Id {
        Id::unique(("kind_change", id))
    }

    /// Genre d'un système, autre que la racine.
    pub(super) fn system_kind_choice(&mut self, ui: &mut Ui, system: &System) {
        let state_id = Self::pending_id(system.id);
        let mut pending: PendingKindChange = ui.data(|d| d.get_temp(state_id)).unwrap_or_default();
        let (allowed, reasons) = allowed_kinds(self.project, system);
        ui.add_space(8.0);
        let label = widgets::field_label(ui, self.tr("inspecting.kind"));
        let shown = pending.kind.unwrap_or(system.kind);
        let mut chosen = None;
        let combo = widgets::combo(("system_kind", system.id))
            .selected_text(self.tr(system_kind_key(shown)))
            .width(ui.available_width())
            // Tous les genres d'un coup d'œil ; la liste ne défile que si la fenêtre est trop
            // basse pour elle.
            .height((ui.ctx().content_rect().height() - 48.0).max(120.0))
            .show_ui(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (title, kinds) in FAMILIES {
                    let offered = || kinds.iter().filter(|k| allowed.contains(k));
                    if let (Some(title), Some(_)) = (title, offered().next()) {
                        widgets::menu_heading(ui, self.tr(title));
                    }
                    for kind in offered() {
                        let name = self.tr(system_kind_key(*kind));
                        if widgets::menu_choice(ui, name, shown == *kind) {
                            chosen = Some(*kind);
                        }
                    }
                }
            });
        combo.response.labelled_by(label);
        for reason in &reasons {
            widgets::hint(ui, self.tr(exclusion_key(*reason)));
        }
        if let Some(kind) = chosen {
            pending = PendingKindChange::default();
            if kind != system.kind {
                let reference = kind == SystemKind::Reference;
                if !reference && erased_contents(self.project, system, kind).is_empty() {
                    self.update(system, |s| s.kind = kind);
                } else {
                    pending.kind = Some(kind);
                    pending.choosing = reference;
                }
            }
        }
        if let Some(kind) = pending.kind {
            let lost = erased_contents(self.project, system, kind);
            if !lost.is_empty() {
                ui.add_space(6.0);
                widgets::caution(ui, &self.erased_text(system.kind, &lost));
            }
            if kind != SystemKind::Reference {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let confirm = self.tr("inspecting.change_kind");
                    if widgets::button(ui, ButtonStyle::Accent, None, confirm).clicked() {
                        self.update(system, |s| s.kind = kind);
                        pending = PendingKindChange::default();
                    }
                    if widgets::button(ui, ButtonStyle::Outline, None, self.tr("inspecting.cancel"))
                        .clicked()
                    {
                        pending = PendingKindChange::default();
                    }
                });
            }
        }
        let referring =
            pending.kind == Some(SystemKind::Reference) || system.kind == SystemKind::Reference;
        if referring {
            self.target_section(ui, system, &mut pending);
        }
        ui.data_mut(|d| d.insert_temp(state_id, pending));
    }

    /// Ce qui se perd, avec les mots que l'inspecteur emploie pour le genre quitté.
    fn erased_text(&self, from: SystemKind, lost: &[ErasedContent]) -> String {
        let counted = |key, n: &usize| self.lang.tr_with(key, &[("n", &n.to_string())]);
        let parts: Vec<String> = lost
            .iter()
            .map(|content| {
                let key = match (content, from) {
                    (ErasedContent::Dependencies(n), _) => {
                        return counted("inspecting.loses_dependencies", n);
                    }
                    (ErasedContent::Metadata(n), _) => {
                        return counted("inspecting.loses_metadata", n);
                    }
                    (ErasedContent::Io, SystemKind::HttpCall) => "inspecting.loses_exchange",
                    (ErasedContent::Io, kind) if kind.has_destination() => {
                        "inspecting.loses_content"
                    }
                    (ErasedContent::Io, _) => "inspecting.loses_io",
                    (ErasedContent::Output, SystemKind::HttpCall) => "inspecting.loses_answer",
                    (ErasedContent::Output, _) => "inspecting.loses_output",
                    (ErasedContent::Schedule, _) => "inspecting.loses_schedule",
                    (ErasedContent::Route, SystemKind::HttpCall) => "inspecting.loses_address",
                    (ErasedContent::Route, _) => "inspecting.loses_route",
                    (ErasedContent::Destination, SystemKind::File) => "inspecting.loses_path",
                    (ErasedContent::Destination, SystemKind::Message) => "inspecting.loses_channel",
                    (ErasedContent::Destination, _) => "inspecting.loses_recipient",
                    (ErasedContent::Target, _) => "inspecting.loses_target",
                };
                self.tr(key).to_owned()
            })
            .collect();
        self.lang
            .tr_with("inspecting.will_erase", &[("list", &parts.join(", "))])
    }

    /// Cible d'un renvoi : où elle est, y aller, en changer.
    fn target_section(&mut self, ui: &mut Ui, system: &System, pending: &mut PendingKindChange) {
        widgets::section(ui, self.tr("inspecting.target"));
        let target = system.target.and_then(|t| self.project.system(t));
        match target {
            Some(target) => {
                let name = self.shown_name(&target.name);
                let path = path_label(self.project, target.id, self.lang);
                let go = self.tr_about("inspecting.go_to_target", &name);
                let clicked = widgets::tile_button(ui, Icon::System, &name, Some(&path))
                    .on_hover_text(&go)
                    .clicked();
                if clicked {
                    self.out.push(Action::GoToTarget(system.id));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let text = self.tr("inspecting.go_to_target_short");
                    if widgets::button(ui, ButtonStyle::Outline, Some(Icon::ArrowRight), text)
                        .on_hover_text(&go)
                        .clicked()
                    {
                        self.out.push(Action::GoToTarget(system.id));
                    }
                    let change = self.tr("inspecting.change_target");
                    if !pending.choosing
                        && widgets::button(ui, ButtonStyle::Quiet, None, change).clicked()
                    {
                        pending.choosing = true;
                    }
                });
            }
            None if !pending.choosing => {
                widgets::hint(ui, self.tr("inspecting.no_target"));
            }
            None => {}
        }
        if pending.choosing {
            self.target_chooser(ui, system, pending);
        }
    }

    fn target_chooser(&mut self, ui: &mut Ui, system: &System, pending: &mut PendingKindChange) {
        ui.add_space(8.0);
        widgets::hint(ui, self.tr("inspecting.target_help"));
        ui.add_space(4.0);
        let id = Id::unique(("target_filter", system.id));
        let name = self.tr("inspecting.target_filter");
        let edit = egui::TextEdit::singleline(&mut pending.filter)
            .hint_text(name)
            .desired_width(f32::INFINITY);
        widgets::text_input(ui, id, edit).accessible_name(name);
        let mut found: Vec<(u32, &System, Option<TargetRefusal>)> = self
            .project
            .systems()
            .filter(|s| s.parent.is_some() && s.id != system.id)
            .filter_map(|s| {
                let score = rank::rank(&pending.filter, &s.name)?;
                Some((
                    score,
                    s,
                    target_refusal(self.project, Some(system.id), system.parent, s),
                ))
            })
            .collect();
        // Les cibles possibles d'abord, les plus proches du texte en tête.
        found.sort_by_cached_key(|(score, s, refused)| {
            (
                refused.is_some(),
                *score,
                rank::fold_case_and_accents(&s.name),
            )
        });
        found.truncate(MAX_TARGETS);
        if found.is_empty() {
            widgets::hint(ui, self.tr("inspecting.no_target_found"));
        }
        let mut chosen = None;
        for (_, candidate, refused) in found {
            let name = self.shown_name(&candidate.name);
            let path = path_label(self.project, candidate.id, self.lang);
            ui.push_id(candidate.id, |ui| match refused {
                None => {
                    let label = self.tr_about("inspecting.choose_target", &name);
                    let response = widgets::tile_button(ui, Icon::System, &name, Some(&path));
                    let response = response.on_hover_text(&label);
                    if response.clicked() {
                        chosen = Some(candidate.id);
                    }
                }
                Some(refusal) => {
                    let why = self.tr(refusal_key(refusal));
                    ui.add_enabled_ui(false, |ui| {
                        widgets::tile_button(ui, Icon::System, &name, Some(why));
                    });
                }
            });
        }
        ui.add_space(4.0);
        if widgets::button(ui, ButtonStyle::Outline, None, self.tr("inspecting.cancel")).clicked() {
            *pending = PendingKindChange::default();
        }
        if let Some(target) = chosen {
            self.update(system, |s| {
                s.kind = SystemKind::Reference;
                s.target = Some(target);
            });
            *pending = PendingKindChange::default();
        }
    }

    /// Genre d'une classe : rien ne s'efface, le changement est immédiat.
    pub(super) fn class_kind_choice(&mut self, ui: &mut Ui, class: &Class) {
        ui.add_space(8.0);
        let label = widgets::field_label(ui, self.tr("inspecting.kind"));
        let combo = widgets::combo(("class_kind", class.id))
            .selected_text(self.tr(class_kind_key(class.kind)))
            .width(ui.available_width());
        let kinds = CLASS_KINDS.map(|kind| (kind, self.tr(class_kind_key(kind))));
        let (response, changed) = widgets::combo_choice(ui, combo, class.kind, &kinds);
        response.labelled_by(label);
        if let Some(kind) = changed {
            self.update(class, |c| c.kind = kind);
        }
    }
}

fn exclusion_key(reason: ExclusionReason) -> &'static str {
    match reason {
        ExclusionReason::ParentAcceptsActionsOnly => "inspecting.only_actions_here",
        ExclusionReason::HasContent => "inspecting.has_content",
        ExclusionReason::Referenced => "inspecting.is_referenced",
    }
}

pub(crate) fn refusal_key(refusal: TargetRefusal) -> &'static str {
    match refusal {
        TargetRefusal::Root => "inspecting.refused_root",
        TargetRefusal::Itself => "inspecting.refused_itself",
        TargetRefusal::IsReference => "inspecting.refused_reference",
        TargetRefusal::ReferenceAboveTarget => "inspecting.refused_above",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{
        Command, Dependency, DependencyId, EntityId, IoValue, IoValueId, Position, TypeSpec,
        Workspace,
    };

    struct Fixture {
        workspace: Workspace,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                workspace: Workspace::new(Project::new("P")),
            }
        }

        fn project(&self) -> &Project {
            self.workspace.project()
        }

        fn system(&mut self, parent: SystemId, name: &str, kind: SystemKind) -> SystemId {
            let mut system = System::new(Some(parent), name, Position::default());
            system.kind = kind;
            let id = system.id;
            self.workspace
                .execute(Command::Create(system.into()))
                .unwrap();
            id
        }

        fn get(&self, id: SystemId) -> System {
            self.project().system(id).unwrap().clone()
        }
    }

    #[test]
    fn only_kinds_the_rules_accept_are_offered() {
        let mut f = Fixture::new();
        let root = f.project().root();
        let external = f.system(root, "Banque", SystemKind::External);
        let action = f.system(external, "Payer", SystemKind::Action);
        let (allowed, reasons) = allowed_kinds(f.project(), &f.get(action));
        assert_eq!(allowed, [SystemKind::Action]);
        assert_eq!(reasons, [ExclusionReason::ParentAcceptsActionsOnly]);

        let shop = f.system(root, "Boutique", SystemKind::Standard);
        f.system(shop, "Commandes", SystemKind::Standard);
        let (allowed, reasons) = allowed_kinds(f.project(), &f.get(shop));
        assert_eq!(allowed, [SystemKind::Standard, SystemKind::Application]);
        assert!(reasons.contains(&ExclusionReason::HasContent));

        let (allowed, _) = allowed_kinds(f.project(), &f.get(external));
        assert!(allowed.contains(&SystemKind::External));
        assert!(!allowed.contains(&SystemKind::Task), "it holds an action");

        // Chaque genre proposé passe réellement.
        let empty = f.system(root, "Vide", SystemKind::Standard);
        let (allowed, _) = allowed_kinds(f.project(), &f.get(empty));
        for kind in allowed.into_iter().filter(|k| *k != SystemKind::Reference) {
            let mut system = f.get(empty);
            system.kind = kind;
            f.workspace.execute(Command::Update(system.into())).unwrap();
        }
    }

    #[test]
    fn a_referenced_system_cannot_become_a_reference() {
        let mut f = Fixture::new();
        let root = f.project().root();
        let a = f.system(root, "A", SystemKind::Standard);
        let target = f.system(a, "Cible", SystemKind::Standard);
        let b = f.system(root, "B", SystemKind::Standard);
        let mut reference = System::new(Some(b), "", Position::default());
        reference.kind = SystemKind::Reference;
        reference.target = Some(target);
        f.workspace
            .execute(Command::Create(reference.into()))
            .unwrap();
        let (allowed, reasons) = allowed_kinds(f.project(), &f.get(target));
        assert!(!allowed.contains(&SystemKind::Reference));
        assert_eq!(reasons, [ExclusionReason::Referenced]);
    }

    #[test]
    fn losses_are_announced_before_changing_kind() {
        let mut f = Fixture::new();
        let root = f.project().root();
        let task = f.system(root, "Réindexer", SystemKind::Task);
        let mut system = f.get(task);
        system.schedule = "chaque nuit".into();
        system.input = "Le catalogue".into();
        f.workspace.execute(Command::Update(system.into())).unwrap();
        let system = f.get(task);
        assert_eq!(
            erased_contents(f.project(), &system, SystemKind::Action),
            [ErasedContent::Schedule]
        );
        assert_eq!(
            erased_contents(f.project(), &system, SystemKind::Standard),
            [ErasedContent::Io, ErasedContent::Schedule]
        );
        assert!(erased_contents(f.project(), &system, SystemKind::Task).is_empty());

        // D'une action à un fichier, le contenu reste et seule la sortie se perd ; d'un fichier à
        // une notification, rien.
        let mut action = f.get(task);
        action.kind = SystemKind::Action;
        action.output = "Le catalogue à jour".into();
        f.workspace.execute(Command::Update(action.into())).unwrap();
        let action = f.get(task);
        assert_eq!(
            erased_contents(f.project(), &action, SystemKind::File),
            [ErasedContent::Output]
        );
        assert!(erased_contents(f.project(), &action, SystemKind::HttpCall).is_empty());
        let mut file = action;
        file.kind = SystemKind::File;
        file.destination = "catalogue.csv".into();
        f.workspace.execute(Command::Update(file.into())).unwrap();
        let file = f.get(task);
        assert!(erased_contents(f.project(), &file, SystemKind::Notification).is_empty());
        assert_eq!(
            erased_contents(f.project(), &file, SystemKind::HttpCall),
            [ErasedContent::Destination]
        );
        assert_eq!(
            erased_contents(f.project(), &file, SystemKind::Standard),
            [ErasedContent::Io, ErasedContent::Destination]
        );
        let mut back = file;
        back.kind = SystemKind::Task;
        f.workspace.execute(Command::Update(back.into())).unwrap();

        let other = f.system(root, "Autre", SystemKind::Standard);
        f.workspace
            .execute(Command::Create(
                Dependency {
                    id: DependencyId::new(),
                    from: other,
                    to: task,
                    description: String::new(),
                }
                .into(),
            ))
            .unwrap();
        let value = IoValue {
            id: IoValueId::new(),
            owner: task,
            direction: IoDirection::Output,
            name: "n".into(),
            description: String::new(),
            comment: String::new(),
            spec: TypeSpec::default(),
            order: 0,
        };
        f.workspace.execute(Command::Create(value.into())).unwrap();
        let lost = erased_contents(f.project(), &f.get(task), SystemKind::Reference);
        assert!(lost.contains(&ErasedContent::Dependencies(1)));
        assert!(lost.contains(&ErasedContent::Io));
    }

    #[test]
    fn refused_targets_are_exactly_those_the_workspace_refuses() {
        let mut f = Fixture::new();
        let root = f.project().root();
        let a = f.system(root, "A", SystemKind::Standard);
        let a1 = f.system(a, "A1", SystemKind::Standard);
        let a11 = f.system(a1, "A11", SystemKind::Action);
        let b = f.system(root, "B", SystemKind::Standard);
        let b1 = f.system(b, "B1", SystemKind::Standard);
        let mut existing = System::new(Some(b1), "", Position::default());
        existing.kind = SystemKind::Reference;
        existing.target = Some(a11);
        let existing_id = existing.id;
        f.workspace
            .execute(Command::Create(existing.into()))
            .unwrap();
        for place in [root, a, a1, b, b1] {
            let reference = f.system(place, "Renvoi", SystemKind::Standard);
            for candidate in f.project().systems().cloned().collect::<Vec<_>>() {
                let refused = target_refusal(f.project(), Some(reference), Some(place), &candidate);
                let mut changed = f.get(reference);
                changed.kind = SystemKind::Reference;
                changed.target = Some(candidate.id);
                let accepted = f.workspace.execute(Command::Update(changed.into())).is_ok();
                if accepted {
                    f.workspace.undo();
                }
                assert_eq!(
                    refused.is_none(),
                    accepted,
                    "{} → {}: {refused:?}",
                    f.get(place).name,
                    candidate.name
                );
            }
            f.workspace
                .execute(Command::Delete(vec![EntityId::System(reference)]))
                .unwrap();
        }
        assert_eq!(f.get(existing_id).target, Some(a11));
    }
}
