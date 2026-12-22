//! Rendu Markdown : compact, sans ambiguïté, pour un lecteur qui est une IA.

use crate::names::{Names, one_line, visible};
use crate::view::*;
use archibald_core::{
    Class, ClassKind, ContextLink, Dependency, DiagnosticKind, EntityId, IoDirection, LinkKind,
    MetadataField, Method, Passing, Project, System, SystemId, SystemKind, TypeRef, TypeSpec,
};
use archibald_i18n::Lang;
use std::cell::RefCell;
use std::collections::HashSet;

// --- Échappement ---

/// Texte brut en une ligne : les retours à la ligne deviennent des espaces.
fn esc(text: &str) -> String {
    escape_line(&one_line(text), false)
}

/// Échappe les caractères qui changeraient le sens du Markdown. Le `_` n'est protégé qu'en bord
/// de mot (au milieu d'un identifiant il est inoffensif et l'alourdirait).
fn escape_line(line: &str, at_line_start: bool) -> String {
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
            '&' if is_entity(&chars[i + 1..]) => out.push_str("\\&"),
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

fn is_entity(after: &[char]) -> bool {
    let name = after
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || **c == '#')
        .count();
    name > 0 && after.get(name) == Some(&';')
}

/// Texte de l'auteur en bloc de citation : il ne peut pas passer pour la voix du document.
fn quote(text: &str) -> String {
    let text = esc_multiline(text, "", true);
    let lines: Vec<_> = text
        .lines()
        .map(|l| format!("> {l}").trim_end().to_owned())
        .collect();
    lines.join("\n")
}

/// Première ligne d'un texte, coupée : la suite est dans la section du système.
fn summary(text: &str) -> String {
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
        format!("{}…", esc(cut))
    } else if lines.len() > 1 {
        format!("{} …", esc(&first))
    } else {
        esc(&first)
    }
}

/// Texte sur plusieurs lignes ; `indent` préfixe chaque ligne après la première, pour rester dans
/// l'élément de liste en cours. `at_start` : la première ligne commence un bloc.
fn esc_multiline(text: &str, indent: &str, at_start: bool) -> String {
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
        out.push_str(&escape_line(line, i > 0 || at_start));
    }
    out
}

/// Code en ligne, valable même si le texte contient des accents graves.
fn code(text: &str) -> String {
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

struct Renderer<'a> {
    project: &'a Project,
    lang: Lang,
    scope: SystemId,
    names: Names<'a>,
    dependencies: Dependencies<'a>,
    /// Lignes du mode d'emploi dont le document a besoin : seules celles-là sont écrites.
    guides: RefCell<HashSet<&'static str>>,
}

/// Lignes du mode d'emploi propres à certains éléments, dans l'ordre où il les donne.
const OPTIONAL_GUIDES: [&str; 11] = [
    "export.guide_application",
    "export.guide_external",
    "export.guide_action",
    "export.guide_entry_points",
    "export.guide_exit_points",
    "export.guide_reference",
    "export.guide_structure",
    "export.guide_enumeration",
    "export.guide_collections",
    "export.guide_notes",
    "export.guide_links",
];

pub(crate) fn render(project: &Project, scope: SystemId, lang: Lang) -> String {
    let scope = effective_scope(project, scope);
    let r = Renderer {
        project,
        lang,
        scope,
        names: Names::new(project, lang),
        dependencies: Dependencies::of(project),
        guides: RefCell::default(),
    };
    let mut blocks = Vec::new();
    r.overview(scope, &mut blocks);
    r.points(
        scope,
        SystemKind::is_entry_point,
        "export.entry_points_title",
        &mut blocks,
    );
    r.points(
        scope,
        SystemKind::is_exit_point,
        "export.exit_points_title",
        &mut blocks,
    );
    r.issues(scope, &mut blocks);
    r.context(scope, &mut blocks);
    for system in subtree(project, scope) {
        // Une action se lit dans la section de son système ; une référence renvoie à sa cible.
        let nested = system.kind == SystemKind::Action && system.id != scope;
        if !nested && system.kind != SystemKind::Reference {
            r.system(system, &mut blocks);
        }
    }
    // En dernier : le mode d'emploi n'explique que les conventions employées plus bas.
    blocks.insert(0, r.header(scope));
    let mut out = blocks.join("\n\n");
    out.push('\n');
    out
}

