//! Rendu Markdown : compact, sans ambiguïté, pour un lecteur qui est une IA.

use crate::labels::*;
use crate::names::{DocumentNames, one_line, visible};
use crate::view::*;
use archibald_core::{
    Class, ClassKind, ContextLink, Dependency, DiagnosticKind, EntityId, IoDirection, LinkKind,
    MetadataField, MetadataKind, MetadataScope, Method, Passing, Project, System, SystemId,
    SystemKind, TypeRef, TypeSpec,
};
use archibald_i18n::Lang;
use std::cell::RefCell;
use std::collections::HashSet;

// --- Échappement ---

/// Texte brut en une ligne : les retours à la ligne deviennent des espaces.
fn escaped_line(text: &str) -> String {
    escape_markdown(&one_line(text), false)
}

/// Échappe les caractères qui changeraient le sens du Markdown. Le `_` n'est protégé qu'en bord
/// de mot (au milieu d'un identifiant il est inoffensif et l'alourdirait).
fn escape_markdown(line: &str, at_line_start: bool) -> String {
    let chars: Vec<char> = line.chars().map(visible).collect();
    let mut out = String::with_capacity(line.len());
    let mut start = 0;
    if at_line_start {
        let digits = chars.iter().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 && matches!(chars.get(digits), Some('.' | ')')) {
            // « 1. » en début de ligne ouvrirait une liste numérotée.
            out.extend(&chars[..digits]);
            out.push('\\');
            out.push(chars[digits]);
            start = digits + 1;
        } else if matches!(chars.first(), Some('#' | '>' | '-' | '+' | '=' | '—')) {
            out.push('\\');
        }
    }
    for (i, &c) in chars.iter().enumerate().skip(start) {
        let alnum = |j: Option<usize>| {
            j.and_then(|j| chars.get(j))
                .is_some_and(|c| c.is_alphanumeric())
        };
        match c {
            '\\' | '`' | '*' | '[' | ']' | '<' | '|' => {
                out.push('\\');
                out.push(c);
            }
            // Une entité HTML (`&lt;`) serait décodée ; « R&D » ne risque rien.
            '&' if starts_html_entity(&chars[i + 1..]) => out.push_str("\\&"),
            '~' if chars.get(i + 1) == Some(&'~') || (i > 0 && chars[i - 1] == '~') => {
                out.push_str("\\~");
            }
            '_' if !(alnum(i.checked_sub(1)) && alnum(Some(i + 1))) => {
                out.push('\\');
                out.push('_');
            }
            _ => out.push(c),
        }
    }
    out
}

fn starts_html_entity(after: &[char]) -> bool {
    let name = after
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || **c == '#')
        .count();
    name > 0 && after.get(name) == Some(&';')
}

/// Texte de l'auteur en bloc de citation : il ne peut pas passer pour la voix du document.
fn block_quote(text: &str) -> String {
    let text = escaped_lines(text, "", true);
    let lines: Vec<_> = text
        .lines()
        .map(|l| format!("> {l}").trim_end().to_owned())
        .collect();
    lines.join("\n")
}

/// Première ligne d'un texte, coupée : la suite est dans la section du système.
fn first_line_summary(text: &str) -> String {
    const MAX: usize = 120;
    let lines: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let first = one_line(lines.first().unwrap_or(&""));
    if first.chars().count() > MAX {
        let cut: String = first.chars().take(MAX).collect();
        let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
        format!("{}…", escaped_line(cut))
    } else if lines.len() > 1 {
        format!("{} …", escaped_line(&first))
    } else {
        escaped_line(&first)
    }
}

/// Texte sur plusieurs lignes ; `indent` préfixe chaque ligne après la première, pour rester dans
/// l'élément de liste en cours. `at_start` : la première ligne commence un bloc.
fn escaped_lines(text: &str, indent: &str, at_start: bool) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::new();
    for (i, line) in normalized.trim().lines().enumerate() {
        let line = line.trim();
        if i > 0 {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(indent);
            }
        }
        out.push_str(&escape_markdown(line, i > 0 || at_start));
    }
    out
}

/// Code en ligne, valable même si le texte contient des accents graves.
fn inline_code(text: &str) -> String {
    let text = one_line(text);
    let longest = text
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest + 1);
    let pad = if text.starts_with(['`', ' ']) || text.ends_with(['`', ' ']) {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
}

// --- Rendu ---

