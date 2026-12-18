//! Lecture et écriture de `[workspace.package]` dans le `Cargo.toml` racine, ligne à ligne : le
//! reste du fichier (commentaires, ordre) ne bouge pas.

use crate::semver::Version;

const SECTION: &str = "[workspace.package]";

/// La valeur texte de `key` dans `[workspace.package]`, et l'index de sa ligne.
fn find(manifest: &str, key: &str) -> Result<(usize, String), String> {
    let mut inside = false;
    for (index, line) in manifest.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == SECTION;
            continue;
        }
        if !inside {
            continue;
        }
        let Some((name, value)) = trimmed.split_once('=') else {
            continue;
        };
        if name.trim() != key {
            continue;
        }
        let value = value.trim();
        let text = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .ok_or_else(|| format!("{SECTION} {key} : chaîne attendue, trouvé {value}"))?;
        return Ok((index, text.to_owned()));
    }
    Err(format!("{key} introuvable dans {SECTION}"))
}

pub fn version(manifest: &str) -> Result<Version, String> {
    find(manifest, "version")?.1.parse()
}

pub fn repository(manifest: &str) -> Result<String, String> {
    Ok(find(manifest, "repository")?
        .1
        .trim_end_matches('/')
        .to_owned())
}

pub fn set_version(manifest: &str, version: &Version) -> Result<String, String> {
    let (at, _) = find(manifest, "version")?;
    let mut out: Vec<String> = manifest.lines().map(str::to_owned).collect();
    out[at] = format!("version = \"{version}\"");
    let mut text = out.join("\n");
    if manifest.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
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

[workspace.dependencies]
version = "not this one"
"#;

    #[test]
    fn reads_the_workspace_fields() {
        assert_eq!(version(MANIFEST).unwrap().to_string(), "0.1.0");
        assert_eq!(
            repository(MANIFEST).unwrap(),
            "https://github.com/owner/repo"
        );
    }

    #[test]
    fn changes_only_the_version_line() {
        let next = set_version(MANIFEST, &"0.2.0".parse().unwrap()).unwrap();
        assert_eq!(
            next,
            MANIFEST.replace("version = \"0.1.0\"", "version = \"0.2.0\"")
        );
        assert_eq!(version(&next).unwrap().to_string(), "0.2.0");
    }

    #[test]
    fn says_what_is_missing() {
        assert!(version("[workspace]\nversion = \"1.0.0\"\n").is_err());
        assert!(repository(MANIFEST.replace("repository", "homepage").as_str()).is_err());
        assert!(version("[workspace.package]\nversion = 1\n").is_err());
    }
}