impl Renderer<'_> {
    fn t(&self, key: &'static str) -> &'static str {
        self.lang.tr(key)
    }

    /// Le document emploie une notion que le mode d'emploi doit expliquer.
    fn uses(&self, guide: &'static str) {
        self.guides.borrow_mut().insert(guide);
    }

    /// Ligne du mode d'emploi qui explique un genre de système.
    fn kind_guide(&self, kind: SystemKind) {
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
        self.uses(guide);
    }

    /// `` `chemin` `` suivi du genre en minuscules, `` `chemin` (application) ``.
    fn tagged(&self, code: String, kind: SystemKind) -> String {
        let Some(tag) = system_kind_tag(kind) else {
            return code;
        };
        self.kind_guide(kind);
        format!("{code} ({})", self.t(tag))
    }

    /// « renvoi vers `cible` ».
    fn reference_line(&self, s: &System) -> String {
        self.kind_guide(SystemKind::Reference);
        let target = reference_target(s).filter(|t| self.project.system(*t).is_some());
        let target = target.map_or_else(|| code("?"), |t| self.path_code(t));
        fill(self.lang, "export.reference_to", &[("target", &target)])
    }

    /// « étiquette : valeur », avec la ponctuation de la langue ; sans valeur, l'étiquette seule
    /// suivie de son deux-points.
    fn labeled(&self, label: &str, value: &str) -> String {
        fill(
            self.lang,
            "export.labeled",
            &[("label", label), ("value", value)],
        )
        .trim_end()
        .to_owned()
    }

    fn path_code(&self, id: SystemId) -> String {
        code(&self.names.path(id))
    }

    /// `code — texte de l'auteur`, ou le code seul.
    fn described(&self, code: String, description: &str, indent: &str) -> String {
        if description.trim().is_empty() {
            code
        } else {
            format!("{code} — {}", esc_multiline(description, indent, false))
        }
    }

    fn header(&self, scope: SystemId) -> String {
        let project = self.names.system(self.project.root());
        let title = if scope == self.project.root() {
            fill(self.lang, "export.doc_title", &[("project", &project)])
        } else {
            fill(
                self.lang,
                "export.doc_title_scope",
                &[("path", &self.names.path(scope)), ("project", &project)],
            )
        };
        let used = &self.names.used;
        let guide = [
            ("export.guide_direction", true),
            ("export.guide_data", true),
            ("export.guide_lists", true),
            ("export.guide_dependencies", true),
            ("export.guide_types", true),
            ("export.guide_free", true),
            ("export.guide_unknown", true),
        ];
        let guides = self.guides.borrow();
        let optional = OPTIONAL_GUIDES
            .iter()
            .map(|key| (*key, guides.contains(key)));
        let names = [
            ("export.guide_unnamed", used.unnamed.get()),
            ("export.guide_quoted", used.quoted.get()),
            ("export.guide_numbered", used.numbered.get()),
        ];
        // Ces phrases contiennent déjà leur code en ligne : pas d'échappement.
        let items: Vec<_> = guide
            .into_iter()
            .chain(optional)
            .chain(names)
            .filter(|(_, shown)| *shown)
            .map(|(key, _)| format!("- {}", self.t(key)))
            .collect();
        format!(
            "# {}\n\n**{}**\n{}",
            esc(&title),
            self.t("export.guide_title"),
            items.join("\n")
        )
    }

    fn overview(&self, scope: SystemId, out: &mut Vec<String>) {
        if ordered_children(self.project, scope).is_empty() {
            return;
        }
        let mut lines = vec![
            format!("## {}", self.t("export.overview_title")),
            String::new(),
        ];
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
            let name = self.tagged(code(&self.names.system(id)), s.kind);
            let mut line = format!("{indent}- {name}");
            let summary = summary(&s.description);
            if !summary.is_empty() {
                line.push_str(" — ");
                line.push_str(&summary);
            }
            lines.push(line);
            for c in ordered_children(self.project, id).into_iter().rev() {
                stack.push((c.id, depth + 1));
            }
        }
        out.push(lines.join("\n"));
    }

    fn issues(&self, scope: SystemId, out: &mut Vec<String>) {
        let lines: Vec<_> = issues(self.project, scope)
            .iter()
            .filter_map(|d| match &d.kind {
                DiagnosticKind::MissingDependency { from, to } => Some(fill(
                    self.lang,
                    "export.issue_missing_dependency",
                    &[
                        ("element", &code(&self.element(d.target)?)),
                        ("from", &self.path_code(*from)),
                        ("to", &self.path_code(*to)),
                    ],
                )),
                DiagnosticKind::DependencyCycle { systems } => {
                    let systems: Vec<_> = systems.iter().map(|s| self.path_code(*s)).collect();
                    Some(fill(
                        self.lang,
                        "export.issue_cycle",
                        &[("systems", &systems.join(", "))],
                    ))
                }
                _ => None,
            })
            .map(|line| format!("- {line}"))
            .collect();
        if !lines.is_empty() {
            let title = self.t("export.issues_title");
            out.push(format!("## {title}\n\n{}", lines.join("\n")));
        }
    }

    /// Chemin de ce qui porte un type.
    fn element(&self, id: EntityId) -> Option<String> {
        if let EntityId::IoValue(id) = id {
            let v = self.project.io_value(id)?;
            return Some(format!(
                "{} / {}",
                self.names.path(v.owner),
                self.names.name(&v.name)
            ));
        }
        let class = self.project.class(self.project.owning_class(id)?)?;
        let class = self.names.class_path(class);
        let method = |id| {
            let name = &self.project.method(id)?.name;
            Some(format!("{class} / {}", self.names.name(name)))
        };
        match id {
            EntityId::Attribute(id) => {
                let name = &self.project.attribute(id)?.name;
                Some(format!("{class} / {}", self.names.name(name)))
            }
            EntityId::Parameter(id) => {
                let p = self.project.parameter(id)?;
                Some(format!(
                    "{} / {}",
                    method(p.method)?,
                    self.names.name(&p.name)
                ))
            }
            EntityId::ReturnValue(id) => Some(format!(
                "{} / {}",
                method(id)?,
                self.t("export.return_label")
            )),
            _ => None,
        }
    }

    /// Ce qu'un export partiel doit emprunter au reste du projet : règles des parents, sens des
    /// métadonnées, systèmes et classes utilisés sans en faire partie.
    fn context(&self, scope: SystemId, out: &mut Vec<String>) {
        if scope == self.project.root() {
            return;
        }
        let path = self.path_code(scope);
        out.push(format!("## {}", self.t("export.context_title")));
        out.push(fill(self.lang, "export.context_note", &[("path", &path)]));
        let mut ancestors: Vec<_> = self.project.ancestors_or_self(scope).skip(1).collect();
        ancestors.reverse();
        let mut lines = vec![format!("**{}**", self.t("export.context_ancestors"))];
        let mut fields = Vec::new();
        for a in &ancestors {
            let head = self.tagged(self.path_code(a.id), a.kind);
            let line = self.described(head, &a.description, "  ");
            lines.push(format!("- {line}"));
            lines.extend(self.metadata_lines(a.id, "  ", false));
            if let Some(list) = self.depends_on(a) {
                let list: Vec<_> = list.lines().map(|l| format!("    {l}")).collect();
                lines.push(format!("  - {}", list.join("\n").trim_start()));
            }
            fields.extend(self.own_field_lines(a.id));
            fields.extend(self.field_lines(a.id));
        }
        out.push(lines.join("\n"));
        if !fields.is_empty() {
            let title = self.t("export.context_fields");
            out.push(format!("**{title}**\n{}", fields.join("\n")));
        }
        let externals = externals(self.project, scope);
        let others: Vec<_> = externals
            .iter()
            .filter(|e| !self.project.is_ancestor_or_self(e.system.id, scope))
            .map(|e| {
                let path = self.tagged(self.path_code(e.system.id), e.system.kind);
                format!("- {}", self.described(path, &e.system.description, "  "))
            })
            .collect();
        if !others.is_empty() {
            let title = self.t("export.context_external");
            out.push(format!("**{title}**\n{}", others.join("\n")));
        }
        for class in externals.iter().flat_map(|e| &e.classes) {
            self.class(&self.names.class_path(class), class, out);
        }
        // Ce qu'offre un système externe : sans ses actions, le périmètre ne saurait pas l'utiliser.
        let offered = externals
            .iter()
            .filter(|e| e.system.kind == SystemKind::External);
        for action in offered.flat_map(|e| self.actions_of(e.system.id)) {
            let heading = format!(
                "### {} {}",
                self.t("export.kind_action"),
                self.path_code(action.id)
            );
            self.kind_guide(SystemKind::Action);
            out.push(heading);
            self.node_head(action, out);
        }
    }

    // --- Points d'entrée et de sortie ---

    /// Où le programme démarre, ou bien où il agit vers l'extérieur : chaque application, puis le
    /// chemin de ses systèmes jusqu'aux points voulus ; à la fin, ceux qu'aucune application ne
    /// contient.
    fn points(
        &self,
        scope: SystemId,
        wanted: fn(SystemKind) -> bool,
        title: &'static str,
        out: &mut Vec<String>,
    ) {
        let mut groups: Vec<(Option<SystemId>, Vec<SystemId>)> = Vec::new();
        for s in subtree(self.project, scope) {
            if !wanted(s.kind) {
                continue;
            }
            let app = application_of(self.project, s.id).map(|a| a.id);
            match groups.iter_mut().find(|(a, _)| *a == app) {
                Some((_, ids)) => ids.push(s.id),
                None => groups.push((app, vec![s.id])),
            }
        }
        if groups.is_empty() {
            return;
        }
        // Hors application en dernier : c'est l'exception.
        groups.sort_by_key(|(app, _)| app.is_none());
        let mut lines = vec![format!("## {}", self.t(title)), String::new()];
        for (app, ids) in groups {
            match app {
                Some(app) => {
                    let head = self.tagged(self.path_code(app), SystemKind::Application);
                    lines.push(format!("- {head}"));
                    let mut keep = HashSet::new();
                    for id in &ids {
                        let chain = self.project.ancestors_or_self(*id);
                        keep.extend(chain.map(|s| s.id).take_while(|s| *s != app));
                    }
                    self.point_tree(app, &keep, 1, &mut lines);
                }
                None => {
                    lines.push(format!("- {}", self.t("export.entry_points_outside")));
                    for id in ids {
                        lines.push(format!("  - {}", self.point_line(self.path_code(id), id)));
                    }
                }
            }
        }
        out.push(lines.join("\n"));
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
            let name = code(&self.names.system(child.id));
            // Un point est une feuille : le reste n'est là que pour y mener.
            if child.kind.is_leaf() {
                lines.push(format!("{indent}- {}", self.point_line(name, child.id)));
            } else {
                lines.push(format!("{indent}- {}", self.tagged(name, child.kind)));
                self.point_tree(child.id, keep, depth + 1, lines);
            }
        }
    }

    /// `` `nom` (endpoint HTTP) — `POST /route` ``, `` `nom` (fichier) — `factures/{mois}.pdf` ``.
    fn point_line(&self, name: String, id: SystemId) -> String {
        let Some(s) = self.project.system(id) else {
            return name;
        };
        let line = self.tagged(name, s.kind);
        match self.request(s).or_else(|| self.destination(s)) {
            Some(place) => format!("{line} — {place}"),
            None => line,
        }
    }

    /// Où va ce qui sort, en code ; `None` si rien n'est précisé.
    fn destination(&self, s: &System) -> Option<String> {
        let text = one_line(&s.destination);
        (s.kind.has_destination() && !text.is_empty()).then(|| code(&text))
    }

    /// Méthode et route d'un endpoint, ou adresse d'un appel, en code ; `None` si rien n'est
    /// précisé.
    fn request(&self, s: &System) -> Option<String> {
        if !s.kind.has_route() {
            return None;
        }
        let method = http_method_text(s.http_method);
        let route = one_line(&s.route);
        let text = match (method, route.is_empty()) {
            (None, true) => return None,
            (Some(m), true) => m.to_owned(),
            (None, false) => route,
            (Some(m), false) => format!("{m} {route}"),
        };
        Some(code(&text))
    }

    // --- Un système ---

    fn system(&self, s: &System, out: &mut Vec<String>) {
        let path = self.path_code(s.id);
        let heading = match system_kind_key(s.kind) {
            Some(kind) => {
                self.kind_guide(s.kind);
                format!("## {} {path}", self.t(kind))
            }
            None => format!("## {path}"),
        };
        self.system_body(s, heading, out);
    }

    fn actions_of(&self, system: SystemId) -> Vec<&System> {
        let children = ordered_children(self.project, system).into_iter();
        children.filter(|c| c.kind == SystemKind::Action).collect()
    }

    /// Ce qui dit à quoi sert un nœud : description, notes, liens, déclenchement, entrée, sortie.
    fn node_head(&self, s: &System, out: &mut Vec<String>) {
        if !s.description.trim().is_empty() {
            out.push(quote(&s.description));
        }
        self.notes_and_links(&s.comment, &s.links, out);
        if s.kind == SystemKind::Task {
            let mut lines = Vec::new();
            for (key, text) in [
                ("export.trigger_when", &s.schedule),
                ("export.trigger_repeats", &s.recurrence),
            ] {
                if !text.trim().is_empty() {
                    let value = esc_multiline(text, "  ", false);
                    lines.push(format!("- {}", self.labeled(self.t(key), &value)));
                }
            }
            if !lines.is_empty() {
                let title = self.t("export.trigger_title");
                out.push(format!("**{title}**\n{}", lines.join("\n")));
            }
        }
        for (key, place) in [
            ("export.request_label", self.request(s)),
            ("export.fl_destination", self.destination(s)),
        ] {
            if let Some(place) = place {
                let title = format!("**{}**", self.t(key));
                out.push(self.labeled(&title, &place));
            }
        }
        for direction in [IoDirection::Input, IoDirection::Output] {
            if s.kind.accepts_io(direction) {
                self.io(s, direction, out);
            }
        }
    }

    /// Entrée ou sortie : le texte de l'auteur, puis les valeurs typées.
    fn io(&self, s: &System, direction: IoDirection, out: &mut Vec<String>) {
        let (title, text) = match direction {
            IoDirection::Input => ("export.input_title", &s.input),
            IoDirection::Output => ("export.output_title", &s.output),
        };
        let values = self.project.io_values(s.id, direction);
        if text.trim().is_empty() && values.is_empty() {
            return;
        }
        let title = exit_io_key(s.kind, direction).unwrap_or(title);
        let title = format!("**{}**", self.t(title));
        let mut block = if text.trim().is_empty() {
            title
        } else {
            self.labeled(&title, &esc_multiline(text, "", false))
        };
        // Une feuille n'a pas de classe : ses types sans chemin sont ceux de son système.
        let owner = s.parent.unwrap_or(s.id);
        for v in values {
            let sig = format!(
                "{}: {}",
                self.names.name(&v.name),
                self.type_spec(owner, &v.spec)
            );
            block.push('\n');
            block.push_str(&self.item(&sig, &v.description));
            block.push_str(&self.note(&v.comment, "  "));
        }
        out.push(block);
    }

    /// Notes de l'auteur en citation, puis liens de contexte.
    fn notes_and_links(&self, comment: &str, links: &[ContextLink], out: &mut Vec<String>) {
        if !comment.trim().is_empty() {
            self.uses("export.guide_notes");
            out.push(format!(
                "**{}**\n{}",
                self.t("export.notes_title"),
                quote(comment)
            ));
        }
        let links: Vec<_> = links
            .iter()
            .filter(|l| !l.target.trim().is_empty() || !l.label.trim().is_empty())
            .map(|l| {
                let mut head = code(&l.target);
                if l.kind == LinkKind::LocalPath {
                    head.push_str(&format!(" ({})", self.t("export.link_local")));
                }
                format!("- {}", self.described(head, &l.label, "  "))
            })
            .collect();
        if !links.is_empty() {
            self.uses("export.guide_links");
            out.push(format!(
                "**{}**\n{}",
                self.t("export.links_title"),
                links.join("\n")
            ));
        }
    }

    /// Sous-élément « note : … » d'un membre ; vide sans commentaire.
    fn note(&self, comment: &str, indent: &str) -> String {
        if comment.trim().is_empty() {
            return String::new();
        }
        self.uses("export.guide_notes");
        let text = esc_multiline(comment, &format!("{indent}  "), false);
        format!(
            "\n{indent}- {}",
            self.labeled(self.t("export.note_label"), &text)
        )
    }

    fn system_body(&self, s: &System, heading: String, out: &mut Vec<String>) {
        out.push(heading);
        self.node_head(s, out);
        let meta = self.metadata_lines(s.id, "", true);
        if !meta.is_empty() {
            out.push(format!(
                "**{}**\n{}",
                self.t("export.metadata_title"),
                meta.join("\n")
            ));
        }
        let own = self.own_field_lines(s.id);
        if !own.is_empty() {
            let title = self.t("export.own_fields_title");
            out.push(format!("**{title}**\n{}", own.join("\n")));
        }
        let fields = self.field_lines(s.id);
        if !fields.is_empty() {
            let title = self.t("export.fields_title");
            out.push(format!("**{title}**\n{}", fields.join("\n")));
        }
        out.extend(self.depends_on(s));
        self.used_by(s.id, out);
        for class in ordered_classes(self.project, s.id) {
            self.class(&self.names.class(class), class, out);
        }
        for action in self.actions_of(s.id) {
            self.kind_guide(SystemKind::Action);
            let name = code(&self.names.system(action.id));
            let heading = format!("### {} {name}", self.t("export.kind_action"));
            self.system_body(action, heading, out);
        }
    }

    /// Valeurs renseignées, puis champs obligatoires manquants. `with_missing` est faux pour les
    /// ancêtres du contexte : leurs manques ne concernent pas le périmètre.
    fn metadata_lines(&self, system: SystemId, indent: &str, with_missing: bool) -> Vec<String> {
        metadata_of(self.project, system)
            .iter()
            .filter_map(|entry| {
                let name = self.label(&entry.field.name);
                let value = match entry.resolved() {
                    Some(Resolved::Text(t)) => esc_multiline(t, &format!("{indent}  "), false),
                    Some(Resolved::Option { label: Some(l), .. }) => self.label(l),
                    Some(Resolved::Option { label: None, .. }) => {
                        esc(self.t("export.metadata_unknown_option"))
                    }
                    None if entry.field.required && with_missing => {
                        format!("**{}**", self.t("export.metadata_missing"))
                    }
                    None => return None,
                };
                Some(format!("{indent}- {}", self.labeled(&name, &value)))
            })
            .collect()
    }

    /// Nom seul dans son code (champ, option) : rien à départager, donc pas de guillemets.
    fn label(&self, name: &str) -> String {
        if name.trim().is_empty() {
            code(&self.names.name(""))
        } else {
            code(name)
        }
    }

    /// Champs qu'un système définit pour son contenu.
    fn field_lines(&self, system: SystemId) -> Vec<String> {
        let fields = self.project.fields_defined_by(system).into_iter();
        fields.map(|f| self.field_line(f)).collect()
    }

    /// Champs propres à un système : leur sens éclaire ses valeurs.
    fn own_field_lines(&self, system: SystemId) -> Vec<String> {
        let fields = self.project.own_fields(system).into_iter();
        fields.map(|f| self.field_line(f)).collect()
    }

    fn field_line(&self, f: &MetadataField) -> String {
        let mut traits = Vec::new();
        if f.required {
            traits.push(self.t("export.field_required").to_owned());
        }
        traits.push(match &f.kind {
            archibald_core::MetadataKind::FreeText => self.t("export.field_free").to_owned(),
            archibald_core::MetadataKind::Enumeration(options) => {
                let options: Vec<_> = options.iter().map(|o| self.label(&o.label)).collect();
                fill(
                    self.lang,
                    "export.field_choice",
                    &[("options", &options.join(", "))],
                )
            }
        });
        let head = format!("{} ({})", self.label(&f.name), traits.join(", "));
        format!("- {}", self.described(head, &f.description, "  "))
    }

    /// Dépendances déclarées. Une liste vide n'est dite que si elle interdit quelque chose.
    fn depends_on(&self, s: &System) -> Option<String> {
        let items: Vec<_> = self
            .dependencies
            .outgoing(s.id)
            .iter()
            .map(|d| self.dependency(d, d.to, true))
            .collect();
        self.list(
            "export.depends_on_title",
            "export.list_none",
            s.strict_dependencies,
            &items,
        )
    }

    fn used_by(&self, system: SystemId, out: &mut Vec<String>) {
        let incoming = self.dependencies.incoming(system);
        if incoming.is_empty() {
            return;
        }
        let mut lines = vec![format!("**{}**", self.t("export.used_by_title"))];
        for d in incoming {
            // Dans le périmètre, la raison est déjà écrite chez celui qui dépend.
            let reason = !in_subtree(self.project, self.scope, d.from);
            lines.push(self.dependency(d, d.from, reason));
        }
        out.push(lines.join("\n"));
    }

    fn dependency(&self, d: &Dependency, other: SystemId, reason: bool) -> String {
        let reason = if reason { d.description.as_str() } else { "" };
        let line = self.described(self.path_code(other), reason, "  ");
        format!("- {line}")
    }

    // --- Une classe ---

    fn class(&self, title: &str, class: &Class, out: &mut Vec<String>) {
        match class.kind {
            ClassKind::Class => {}
            ClassKind::Struct => self.uses("export.guide_structure"),
            ClassKind::Enumeration => self.uses("export.guide_enumeration"),
        }
        out.push(format!(
            "### {} {}",
            self.t(class_kind_key(class.kind)),
            code(title)
        ));
        if !class.description.trim().is_empty() {
            out.push(quote(&class.description));
        }
        self.notes_and_links(&class.comment, &class.links, out);
        let enumeration = class.kind == ClassKind::Enumeration;
        let attributes: Vec<String> = self
            .project
            .attributes_of(class.id)
            .into_iter()
            .map(|a| {
                let name = self.names.name(&a.name);
                let sig = match (&a.spec.ty, enumeration) {
                    (TypeRef::Unspecified, true) => name,
                    (_, true) => format!("{name}({})", self.type_spec(class.system, &a.spec)),
                    (_, false) => format!("{name}: {}", self.type_spec(class.system, &a.spec)),
                };
                self.item(&sig, &a.description) + &self.note(&a.comment, "  ")
            })
            .collect();
        let (label, none) = if enumeration {
            ("export.variants_label", "export.list_none_feminine")
        } else {
            ("export.attributes_label", "export.list_none")
        };
        out.extend(self.list(label, none, class.attributes_exhaustive, &attributes));
        let methods: Vec<String> = self
            .project
            .methods_of(class.id)
            .into_iter()
            .map(|m| self.method(class.system, m))
            .collect();
        // Une structure n'a pas de comportement : on ne dit pas qu'elle n'a aucune méthode.
        if class.kind == ClassKind::Struct && methods.is_empty() {
            return;
        }
        out.extend(self.list(
            "export.methods_label",
            "export.list_none_feminine",
            class.methods_exhaustive,
            &methods,
        ));
    }

    fn list(
        &self,
        label: &'static str,
        none: &'static str,
        exhaustive: bool,
        items: &[String],
    ) -> Option<String> {
        if items.is_empty() && !exhaustive {
            return None;
        }
        let mode = self.t(if exhaustive {
            "export.list_exhaustive"
        } else {
            "export.list_open"
        });
        let head = format!("**{}** ({mode})", self.t(label));
        Some(if items.is_empty() {
            self.labeled(&head, self.t(none))
        } else {
            format!("{head}\n{}", items.join("\n"))
        })
    }

    /// Un élément de liste : signature en code, description après un tiret.
    fn item(&self, signature: &str, description: &str) -> String {
        format!("- {}", self.described(code(signature), description, "  "))
    }

    fn method(&self, system: SystemId, m: &Method) -> String {
        let params = self.project.parameters_of(m.id);
        let args = params
            .iter()
            .map(|p| {
                format!(
                    "{}: {}",
                    self.names.name(&p.name),
                    self.type_spec(system, &p.spec)
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let ret = self.project.return_value(m.id);
        let mut sig = format!("{}({args})", self.names.name(&m.name));
        if let Some(r) = ret {
            sig.push_str(&format!(" -> {}", self.type_spec(system, &r.spec)));
        }
        let mut text = self.item(&sig, &m.description);
        text.push_str(&self.note(&m.comment, "  "));
        let named = params
            .iter()
            .map(|p| (code(&self.names.name(&p.name)), &p.description, &p.comment));
        let ret = ret.map(|r| {
            (
                self.t("export.return_label").to_owned(),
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
                self.labeled(&label, &esc_multiline(description, "    ", false))
            };
            text.push_str(&format!("\n  - {line}"));
            text.push_str(&self.note(comment, "    "));
        }
        text
    }

    /// `Type (copie)`
    fn type_spec(&self, owner: SystemId, spec: &TypeSpec) -> String {
        if spec.ty.depth() > 1 {
            self.uses("export.guide_collections");
        }
        let ty = self.names.type_name(owner, &spec.ty);
        match spec.passing {
            Passing::Unspecified => ty,
            Passing::Copy => format!("{ty} ({})", self.t("export.passing_copy")),
            Passing::Reference => format!("{ty} ({})", self.t("export.passing_reference")),
        }
    }
}
