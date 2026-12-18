//! Les notes d'une version, telles que la page GitHub de la version les montre : l'anglais puis le
//! français, et où trouver la marche à suivre pour installer.

use crate::semver::Version;

pub fn notes(version: &Version, english: &str, french: &str, repository: &str) -> String {
    format!(
        "## English\n\n{english}\n\n## Français\n\n{french}\n\n---\n\n\
         **Installation** : [English]({repository}#installation) · \
         [Français]({repository}/blob/v{version}/README.fr.md#installation) — \
         SHA-256 : `SHA256SUMS`\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_then_how_to_install() {
        let text = notes(
            &"0.2.0".parse().unwrap(),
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
}
