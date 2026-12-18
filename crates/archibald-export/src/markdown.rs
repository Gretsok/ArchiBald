//! Rendu Markdown : compact, sans ambiguïté, pour un lecteur qui est une IA.

use crate::names::{Names, one_line, visible};
use crate::view::*;
use archibald_core::{
    Class, Dependency, DiagnosticKind, EntityId, MetadataField, Method, Passing, Project, System,
    SystemId, TypeSpec,
};
use archibald_i18n::Lang;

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
}

pub(crate) fn render(project: &Project, scope: SystemId, lang: Lang) -> String {
    let scope = if project.system(scope).is_some() {
        scope
    } else {
        project.root()
    };
    let r = Renderer {
        project,
        lang,
        scope,
        names: Names::new(project, lang),
        dependencies: Dependencies::of(project),
    };
    let mut blocks = Vec::new();
    r.overview(scope, &mut blocks);
    r.issues(scope, &mut blocks);
    r.context(scope, &mut blocks);
    for system in subtree(project, scope) {
        r.system(system, &mut blocks);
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
            ("export.guide_unnamed", used.unnamed.get()),
            ("export.guide_quoted", used.quoted.get()),
            ("export.guide_numbered", used.numbered.get()),
        ];
        // Ces phrases contiennent déjà leur code en ligne : pas d'échappement.
        let items: Vec<_> = guide
            .iter()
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
            let mut line = format!("{}- {}", "  ".repeat(depth), code(&self.names.system(id)));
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
            let line = self.described(self.path_code(a.id), &a.description, "  ");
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
                let path = self.path_code(e.system.id);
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
    }

    // --- Un système ---

    fn system(&self, s: &System, out: &mut Vec<String>) {
        out.push(format!("## {}", self.path_code(s.id)));
        if !s.description.trim().is_empty() {
            out.push(quote(&s.description));
        }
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
        out.push(format!(
            "### {} {}",
            self.t("export.class_label"),
            code(title)
        ));
        if !class.description.trim().is_empty() {
            out.push(quote(&class.description));
        }
        let attributes: Vec<String> = self
            .project
            .attributes_of(class.id)
            .into_iter()
            .map(|a| {
                let name = self.names.name(&a.name);
                let sig = format!("{name}: {}", self.type_spec(class.system, &a.spec));
                self.item(&sig, &a.description)
            })
            .collect();
        out.extend(self.list(
            "export.attributes_label",
            "export.list_none",
            class.attributes_exhaustive,
            &attributes,
        ));
        let methods: Vec<String> = self
            .project
            .methods_of(class.id)
            .into_iter()
            .map(|m| self.method(class.system, m))
            .collect();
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
        for p in params.iter().filter(|p| !p.description.trim().is_empty()) {
            text.push_str(&format!(
                "\n  - {}",
                self.labeled(
                    &code(&self.names.name(&p.name)),
                    &esc_multiline(&p.description, "    ", false)
                )
            ));
        }
        if let Some(r) = ret.filter(|r| !r.description.trim().is_empty()) {
            text.push_str(&format!(
                "\n  - {}",
                self.labeled(
                    self.t("export.return_label"),
                    &esc_multiline(&r.description, "    ", false)
                )
            ));
        }
        text
    }

    /// `Type (copie)`
    fn type_spec(&self, owner: SystemId, spec: &TypeSpec) -> String {
        let ty = self.names.type_name(owner, &spec.ty);
        match spec.passing {
            Passing::Unspecified => ty,
            Passing::Copy => format!("{ty} ({})", self.t("export.passing_copy")),
            Passing::Reference => format!("{ty} ({})", self.t("export.passing_reference")),
        }
    }
}
