//! `cargo xtask` : les outils du dépôt pour publier une version.
//!
//! Le numéro de version vit dans `[workspace.package]` du `Cargo.toml` racine ; les changements
//! s'écrivent au fil de l'eau dans `CHANGELOG.md` (anglais) et `CHANGELOG.fr.md` (français), sous
//! « Unreleased » / « Non publié ». Voir CONTRIBUTING.md.

mod calendar;
mod changelog;
mod manifest;
mod release;
mod semver;

use changelog::{Changelog, ENGLISH, FRENCH, Flavor};
use semver::{Part, Version};
use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

const USAGE: &str = "\
cargo xtask <commande>

  version                       Affiche la version du workspace.
  check [--release] [--after <tag>]
                                Contrôle les deux journaux et leur accord avec la version.
                                --release : la version a ses notes dans les deux langues.
                                --after v1.2.3 : la version suit ce tag (« none » : aucun tag).
  notes [<version>]             Écrit les notes de la version (par défaut : la version courante).
  bump <patch|minor|major|X.Y.Z>
                                Fait des changements en attente une nouvelle version : numéro,
                                journaux datés du jour, Cargo.lock.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["version"] => show_version(),
        ["check", options @ ..] => check(options),
        ["notes"] => notes(None),
        ["notes", version] => notes(Some(version)),
        ["bump", target] => bump(target),
        ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            Ok(())
        }
        _ => Err(format!("commande inconnue\n\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("erreur : {error}");
            ExitCode::FAILURE
        }
    }
}

/// Le dépôt tel qu'il est sur le disque.
struct Repo {
    root: PathBuf,
    manifest: String,
    english: Changelog,
    french: Changelog,
}

const ENGLISH_FILE: &str = "CHANGELOG.md";
const FRENCH_FILE: &str = "CHANGELOG.fr.md";

impl Repo {
    fn load() -> Result<Self, String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("dossier du dépôt introuvable")?
            .to_path_buf();
        let manifest = read(&root.join("Cargo.toml"))?;
        let english = load_changelog(&root, ENGLISH_FILE, ENGLISH)?;
        let french = load_changelog(&root, FRENCH_FILE, FRENCH)?;
        Ok(Repo {
            root,
            manifest,
            english,
            french,
        })
    }

    fn version(&self) -> Result<Version, String> {
        manifest::version(&self.manifest)
    }

    /// Ce que tout le dépôt doit respecter, à tout moment.
    fn check(&self) -> Result<Version, String> {
        let version = self.version()?;
        if self.english.versions() != self.french.versions() {
            return Err(format!(
                "{ENGLISH_FILE} et {FRENCH_FILE} ne listent pas les mêmes versions"
            ));
        }
        for v in self.english.versions() {
            self.english
                .notes(v)
                .map_err(|e| format!("{ENGLISH_FILE} : {e}"))?;
            self.french
                .notes(v)
                .map_err(|e| format!("{FRENCH_FILE} : {e}"))?;
        }
        if let Some(latest) = self.english.latest()
            && *latest != version
        {
            return Err(format!(
                "Cargo.toml annonce {version}, les journaux s'arrêtent à {latest} : \
                 passer par `cargo xtask bump`"
            ));
        }
        Ok(version)
    }
}

fn load_changelog(root: &Path, file: &str, flavor: Flavor) -> Result<Changelog, String> {
    Changelog::parse(&read(&root.join(file))?, flavor).map_err(|e| format!("{file} : {e}"))
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{} : {e}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{} : {e}", path.display()))
}

fn show_version() -> Result<(), String> {
    println!("{}", Repo::load()?.version()?);
    Ok(())
}

fn check(options: &[&str]) -> Result<(), String> {
    let repo = Repo::load()?;
    let version = repo.check()?;
    let mut release = false;
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match *option {
            "--release" => release = true,
            "--after" => {
                let tag = options.next().ok_or("--after attend un tag")?;
                if *tag == "none" {
                    continue;
                }
                let previous: Version = tag.strip_prefix('v').unwrap_or(tag).parse()?;
                if version <= previous {
                    return Err(format!(
                        "la version {version} doit suivre la dernière publiée, {previous} : \
                         passer par `cargo xtask bump`"
                    ));
                }
            }
            other => return Err(format!("option inconnue : {other}")),
        }
    }
    if release && repo.english.latest() != Some(&version) {
        return Err(format!(
            "la version {version} n'a pas de notes : passer par `cargo xtask bump`"
        ));
    }
    println!("journaux en ordre, version {version}");
    Ok(())
}

fn notes(version: Option<&str>) -> Result<(), String> {
    let repo = Repo::load()?;
    let version = match version {
        Some(text) => text.strip_prefix('v').unwrap_or(text).parse()?,
        None => repo.version()?,
    };
    let english = repo
        .english
        .notes(&version)
        .map_err(|e| format!("{ENGLISH_FILE} : {e}"))?;
    let french = repo
        .french
        .notes(&version)
        .map_err(|e| format!("{FRENCH_FILE} : {e}"))?;
    let repository = manifest::repository(&repo.manifest)?;
    print!("{}", release::notes(&version, english, french, &repository));
    Ok(())
}

fn bump(target: &str) -> Result<(), String> {
    let mut repo = Repo::load()?;
    let current = repo.check()?;
    let next = match target {
        "patch" => current.bump(Part::Patch),
        "minor" => current.bump(Part::Minor),
        "major" => current.bump(Part::Major),
        text => text.strip_prefix('v').unwrap_or(text).parse()?,
    };
    if next <= current && repo.english.latest().is_some() {
        return Err(format!("{next} ne suit pas la version actuelle, {current}"));
    }
    let date = calendar::today();
    repo.english
        .release(&next, &date)
        .map_err(|e| format!("{ENGLISH_FILE} : {e}"))?;
    repo.french
        .release(&next, &date)
        .map_err(|e| format!("{FRENCH_FILE} : {e}"))?;
    let repository = manifest::repository(&repo.manifest)?;
    let manifest = manifest::set_version(&repo.manifest, &next)?;
    write(&repo.root.join("Cargo.toml"), &manifest)?;
    write(
        &repo.root.join(ENGLISH_FILE),
        &repo.english.render(ENGLISH, &repository),
    )?;
    write(
        &repo.root.join(FRENCH_FILE),
        &repo.french.render(FRENCH, &repository),
    )?;
    // Le Cargo.lock suit, sans réseau : seules les versions des crates du workspace changent.
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let status = Command::new(cargo)
        .args(["update", "--workspace", "--offline", "--quiet"])
        .current_dir(&repo.root)
        .status()
        .map_err(|e| format!("cargo update : {e}"))?;
    if !status.success() {
        return Err("cargo update --workspace a échoué".to_owned());
    }
    println!("{current} → {next} ({date}) : Cargo.toml, Cargo.lock, {ENGLISH_FILE}, {FRENCH_FILE}");
    Ok(())
}