/// Écrit les specs section par section. Retient au passage les conventions employées, pour que le
/// mode d'emploi, écrit en dernier, n'explique qu'elles.
struct MarkdownRenderer<'a> {
    project: &'a Project,
    lang: Lang,
    scope: SystemId,
    names: DocumentNames<'a>,
    dependencies: DependenciesBySystem<'a>,
    /// Lignes du mode d'emploi dont le document a besoin : seules celles-là sont écrites.
    required_guides: RefCell<HashSet<&'static str>>,
}

/// Lignes du mode d'emploi que tout document porte.
const COMMON_GUIDES: [&str; 7] = [
    "export.guide_direction",
    "export.guide_data",
    "export.guide_lists",
    "export.guide_dependencies",
    "export.guide_types",
    "export.guide_free",
    "export.guide_unknown",
];

/// Lignes du mode d'emploi propres à certains éléments, dans l'ordre où il les donne.
const OPTIONAL_GUIDES: [&str; 15] = [
    "export.guide_application",
    "export.guide_external",
    "export.guide_action",
    "export.guide_entry_points",
    "export.guide_exit_points",
    "export.guide_reference",
    "export.guide_structure",
    "export.guide_enumeration",
    "export.guide_interface",
    "export.guide_trait",
    "export.guide_implements",
    "export.guide_linked",
    "export.guide_collections",
    "export.guide_notes",
    "export.guide_links",
];

pub(crate) fn render(project: &Project, scope: SystemId, lang: Lang) -> String {
    let scope = effective_scope(project, scope);
    let renderer = MarkdownRenderer {
        project,
        lang,
        scope,
        names: DocumentNames::new(project, lang),
        dependencies: DependenciesBySystem::of(project),
        required_guides: RefCell::default(),
    };
    let (is_entry, is_exit) = (SystemKind::is_entry_point, SystemKind::is_exit_point);
    let mut blocks = Vec::new();
    blocks.extend(renderer.overview(scope));
    blocks.extend(renderer.entry_or_exit_points(scope, is_entry, "export.entry_points_title"));
    blocks.extend(renderer.entry_or_exit_points(scope, is_exit, "export.exit_points_title"));
    blocks.extend(renderer.issues(scope));
    renderer.write_context_outside_scope(scope, &mut blocks);
    for system in systems_in_scope(project, scope) {
        // Une action se lit dans la section de son système ; une référence renvoie à sa cible.
        let nested = system.kind == SystemKind::Action && system.id != scope;
        if !nested && system.kind != SystemKind::Reference {
            renderer.write_system(system, &mut blocks);
        }
    }
    // En dernier : le mode d'emploi n'explique que les conventions employées plus bas.
    blocks.insert(0, renderer.header(scope));
    let mut out = blocks.join("\n\n");
    out.push('\n');
    out
}

