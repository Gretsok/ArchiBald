//! Lecture et écriture d'un `Cargo.toml`, ligne à ligne : le reste du fichier (commentaires, ordre)
//! ne bouge pas.

use crate::semver::Version;

/// Métadonnées de publication de l'application, dans le `Cargo.toml` racine.
pub const METADATA: &str = "[workspace.metadata.archibald]";

/// La valeur brute de `key` dans `section`, et l'index de sa ligne.
fn find_value(manifest: &str, section: &str, key: &str) -> Result<(usize, String), String> {
    let mut inside = false;
    for (index, line) in manifest.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == section;
            continue;
        }
        if !inside {
            continue;
        }
        let Some((name, value)) = trimmed.split_once('=') else {
            continue;
        };
        if name.trim() == key {
            return Ok((index, value.trim().to_owned()));
        }
    }
    Err(format!("{key} introuvable dans {section}"))
}

/// La valeur texte de `key` dans `section`, et l'index de sa ligne.
fn find_text(manifest: &str, section: &str, key: &str) -> Result<(usize, String), String> {
    let (index, value) = find_value(manifest, section, key)?;
    let text = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .ok_or_else(|| format!("{section} {key} : chaîne attendue, trouvé {value}"))?;
    Ok((index, text.to_owned()))
}

pub fn version(manifest: &str, section: &str) -> Result<Version, String> {
    find_text(manifest, section, "version")?.1.parse()
}

pub fn repository(manifest: &str) -> Result<String, String> {
    Ok(find_text(manifest, "[workspace.package]", "repository")?
        .1
        .trim_end_matches('/')
        .to_owned())
}

fn replace_line(manifest: &str, at: usize, line: String) -> String {
    let mut out: Vec<String> = manifest.lines().map(str::to_owned).collect();
    out[at] = line;
    let mut text = out.join("\n");
    if manifest.ends_with('\n') {
        text.push('\n');
    }
    text
}

pub fn set_version(manifest: &str, section: &str, version: &Version) -> Result<String, String> {
    let (at, _) = find_text(manifest, section, "version")?;
    Ok(replace_line(
        manifest,
        at,
        format!("version = \"{version}\""),
    ))
}

/// Format des données de la dernière version publiée de l'application.
pub fn published_format(manifest: &str) -> Result<i64, String> {
    let (_, value) = find_value(manifest, METADATA, "format")?;
    value
        .parse()
        .map_err(|_| format!("{METADATA} format : entier attendu, trouvé {value}"))
}

pub fn set_published_format(manifest: &str, format: i64) -> Result<String, String> {
    let (at, _) = find_value(manifest, METADATA, "format")?;
    Ok(replace_line(manifest, at, format!("format = {format}")))
}

/// Version la plus ancienne du lanceur qui sait démarrer l'application.
pub fn min_launcher(manifest: &str) -> Result<Version, String> {
    find_text(manifest, METADATA, "min_launcher")?.1.parse()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"[workspace]
members = ["crates/*"]

[workspace.package]
version = "0.1.0"
edition = "2024"
repository = "https://github.com/owner/repo/"

[workspace.metadata.archibald]
# Commentaire gardé.
format = 3
min_launcher = "0.1.0"

[workspace.dependencies]
version = "not this one"
"#;

    const WORKSPACE: &str = "[workspace.package]";

    #[test]
    fn reads_the_workspace_fields() {
        assert_eq!(version(MANIFEST, WORKSPACE).unwrap().to_string(), "0.1.0");
        assert_eq!(
            repository(MANIFEST).unwrap(),
            "https://github.com/owner/repo"
        );
        assert_eq!(published_format(MANIFEST).unwrap(), 3);
        assert_eq!(min_launcher(MANIFEST).unwrap().to_string(), "0.1.0");
    }

    #[test]
    fn reads_a_crate_version() {
        let launcher = "[package]\nname = \"l\"\nversion = \"1.2.0\"\n\n[dependencies]\n";
        assert_eq!(version(launcher, "[package]").unwrap().to_string(), "1.2.0");
        let next = set_version(launcher, "[package]", &"1.3.0".parse().unwrap()).unwrap();
        assert_eq!(next, launcher.replace("1.2.0", "1.3.0"));
    }

    #[test]
    fn changes_only_the_line_concerned() {
        let next = set_version(MANIFEST, WORKSPACE, &"0.2.0".parse().unwrap()).unwrap();
        assert_eq!(
            next,
            MANIFEST.replace("version = \"0.1.0\"", "version = \"0.2.0\"")
        );
        let next = set_published_format(MANIFEST, 4).unwrap();
        assert_eq!(next, MANIFEST.replace("format = 3", "format = 4"));
    }

    #[test]
    fn says_what_is_missing() {
        assert!(version("[workspace]\nversion = \"1.0.0\"\n", WORKSPACE).is_err());
        assert!(repository(MANIFEST.replace("repository", "homepage").as_str()).is_err());
        assert!(version("[workspace.package]\nversion = 1\n", WORKSPACE).is_err());
        assert!(published_format("[workspace.metadata.archibald]\nformat = \"x\"\n").is_err());
    }
}
