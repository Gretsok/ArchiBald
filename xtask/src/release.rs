//! Les notes d'une version, telles que la page GitHub de la version les montre : l'anglais puis le
//! français, et où trouver la marche à suivre pour installer.

/// `tag` : le tag de la version (`v0.2.0`, `launcher-v0.1.0`), dont le README sert de référence.
pub fn format_release_page(tag: &str, english: &str, french: &str, repository: &str) -> String {
    let english = join_wrapped_lines(english);
    let french = join_wrapped_lines(french);
    format!(
        "## English\n\n{english}\n\n## Français\n\n{french}\n\n---\n\n\
         **Installation** : [English]({repository}#installation) · \
         [Français]({repository}/blob/{tag}/README.fr.md#installation) — \
         SHA-256 : `SHA256SUMS`\n"
    )
}

/// Recolle les lignes coupées d'un paragraphe ou d'un élément de liste : la page d'une version sur
/// GitHub fait de chaque retour à la ligne un saut de ligne visible. Titres, lignes vides, débuts
/// d'élément, tableaux et blocs de code restent tels quels.
fn join_wrapped_lines(markdown: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_code = false;
    // La dernière ligne écrite peut-elle recevoir une suite ?
    let mut open = false;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            out.push(line.to_owned());
            open = false;
            continue;
        }
        if in_code {
            out.push(line.to_owned());
            continue;
        }
        let standalone = trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with('>')
            || trimmed.starts_with('|')
            || trimmed == "---";
        if open
            && !standalone
            && !starts_list_item(trimmed)
            && let Some(last) = out.last_mut()
        {
            last.push(' ');
            last.push_str(trimmed.trim_end());
            continue;
        }
        out.push(line.trim_end().to_owned());
        open = !standalone;
    }
    out.join("\n")
}

/// Début d'un élément de liste, à puces ou numéroté.
fn starts_list_item(line: &str) -> bool {
    ["- ", "* ", "+ "]
        .iter()
        .any(|bullet| line.starts_with(bullet))
        || line
            .split_once(". ")
            .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_then_how_to_install() {
        let text = format_release_page(
            "v0.2.0",
            "### Added\n\n- Dark theme.",
            "### Ajouts\n\n- Thème sombre.",
            "https://github.com/owner/repo",
        );
        let english = text
            .find("## English\n\n### Added\n\n- Dark theme.")
            .unwrap();
        let french = text
            .find("## Français\n\n### Ajouts\n\n- Thème sombre.")
            .unwrap();
        assert!(english < french);
        assert!(
            text.contains("(https://github.com/owner/repo/blob/v0.2.0/README.fr.md#installation)")
        );
        assert!(text.ends_with('\n'));
    }

    /// Les journaux sont coupés à 100 colonnes ; la page d'une version, elle, garde chaque retour à
    /// la ligne. Une phrase coupée doit y arriver d'un seul tenant.
    #[test]
    fn paragraphs_and_items_come_out_on_one_line() {
        let wrapped = "First public version,\nfor everyone.\n\n### Added\n\n\
                       - **Graph.** Systems inside systems,\n  dependencies between them.\n\
                       - Second item.\n  - Nested item\n    continued.\n\n\
                       ```sh\nkeep this\n  as is\n```\n";
        let text = format_release_page("v0.1.0", wrapped, wrapped, "https://x.y/z");
        assert!(text.contains(
            "First public version, for everyone.\n\n### Added\n\n\
             - **Graph.** Systems inside systems, dependencies between them.\n\
             - Second item.\n  - Nested item continued.\n\n\
             ```sh\nkeep this\n  as is\n```"
        ));
    }
}