impl MarkdownRenderer<'_> {
    fn tr(&self, key: &'static str) -> &'static str {
        self.lang.tr(key)
    }

    /// `## Titre`, puis une ligne par élément ; rien sans élément.
    fn section(&self, title: &'static str, lines: &[String]) -> Option<String> {
        let title = self.tr(title);
        (!lines.is_empty()).then(|| format!("## {title}\n\n{}", lines.join("\n")))
    }

    /// `**Titre**`, puis une ligne par élément ; rien sans élément.
    fn titled_list(&self, title: &'static str, lines: &[String]) -> Option<String> {
        let title = self.tr(title);
        (!lines.is_empty()).then(|| format!("**{title}**\n{}", lines.join("\n")))
    }

    /// Le document emploie une notion que le mode d'emploi doit expliquer.
    fn require_guide(&self, guide: &'static str) {
        self.required_guides.borrow_mut().insert(guide);
    }

    /// Ligne du mode d'emploi qui explique un genre de système.
    fn require_kind_guide(&self, kind: SystemKind) {
        let guide = match kind {
            SystemKind::Standard => return,
            SystemKind::Application => "export.guide_application",
            SystemKind::External => "export.guide_external",
            SystemKind::Action => "export.guide_action",
            SystemKind::Task | SystemKind::HttpEndpoint => "export.guide_entry_points",
            SystemKind::HttpCall
            | SystemKind::File
            | SystemKind::Message
            | SystemKind::Notification => "export.guide_exit_points",
            SystemKind::Reference => "export.guide_reference",
        };
        self.require_guide(guide);
    }

    /// `` `chemin` `` suivi du genre en minuscules, `` `chemin` (application) ``.
    fn with_kind_tag(&self, name: String, kind: SystemKind) -> String {
        let Some(tag) = system_kind_tag(kind) else {
            return name;
        };
        self.require_kind_guide(kind);
        format!("{name} ({})", self.tr(tag))
    }

    /// « renvoi vers `cible` ».
    fn reference_line(&self, s: &System) -> String {
        self.require_kind_guide(SystemKind::Reference);
        let target = reference_target(s).filter(|t| self.project.system(*t).is_some());
        let target = target.map_or_else(|| inline_code("?"), |t| self.path_code(t));
        self.lang
            .tr_with("export.reference_to", &[("target", &target)])
    }

    /// « étiquette : valeur », avec la ponctuation de la langue ; sans valeur, l'étiquette seule
    /// suivie de son deux-points.
    fn labeled(&self, label: &str, value: &str) -> String {
        self.lang
            .tr_with("export.labeled", &[("label", label), ("value", value)])
            .trim_end()
            .to_owned()
    }

    fn path_code(&self, id: SystemId) -> String {
        inline_code(&self.names.path(id))
    }

    /// `nom — texte de l'auteur`, ou le nom seul.
    fn described(&self, name: String, description: &str, indent: &str) -> String {
        if description.trim().is_empty() {
            name
        } else {
            format!("{name} — {}", escaped_lines(description, indent, false))
        }
    }

    fn header(&self, scope: SystemId) -> String {
        let project = self.names.system(self.project.root());
        let title = if scope == self.project.root() {
            self.lang
                .tr_with("export.doc_title", &[("project", &project)])
        } else {
            self.lang.tr_with(
                "export.doc_title_scope",
                &[("path", &self.names.path(scope)), ("project", &project)],
            )
        };
        let required = self.required_guides.borrow();
        let optional = (OPTIONAL_GUIDES.iter()).filter(|key| required.contains(*key));
        let conventions = &self.names.conventions;
        let naming = [
            ("export.guide_unnamed", conventions.unnamed.get()),
            ("export.guide_quoted", conventions.quoted.get()),
            ("export.guide_numbered", conventions.numbered.get()),
        ];
        let naming = naming.iter().filter(|(_, used)| *used).map(|(key, _)| key);
        // Ces phrases contiennent déjà leur code en ligne : pas d'échappement.
        let items: Vec<_> = (COMMON_GUIDES.iter().chain(optional).chain(naming))
            .map(|key| format!("- {}", self.tr(key)))
            .collect();
        format!(
            "# {}\n\n**{}**\n{}",
            escaped_line(&title),
            self.tr("export.guide_title"),
            items.join("\n")
        )
    }

    fn overview(&self, scope: SystemId) -> Option<String> {
        if ordered_children(self.project, scope).is_empty() {
            return None;
        }
        let mut lines = Vec::new();
        let mut stack = vec![(scope, 0usize)];
        while let Some((id, depth)) = stack.pop() {
            let Some(s) = self.project.system(id) else {
                continue;
            };
            let indent = "  ".repeat(depth);
            if s.kind == SystemKind::Reference {
                lines.push(format!("{indent}- {}", self.reference_line(s)));
                continue;
            }
            let name = self.with_kind_tag(inline_code(&self.names.system(id)), s.kind);
            let mut line = format!("{indent}- {name}");
            let summary = first_line_summary(&s.description);
            if !summary.is_empty() {
                line.push_str(&format!(" — {summary}"));
            }
            lines.push(line);
            for c in ordered_children(self.project, id).into_iter().rev() {
                stack.push((c.id, depth + 1));
            }
        }
        self.section("export.overview_title", &lines)
    }

    fn issues(&self, scope: SystemId) -> Option<String> {
        let lines: Vec<_> = unresolved_inconsistencies(self.project, scope)
            .iter()
            .filter_map(|d| match &d.kind {
                DiagnosticKind::MissingDependency { from, to } => Some(self.lang.tr_with(
                    match d.target {
                        EntityId::Class(_) => "export.issue_missing_implemented_dependency",
                        _ => "export.issue_missing_dependency",
                    },
                    &[
                        ("element", &inline_code(&self.typed_element_path(d.target)?)),
                        ("from", &self.path_code(*from)),
                        ("to", &self.path_code(*to)),
                    ],
                )),
                DiagnosticKind::DependencyCycle { systems } => {
                    let systems: Vec<_> = systems.iter().map(|s| self.path_code(*s)).collect();
                    Some(
                        self.lang
                            .tr_with("export.issue_cycle", &[("systems", &systems.join(", "))]),
                    )
                }
                _ => None,
            })
            .map(|line| format!("- {line}"))
            .collect();
        self.section("export.issues_title", &lines)
    }

    /// Chemin de ce qui porte un type, ou de ce qu'on lie à une dépendance.
    fn typed_element_path(&self, id: EntityId) -> Option<String> {
        let under = |path: String, name: &str| format!("{path} / {}", self.names.name(name));
        let class_path = |id| Some(self.names.class_path(self.project.class(id)?));
        let method_path = |id| {
            let method = self.project.method(id)?;
            Some(under(class_path(method.class)?, &method.name))
        };
        Some(match id {
            EntityId::Class(id) => class_path(id)?,
            EntityId::Method(id) => method_path(id)?,
            EntityId::System(id) => self.names.path(self.project.system(id)?.id),
            EntityId::IoValue(id) => {
                let value = self.project.io_value(id)?;
                under(self.names.path(value.owner), &value.name)
            }
            EntityId::Attribute(id) => {
                let attribute = self.project.attribute(id)?;
                under(class_path(attribute.class)?, &attribute.name)
            }
            EntityId::Parameter(id) => {
                let parameter = self.project.parameter(id)?;
                under(method_path(parameter.method)?, &parameter.name)
            }
            EntityId::ReturnValue(id) => {
                format!("{} / {}", method_path(id)?, self.tr("export.return_label"))
            }
            _ => return None,
        })
    }

    /// Ce qu'un export partiel doit emprunter au reste du projet : règles des parents, sens des
    /// métadonnées, systèmes et classes utilisés sans en faire partie.
    fn write_context_outside_scope(&self, scope: SystemId, out: &mut Vec<String>) {
        if scope == self.project.root() {
            return;
        }
        let path = self.path_code(scope);
        out.push(format!("## {}", self.tr("export.context_title")));
        out.push(self.lang.tr_with("export.context_note", &[("path", &path)]));
        let mut lines = Vec::new();
        let mut fields = Vec::new();
        for a in ancestors_from_root(self.project, scope) {
            let head = self.with_kind_tag(self.path_code(a.id), a.kind);
            let line = self.described(head, &a.description, "  ");
            lines.push(format!("- {line}"));
            lines.extend(self.metadata_lines(a.id, "  ", false));
            if let Some(list) = self.depends_on(a) {
                let list: Vec<_> = list.lines().map(|l| format!("    {l}")).collect();
                lines.push(format!("  - {}", list.join("\n").trim_start()));
            }
            fields.extend(self.field_lines(a.id, MetadataScope::Own));
            fields.extend(self.field_lines(a.id, MetadataScope::Descendants));
        }
        out.extend(self.titled_list("export.context_ancestors", &lines));
        out.extend(self.titled_list("export.context_fields", &fields));
        let outside = systems_used_outside_scope(self.project, scope);
        let others: Vec<_> = outside
            .iter()
            .filter(|e| !self.project.is_ancestor_or_self(e.system.id, scope))
            .map(|e| {
                let path = self.with_kind_tag(self.path_code(e.system.id), e.system.kind);
                format!("- {}", self.described(path, &e.system.description, "  "))
            })
            .collect();
        out.extend(self.titled_list("export.context_external", &others));
        for class in outside.iter().flat_map(|e| &e.classes) {
            self.write_class(&self.names.class_path(class), class, out);
        }
        // Ce qu'offre un système externe : sans ses actions, le périmètre ne saurait pas l'utiliser.
        let external = (outside.iter()).filter(|e| e.system.kind == SystemKind::External);
        for action in external.flat_map(|e| actions_of(self.project, e.system.id)) {
            let heading = format!(
                "### {} {}",
                self.tr("export.kind_action"),
                self.path_code(action.id)
            );
            self.require_kind_guide(SystemKind::Action);
            out.push(heading);
            self.write_node_purpose(action, out);
        }
    }

    // --- Points d'entrée et de sortie ---

    /// Où le programme démarre, ou bien où il agit vers l'extérieur : chaque application, puis le
    /// chemin de ses systèmes jusqu'aux points voulus ; à la fin, ceux qu'aucune application ne
    /// contient.
    fn entry_or_exit_points(
        &self,
        scope: SystemId,
        wanted: fn(SystemKind) -> bool,
        title: &'static str,
    ) -> Option<String> {
        let mut groups: Vec<(Option<SystemId>, Vec<SystemId>)> = Vec::new();
        for s in systems_in_scope(self.project, scope) {
            if !wanted(s.kind) {
                continue;
            }
            let app = enclosing_application(self.project, s.id).map(|a| a.id);
            match groups.iter_mut().find(|(a, _)| *a == app) {
                Some((_, ids)) => ids.push(s.id),
                None => groups.push((app, vec![s.id])),
            }
        }
        // Hors application en dernier : c'est l'exception.
        groups.sort_by_key(|(app, _)| app.is_none());
        let mut lines = Vec::new();
        for (app, ids) in groups {
            match app {
                Some(app) => {
                    let head = self.with_kind_tag(self.path_code(app), SystemKind::Application);
                    lines.push(format!("- {head}"));
                    let mut keep = HashSet::new();
                    for id in &ids {
                        let chain = self.project.ancestors_or_self(*id);
                        keep.extend(chain.map(|s| s.id).take_while(|s| *s != app));
                    }
                    self.point_tree(app, &keep, 1, &mut lines);
                }
                None => {
                    lines.push(format!("- {}", self.tr("export.entry_points_outside")));
                    for id in ids {
                        lines.push(format!("  - {}", self.point_line(self.path_code(id), id)));
                    }
                }
            }
        }
        self.section(title, &lines)
    }

    /// Branches de `from` qui mènent à un des points gardés. La profondeur est celle de la hiérarchie,
    /// bornée par le cœur.
    fn point_tree(
        &self,
        from: SystemId,
        keep: &HashSet<SystemId>,
        depth: usize,
        lines: &mut Vec<String>,
    ) {
        for child in ordered_children(self.project, from) {
            if !keep.contains(&child.id) {
                continue;
            }
            let indent = "  ".repeat(depth);
            let name = inline_code(&self.names.system(child.id));
            // Un point est une feuille : le reste n'est là que pour y mener.
            if child.kind.is_leaf() {
                lines.push(format!("{indent}- {}", self.point_line(name, child.id)));
            } else {
                lines.push(format!(
                    "{indent}- {}",
                    self.with_kind_tag(name, child.kind)
                ));
                self.point_tree(child.id, keep, depth + 1, lines);
            }
        }
    }

    /// `` `nom` (endpoint HTTP) — `POST /route` ``, `` `nom` (fichier) — `factures/{mois}.pdf` ``.
    fn point_line(&self, name: String, id: SystemId) -> String {
        let Some(s) = self.project.system(id) else {
            return name;
        };
        let line = self.with_kind_tag(name, s.kind);
        match self.request(s).or_else(|| self.destination(s)) {
            Some(place) => format!("{line} — {place}"),
            None => line,
        }
    }

    /// Où va ce qui sort, en code ; `None` si rien n'est précisé.
    fn destination(&self, s: &System) -> Option<String> {
        let text = one_line(&s.destination);
        (s.kind.has_destination() && !text.is_empty()).then(|| inline_code(&text))
    }

    /// Méthode et route d'un endpoint, ou adresse d'un appel, en code ; `None` si rien n'est
    /// précisé.
    fn request(&self, s: &System) -> Option<String> {
        if !s.kind.has_route() {
            return None;
        }
        let method = s.http_method.verb();
        let route = one_line(&s.route);
        let text = match (method, route.is_empty()) {
            (None, true) => return None,
            (Some(m), true) => m.to_owned(),
            (None, false) => route,
            (Some(m), false) => format!("{m} {route}"),
        };
        Some(inline_code(&text))
    }

    // --- Un système ---

    fn write_system(&self, s: &System, out: &mut Vec<String>) {
        let path = self.path_code(s.id);
        let heading = match s.kind {
            SystemKind::Standard => format!("## {path}"),
            kind => {
                self.require_kind_guide(kind);
                format!("## {} {path}", self.tr(system_kind_key(kind)))
            }
        };
        self.write_system_body(s, heading, out);
    }

    /// Ce qui dit à quoi sert un nœud : description, notes, liens, déclenchement, entrée, sortie.
    fn write_node_purpose(&self, s: &System, out: &mut Vec<String>) {
        if !s.description.trim().is_empty() {
            out.push(block_quote(&s.description));
        }
        self.write_notes_and_links(&s.comment, &s.links, out);
        if s.kind == SystemKind::Task {
            let mut lines = Vec::new();
            for (key, text) in [
                ("export.trigger_when", &s.schedule),
                ("export.trigger_repeats", &s.recurrence),
            ] {
                if !text.trim().is_empty() {
                    let value = escaped_lines(text, "  ", false);
                    lines.push(format!("- {}", self.labeled(self.tr(key), &value)));
                }
            }
            out.extend(self.titled_list("export.trigger_title", &lines));
        }
        for (key, place) in [
            ("export.request_label", self.request(s)),
            ("export.fl_destination", self.destination(s)),
        ] {
            if let Some(place) = place {
                let title = format!("**{}**", self.tr(key));
                out.push(self.labeled(&title, &place));
            }
        }
        for direction in [IoDirection::Input, IoDirection::Output] {
            if s.kind.accepts_io(direction) {
                self.write_io(s, direction, out);
            }
        }
    }

    /// Entrée ou sortie : le texte de l'auteur, puis les valeurs typées.
    fn write_io(&self, s: &System, direction: IoDirection, out: &mut Vec<String>) {
        let (title, text) = match direction {
            IoDirection::Input => ("export.input_title", &s.input),
            IoDirection::Output => ("export.output_title", &s.output),
        };
        let values = self.project.io_values(s.id, direction);
        if text.trim().is_empty() && values.is_empty() {
            return;
        }
        let title = exit_io_key(s.kind, direction).unwrap_or(title);
        let title = format!("**{}**", self.tr(title));
        let mut block = if text.trim().is_empty() {
            title
        } else {
            self.labeled(&title, &escaped_lines(text, "", false))
        };
        // Une feuille n'a pas de classe : ses types sans chemin sont ceux de son système.
        let owner = s.parent.unwrap_or(s.id);
        for v in values {
            let signature = self.typed_name(owner, &v.name, &v.spec);
            block.push('\n');
            block.push_str(&self.member_item(&signature, &v.description, &v.comment));
        }
        out.push(block);
    }

    /// Notes de l'auteur en citation, puis liens de contexte.
    fn write_notes_and_links(&self, comment: &str, links: &[ContextLink], out: &mut Vec<String>) {
        if !comment.trim().is_empty() {
            self.require_guide("export.guide_notes");
            out.extend(self.titled_list("export.notes_title", &[block_quote(comment)]));
        }
        let links: Vec<_> = links
            .iter()
            .filter(|l| !l.target.trim().is_empty() || !l.label.trim().is_empty())
            .map(|l| {
                let mut head = inline_code(&l.target);
                if l.kind == LinkKind::LocalPath {
                    head.push_str(&format!(" ({})", self.tr("export.link_local")));
                }
                format!("- {}", self.described(head, &l.label, "  "))
            })
            .collect();
        if !links.is_empty() {
            self.require_guide("export.guide_links");
            out.extend(self.titled_list("export.links_title", &links));
        }
    }

    /// Sous-élément « note : … » d'un membre ; vide sans commentaire.
    fn note(&self, comment: &str, indent: &str) -> String {
        if comment.trim().is_empty() {
            return String::new();
        }
        self.require_guide("export.guide_notes");
        let text = escaped_lines(comment, &format!("{indent}  "), false);
        format!(
            "\n{indent}- {}",
            self.labeled(self.tr("export.note_label"), &text)
        )
    }

    fn write_system_body(&self, s: &System, heading: String, out: &mut Vec<String>) {
        out.push(heading);
        self.write_node_purpose(s, out);
        let metadata = self.metadata_lines(s.id, "", true);
        out.extend(self.titled_list("export.metadata_title", &metadata));
        let own_fields = self.field_lines(s.id, MetadataScope::Own);
        out.extend(self.titled_list("export.own_fields_title", &own_fields));
        let fields = self.field_lines(s.id, MetadataScope::Descendants);
        out.extend(self.titled_list("export.fields_title", &fields));
        out.extend(self.depends_on(s));
        out.extend(self.used_by(s.id));
        for class in ordered_classes(self.project, s.id) {
            self.write_class(&self.names.class(class), class, out);
        }
        for action in actions_of(self.project, s.id) {
            self.require_kind_guide(SystemKind::Action);
            let name = inline_code(&self.names.system(action.id));
            let heading = format!("### {} {name}", self.tr("export.kind_action"));
            self.write_system_body(action, heading, out);
        }
    }

    /// Valeurs renseignées, puis champs obligatoires manquants. `with_missing` est faux pour les
    /// ancêtres du contexte : leurs manques ne concernent pas le périmètre.
    fn metadata_lines(&self, system: SystemId, indent: &str, with_missing: bool) -> Vec<String> {
        applicable_fields_of(self.project, system)
            .iter()
            .filter_map(|entry| {
                let name = self.label_code(&entry.field.name);
                let value = match entry.filled_value() {
                    Some(FilledValue::Text(t)) => escaped_lines(t, &format!("{indent}  "), false),
                    Some(FilledValue::Option { label: Some(l), .. }) => self.label_code(l),
                    Some(FilledValue::Option { label: None, .. }) => {
                        escaped_line(self.tr("export.metadata_unknown_option"))
                    }
                    None if entry.field.required && with_missing => {
                        format!("**{}**", self.tr("export.metadata_missing"))
                    }
                    None => return None,
                };
                Some(format!("{indent}- {}", self.labeled(&name, &value)))
            })
            .collect()
    }

    /// Nom seul dans son code (champ, option) : rien à départager, donc pas de guillemets.
    fn label_code(&self, name: &str) -> String {
        if name.trim().is_empty() {
            inline_code(&self.names.name(""))
        } else {
            inline_code(name)
        }
    }

    /// Champs définis par un système, pour son contenu ou pour lui seul : leur sens éclaire les
    /// valeurs.
    fn field_lines(&self, system: SystemId, scope: MetadataScope) -> Vec<String> {
        let fields = self.project.fields_with_scope(system, scope).into_iter();
        fields.map(|f| self.field_line(f)).collect()
    }

    fn field_line(&self, f: &MetadataField) -> String {
        let mut traits = Vec::new();
        if f.required {
            traits.push(self.tr("export.field_required").to_owned());
        }
        traits.push(match &f.kind {
            MetadataKind::FreeText => self.tr("export.field_free").to_owned(),
            MetadataKind::Enumeration(options) => {
                let options: Vec<_> = options.iter().map(|o| self.label_code(&o.label)).collect();
                self.lang
                    .tr_with("export.field_choice", &[("options", &options.join(", "))])
            }
        });
        let head = format!("{} ({})", self.label_code(&f.name), traits.join(", "));
        format!("- {}", self.described(head, &f.description, "  "))
    }

    /// Dépendances déclarées. Une liste vide n'est dite que si elle interdit quelque chose.
    fn depends_on(&self, s: &System) -> Option<String> {
        let items: Vec<_> = self
            .dependencies
            .outgoing(s.id)
            .iter()
            .map(|d| self.dependency_line(d, d.to, true))
            .collect();
        self.constrained_list(
            "export.depends_on_title",
            "export.list_none",
            s.strict_dependencies,
            &items,
        )
    }

    fn used_by(&self, system: SystemId) -> Option<String> {
        let incoming = self.dependencies.incoming(system).iter();
        let lines: Vec<_> = incoming
            .map(|d| {
                // Dans le périmètre, la raison est déjà écrite chez celui qui dépend.
                let with_reason = !is_in_scope(self.project, self.scope, d.from);
                self.dependency_line(d, d.from, with_reason)
            })
            .collect();
        self.titled_list("export.used_by_title", &lines)
    }

    fn dependency_line(&self, d: &Dependency, other: SystemId, with_reason: bool) -> String {
        let reason = if with_reason {
            d.description.as_str()
        } else {
            ""
        };
        let mut line = self.described(self.path_code(other), reason, "  ");
        let elements = |id: &EntityId| {
            let name = inline_code(&self.typed_element_path(*id)?);
            Some(match id {
                EntityId::System(id) => {
                    self.with_kind_tag(name, self.project.system(*id).map(|s| s.kind)?)
                }
                _ => name,
            })
        };
        let linked: Vec<_> = d.linked.iter().filter_map(elements).collect();
        if with_reason && !linked.is_empty() {
            self.require_guide("export.guide_linked");
            let linked = self.labeled(self.tr("export.linked_label"), &linked.join(", "));
            line.push_str(&format!("\n  - {linked}"));
        }
        format!("- {line}")
    }

    // --- Une classe ---

    fn write_class(&self, title: &str, class: &Class, out: &mut Vec<String>) {
        match class.kind {
            ClassKind::Class => {}
            ClassKind::Struct => self.require_guide("export.guide_structure"),
            ClassKind::Enumeration => self.require_guide("export.guide_enumeration"),
            ClassKind::Interface => self.require_guide("export.guide_interface"),
            ClassKind::Trait => self.require_guide("export.guide_trait"),
        }
        out.push(format!(
            "### {} {}",
            self.tr(class_kind_key(class.kind)),
            inline_code(title)
        ));
        if !class.description.trim().is_empty() {
            out.push(block_quote(&class.description));
        }
        self.write_notes_and_links(&class.comment, &class.links, out);
        if !class.implements.is_empty() {
            self.require_guide("export.guide_implements");
            let types = class.implements.iter();
            let types = types.map(|ty| inline_code(&self.names.type_name(class.system, ty)));
            let types: Vec<_> = types.collect();
            let title = format!("**{}**", self.tr(implements_key(class.kind)));
            out.push(self.labeled(&title, &types.join(", ")));
        }
        let enumeration = class.kind == ClassKind::Enumeration;
        let attributes: Vec<String> = self
            .project
            .attributes_of(class.id)
            .into_iter()
            .map(|a| {
                let signature = match (&a.spec.ty, enumeration) {
                    (TypeRef::Unspecified, true) => self.names.name(&a.name),
                    (_, true) => {
                        let carried = self.type_spec(class.system, &a.spec);
                        format!("{}({carried})", self.names.name(&a.name))
                    }
                    (_, false) => self.typed_name(class.system, &a.name, &a.spec),
                };
                self.member_item(&signature, &a.description, &a.comment)
            })
            .collect();
        let (label, none) = if enumeration {
            ("export.variants_label", "export.list_none_feminine")
        } else {
            ("export.attributes_label", "export.list_none")
        };
        out.extend(self.constrained_list(label, none, class.attributes_exhaustive, &attributes));
        let methods: Vec<String> = self
            .project
            .methods_of(class.id)
            .into_iter()
            .map(|m| self.method_item(class.system, m))
            .collect();
        // Une structure n'a pas de comportement : on ne dit pas qu'elle n'a aucune méthode.
        if class.kind == ClassKind::Struct && methods.is_empty() {
            return;
        }
        out.extend(self.constrained_list(
            "export.methods_label",
            "export.list_none_feminine",
            class.methods_exhaustive,
            &methods,
        ));
    }

    /// Liste dont le titre dit si elle est exhaustive. Vide, elle n'est écrite que si elle l'est :
    /// elle interdit alors d'ajouter quoi que ce soit.
    fn constrained_list(
        &self,
        label: &'static str,
        none: &'static str,
        exhaustive: bool,
        items: &[String],
    ) -> Option<String> {
        if items.is_empty() && !exhaustive {
            return None;
        }
        let mode = self.tr(if exhaustive {
            "export.list_exhaustive"
        } else {
            "export.list_open"
        });
        let head = format!("**{}** ({mode})", self.tr(label));
        Some(if items.is_empty() {
            self.labeled(&head, self.tr(none))
        } else {
            format!("{head}\n{}", items.join("\n"))
        })
    }

    /// Un élément de liste : signature en code, description après un tiret, note au-dessous.
    fn member_item(&self, signature: &str, description: &str, comment: &str) -> String {
        let line = self.described(inline_code(signature), description, "  ");
        format!("- {line}{}", self.note(comment, "  "))
    }

    /// `nom: Type`
    fn typed_name(&self, owner: SystemId, name: &str, spec: &TypeSpec) -> String {
        format!("{}: {}", self.names.name(name), self.type_spec(owner, spec))
    }

    fn method_item(&self, system: SystemId, m: &Method) -> String {
        let params = self.project.parameters_of(m.id);
        let args: Vec<_> = (params.iter())
            .map(|p| self.typed_name(system, &p.name, &p.spec))
            .collect();
        let ret = self.project.return_value(m.id);
        let mut signature = format!("{}({})", self.names.name(&m.name), args.join(", "));
        if let Some(r) = ret {
            signature.push_str(&format!(" -> {}", self.type_spec(system, &r.spec)));
        }
        let mut text = self.member_item(&signature, &m.description, &m.comment);
        let named = params.iter().map(|p| {
            (
                inline_code(&self.names.name(&p.name)),
                &p.description,
                &p.comment,
            )
        });
        let ret = ret.map(|r| {
            (
                self.tr("export.return_label").to_owned(),
                &r.description,
                &r.comment,
            )
        });
        for (label, description, comment) in named.chain(ret) {
            if description.trim().is_empty() && comment.trim().is_empty() {
                continue;
            }
            let line = if description.trim().is_empty() {
                label
            } else {
                self.labeled(&label, &escaped_lines(description, "    ", false))
            };
            text.push_str(&format!("\n  - {line}"));
            text.push_str(&self.note(comment, "    "));
        }
        text
    }

    /// `Type (copie)`
    fn type_spec(&self, owner: SystemId, spec: &TypeSpec) -> String {
        if spec.ty.depth() > 1 {
            self.require_guide("export.guide_collections");
        }
        let ty = self.names.type_name(owner, &spec.ty);
        match spec.passing {
            Passing::Unspecified => ty,
            Passing::Copy => format!("{ty} ({})", self.tr("export.passing_copy")),
            Passing::Reference => format!("{ty} ({})", self.tr("export.passing_reference")),
        }
    }
}
