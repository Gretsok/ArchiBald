//! Mise en place de la signature des versions : crée la paire de clés, confie la clé privée à
//! GitHub et la clé publique au dépôt. À lancer par le mainteneur, sur sa machine : la clé privée
//! n'a rien à faire ailleurs. Voir CONTRIBUTING.md, « Signature des versions ».

use base64::{Engine, prelude::BASE64_STANDARD};
use ed25519_dalek::SigningKey;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub const PUBLIC_KEY: &str = "crates/archibald-versions/release-key.pem";
const ENVIRONMENT: &str = "publication";
const SECRET: &str = "RELEASE_SIGNING_KEY";

/// En-têtes DER fixes d'une clé Ed25519 (RFC 8410) : privée (PKCS#8), puis publique.
const PRIVATE_HEADER: [u8; 16] = [48, 46, 2, 1, 0, 48, 5, 6, 3, 43, 101, 112, 4, 34, 4, 32];
const PUBLIC_HEADER: [u8; 12] = [48, 42, 48, 5, 6, 3, 43, 101, 112, 3, 33, 0];

fn pem(label: &str, header: &[u8], key: &[u8; 32]) -> String {
    let body = BASE64_STANDARD.encode([header, key].concat());
    format!("-----BEGIN {label}-----\n{body}\n-----END {label}-----\n")
}

/// Clé privée et clé publique, en PEM.
fn key_pair(seed: &[u8; 32]) -> (String, String) {
    let public = SigningKey::from_bytes(seed).verifying_key().to_bytes();
    (
        pem("PRIVATE KEY", &PRIVATE_HEADER, seed),
        pem("PUBLIC KEY", &PUBLIC_HEADER, &public),
    )
}

/// Appelle GitHub par `gh` ; `input` passe par l'entrée standard, jamais en argument (visible des
/// autres programmes).
fn gh(args: &[&str], input: &str) -> Result<String, String> {
    let failed = |e: std::io::Error| format!("gh (https://cli.github.com) : {e}");
    let mut child = Command::new("gh")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input.as_bytes()).map_err(failed)?;
    }
    let output = child.wait_with_output().map_err(failed)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        let reason = String::from_utf8_lossy(&output.stderr);
        Err(format!("gh {} : {}", args.join(" "), reason.trim()))
    }
}

/// L'environnement qui garde le secret, lisible depuis `main` seulement. S'il existe déjà, ses
/// réglages ne sont pas touchés : ils doivent convenir.
fn prepare_environment(slug: &str) -> Result<(), String> {
    let path = format!("repos/{slug}/environments/{ENVIRONMENT}");
    let policy = ".deployment_branch_policy.custom_branch_policies == true";
    match gh(&["api", &path, "--jq", policy], "") {
        Ok(custom) if custom == "true" => {}
        Ok(_) => {
            return Err(format!(
                "l'environnement « {ENVIRONMENT} » existe sans être limité à la branche main : \
                 le limiter dans Settings › Environments, puis recommencer"
            ));
        }
        Err(e) if e.contains("404") => {
            let body = r#"{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}"#;
            gh(&["api", "-X", "PUT", &path, "--input", "-"], body)?;
        }
        Err(e) => return Err(e),
    }
    let policies = format!("{path}/deployment-branch-policies");
    match gh(&["api", &policies, "--jq", ".branch_policies[].name"], "")?.as_str() {
        "main" => Ok(()),
        "" => gh(&["api", "-X", "POST", &policies, "-f", "name=main"], "").map(drop),
        other => Err(format!(
            "l'environnement « {ENVIRONMENT} » accepte d'autres branches que main : {other}"
        )),
    }
}

/// Écrit la clé privée dans un fichier neuf, lisible de son seul propriétaire sous Unix.
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|e| format!("{} : {e}", path.display()))
}

/// Le chemin complet de la sauvegarde, refusé s'il est dans le dépôt : un `git add` l'y publierait.
fn backup_path(root: &Path, backup: &str) -> Result<PathBuf, String> {
    let path = std::path::absolute(backup).map_err(|e| format!("{backup} : {e}"))?;
    let parent = path.parent().ok_or("chemin de sauvegarde invalide")?;
    let name = path.file_name().ok_or("chemin de sauvegarde invalide")?;
    let canonical = |p: &Path| fs::canonicalize(p).map_err(|e| format!("{} : {e}", p.display()));
    let parent = canonical(parent)?;
    if parent.starts_with(canonical(root)?) {
        return Err("la clé privée ne doit pas être gardée dans le dépôt".into());
    }
    Ok(parent.join(name))
}

pub fn set_up(root: &Path, repository: &str, backup: &str) -> Result<(), String> {
    let slug = repository.trim_start_matches("https://github.com/");
    let public_file = root.join(PUBLIC_KEY);
    let current = crate::read_file(&public_file)?;
    if current.contains("-----BEGIN") {
        return Err(format!(
            "{PUBLIC_KEY} contient déjà une clé : en changer obligerait les utilisateurs à \
             retélécharger le lanceur"
        ));
    }
    let backup = backup_path(root, backup)?;
    prepare_environment(slug)?;

    let mut seed = [0; 32];
    getrandom::fill(&mut seed).map_err(|e| e.to_string())?;
    let (private, public) = key_pair(&seed);
    write_private(&backup, &private)?;
    let secret = [
        "secret",
        "set",
        SECRET,
        "--env",
        ENVIRONMENT,
        "--repo",
        slug,
    ];
    if let Err(e) = gh(&secret, &private) {
        // Cette clé ne servira pas : on pourra recommencer avec le même fichier.
        let _ = fs::remove_file(&backup);
        return Err(e);
    }
    crate::write_file(&public_file, &format!("{}\n{public}", current.trim_end()))?;
    println!(
        "Signature en place.\n\
         - Clé privée confiée à GitHub (environnement « {ENVIRONMENT} », branche main seulement).\n\
         - Sauvegarde : {}. À ranger dans un gestionnaire de mots de passe, puis à effacer.\n\
         - Clé publique ajoutée à {PUBLIC_KEY} : à commiter.",
        backup.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paire d'essai faite par `openssl genpkey -algorithm ed25519`.
    #[test]
    fn keys_have_the_format_of_openssl() {
        // Sans ses en-têtes PEM : les détecteurs de secrets y verraient une vraie clé.
        let body = "MC4CAQAwBQYDK2VwBCIEIOGMsy/tgwh7BIeoCTSAN7J8O6FBZ828PYQDEGi6cBwj";
        let public = include_str!("../tests/openssl-public.pem");
        let der = BASE64_STANDARD.decode(body).unwrap();
        let seed = der[16..].try_into().unwrap();
        let private = format!(
            "-----BEGIN {0}-----\n{body}\n-----END {0}-----\n",
            "PRIVATE KEY"
        );
        assert_eq!(key_pair(&seed), (private, public.to_owned()));
    }

    #[test]
    fn the_private_key_stays_out_of_the_repository() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let inside = root.join("xtask").join("cle").display().to_string();
        assert!(backup_path(root, &inside).is_err());
        let outside = std::env::temp_dir().join("cle").display().to_string();
        assert!(backup_path(root, &outside).is_ok());
    }
}
