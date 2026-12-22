//! `cargo xtask` : les outils du dépôt pour publier une version.
//!
//! Deux paquets sont publiés depuis ce dépôt, chacun avec son numéro, ses journaux et ses tags
//! (voir `docs/lanceur-et-versions.md`) :
//!
//! - l'application : numéro dans `[workspace.package]` du `Cargo.toml` racine, journaux
//!   `CHANGELOG.md` et `CHANGELOG.fr.md`, tags `v1.2.3` ;
//! - le lanceur : numéro dans `crates/archibald-launcher/Cargo.toml`, journaux à côté, tags
//!   `launcher-v1.2.3`.
//!
//! Les changements s'écrivent au fil de l'eau sous « Unreleased » / « Non publié ». Voir
//! CONTRIBUTING.md.

mod calendar;
mod changelog;
mod manifest;
mod release;
mod semver;
mod signing;

use changelog::{Changelog, ENGLISH, FRENCH, Language};
use semver::{Version, VersionPart};
use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

/// Les langues des journaux, dans l'ordre de [`Package::changelogs`].
const LANGUAGES: [Language; 2] = [ENGLISH, FRENCH];

const USAGE: &str = "\
cargo xtask <commande>

Chaque commande vise l'application, ou le lanceur si elle commence par « launcher ».

  version [launcher]            Affiche la version.
  check [launcher] [--release] [--after <tag>]
                                Contrôle les journaux et leur accord avec la version (sans
                                « launcher » : ceux des deux paquets).
                                --release : la version a ses notes dans les deux langues, et,
                                pour l'application, le format des données publié est à jour.
                                --after <tag> : la version suit ce tag (« none » : aucun tag).
  notes [launcher] [<version>]  Écrit les notes de la version (par défaut : la version courante).
  bump [launcher] <patch|minor|major|X.Y.Z>
                                Fait des changements en attente une nouvelle version : numéro,
                                journaux datés du jour, Cargo.lock. Refuse un correctif de
                                l'application qui changerait le format des données.
  manifest                      Écrit le version.toml de l'application, joint à ses archives.
  signing-key <sauvegarde>      Met en place la signature des versions, une seule fois : crée la
                                clé, la confie à GitHub (par `gh`), en garde une copie dans le
                                fichier <sauvegarde>, hors du dépôt.
";

/// Ce qu'on publie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Package {
    App,
    Launcher,
}

impl Package {
    fn manifest(self) -> &'static str {
        match self {
            Self::App => "Cargo.toml",
            Self::Launcher => "crates/archibald-launcher/Cargo.toml",
        }
    }

    /// Section du `Cargo.toml` qui porte le numéro.
    fn section(self) -> &'static str {
        match self {
            Self::App => "[workspace.package]",
            Self::Launcher => "[package]",
        }
    }

    fn changelogs(self) -> [&'static str; 2] {
        match self {
            Self::App => ["CHANGELOG.md", "CHANGELOG.fr.md"],
            Self::Launcher => [
                "crates/archibald-launcher/CHANGELOG.md",
                "crates/archibald-launcher/CHANGELOG.fr.md",
            ],
        }
    }

    fn tag_prefix(self) -> &'static str {
        match self {
            Self::App => "v",
            Self::Launcher => "launcher-v",
        }
    }

    /// Un numéro, avec ou sans le préfixe des tags du paquet.
    fn parse_version(self, text: &str) -> Result<Version, String> {
        text.strip_prefix(self.tag_prefix()).unwrap_or(text).parse()
    }
}

/// Sépare un « launcher » ou « app » de tête des autres arguments.
fn split_package<'a>(args: &'a [&'a str]) -> (Package, &'a [&'a str]) {
    match args {
        ["launcher", rest @ ..] => (Package::Launcher, rest),
        ["app", rest @ ..] => (Package::App, rest),
        rest => (Package::App, rest),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["version", rest @ ..] => match split_package(rest) {
            (package, []) => print_version(package),
            _ => Err(format!("argument inattendu\n\n{USAGE}")),
        },
        ["check", rest @ ..] => check_changelogs(rest),
        ["notes", rest @ ..] => match split_package(rest) {
            (package, []) => print_notes(package, None),
            (package, [version]) => print_notes(package, Some(version)),
            _ => Err(format!("argument inattendu\n\n{USAGE}")),
        },
        ["bump", rest @ ..] => match split_package(rest) {
            (package, [target]) => bump_version(package, target),
            _ => Err(format!("bump attend une cible\n\n{USAGE}")),
        },
        ["manifest"] => print_manifest(),
        ["signing-key", backup] => set_up_signing(backup),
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

/// Un paquet tel qu'il est sur le disque.
struct PackageFiles {
    package: Package,
    root: PathBuf,
    /// Le `Cargo.toml` racine (dépôt, métadonnées de publication).
    workspace: String,
    /// Le `Cargo.toml` qui porte le numéro du paquet.
    manifest: String,
    /// Un par langue, dans l'ordre de [`LANGUAGES`].
    changelogs: [Changelog; 2],
}

impl PackageFiles {
    fn load(package: Package) -> Result<Self, String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("dossier du dépôt introuvable")?
            .to_path_buf();
        let workspace = read_file(&root.join("Cargo.toml"))?;
        let manifest = read_file(&root.join(package.manifest()))?;
        let [english, french] = package.changelogs();
        let changelogs = [
            load_changelog(&root, english, ENGLISH)?,
            load_changelog(&root, french, FRENCH)?,
        ];
        Ok(PackageFiles {
            package,
            root,
            workspace,
            manifest,
            changelogs,
        })
    }

    fn version(&self) -> Result<Version, String> {
        manifest::version(&self.manifest, self.package.section())
    }

    /// La dernière version publiée ; la même dans les deux journaux ([`Self::check`]).
    fn latest(&self) -> Option<&Version> {
        self.changelogs[0].latest()
    }

    /// Les notes d'une version, en anglais puis en français.
    fn notes(&self, version: &Version) -> Result<[&str; 2], String> {
        let [english, french] = &self.changelogs;
        let [english_file, french_file] = self.package.changelogs();
        Ok([
            english.notes(version).map_err(in_file(english_file))?,
            french.notes(version).map_err(in_file(french_file))?,
        ])
    }

    /// Ce que le paquet doit respecter, à tout moment.
    fn check(&self) -> Result<Version, String> {
        let version = self.version()?;
        let [english, french] = &self.changelogs;
        if english.versions() != french.versions() {
            let [english_file, french_file] = self.package.changelogs();
            return Err(format!(
                "{english_file} et {french_file} ne listent pas les mêmes versions"
            ));
        }
        for published in english.versions() {
            self.notes(published)?;
        }
        if let Some(latest) = self.latest()
            && *latest != version
        {
            return Err(format!(
                "{} annonce {version}, les journaux s'arrêtent à {latest} : \
                 passer par `cargo xtask bump`",
                self.package.manifest()
            ));
        }
        Ok(version)
    }
}

/// Situe une erreur dans le journal qui la cause.
fn in_file(file: &str) -> impl Fn(String) -> String {
    move |error| format!("{file} : {error}")
}

fn load_changelog(root: &Path, file: &str, language: Language) -> Result<Changelog, String> {
    Changelog::parse(&read_file(&root.join(file))?, language).map_err(in_file(file))
}

fn read_file(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{} : {e}", path.display()))
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{} : {e}", path.display()))
}

fn print_version(package: Package) -> Result<(), String> {
    println!("{}", PackageFiles::load(package)?.version()?);
    Ok(())
}

/// Un correctif ne change jamais le format des données : c'est ce qui permet de le proposer même
/// sur un projet figé. `published` est le format de la dernière version publiée.
fn ensure_patch_keeps_format(
    current: &Version,
    next: &Version,
    published: i64,
    format: i64,
) -> Result<(), String> {
    let patch = next.major == current.major && next.minor == current.minor;
    if patch && format != published {
        return Err(format!(
            "{next} serait un correctif, mais le format des données est passé de {published} à \
             {format} depuis {current} : un correctif ne change jamais le format, monter la \
             mineure (`cargo xtask bump minor`)"
        ));
    }
    Ok(())
}

fn check_changelogs(args: &[&str]) -> Result<(), String> {
    let (package, options) = split_package(args);
    let explicit = args
        .first()
        .is_some_and(|a| matches!(*a, "app" | "launcher"));
    if !explicit {
        // Sans paquet nommé, les journaux du lanceur sont contrôlés aussi.
        PackageFiles::load(Package::Launcher)?.check()?;
    }
    let files = PackageFiles::load(package)?;
    let version = files.check()?;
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
                let previous = package.parse_version(tag)?;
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
    if release {
        if files.latest() != Some(&version) {
            return Err(format!(
                "la version {version} n'a pas de notes : passer par `cargo xtask bump`"
            ));
        }
        if package == Package::App {
            let published = manifest::published_format(&files.workspace)?;
            if published != archibald_store::FORMAT {
                return Err(format!(
                    "le format des données est {}, mais {} annonce {published} : il a changé \
                     après `cargo xtask bump`, le refaire",
                    archibald_store::FORMAT,
                    manifest::METADATA
                ));
            }
        }
    }
    println!("journaux en ordre, version {version}");
    Ok(())
}

fn print_notes(package: Package, version: Option<&str>) -> Result<(), String> {
    let files = PackageFiles::load(package)?;
    let version = match version {
        Some(text) => package.parse_version(text)?,
        None => files.version()?,
    };
    let [english, french] = files.notes(&version)?;
    let repository = manifest::repository(&files.workspace)?;
    let tag = format!("{}{version}", package.tag_prefix());
    print!(
        "{}",
        release::format_release_page(&tag, english, french, &repository)
    );
    Ok(())
}

fn bump_version(package: Package, target: &str) -> Result<(), String> {
    let mut files = PackageFiles::load(package)?;
    let current = files.check()?;
    let next = match target {
        "patch" => current.next(VersionPart::Patch),
        "minor" => current.next(VersionPart::Minor),
        "major" => current.next(VersionPart::Major),
        text => text.strip_prefix('v').unwrap_or(text).parse()?,
    };
    if next <= current && files.latest().is_some() {
        return Err(format!("{next} ne suit pas la version actuelle, {current}"));
    }
    let mut workspace = files.workspace.clone();
    if package == Package::App {
        let published = manifest::published_format(&workspace)?;
        ensure_patch_keeps_format(&current, &next, published, archibald_store::FORMAT)?;
        workspace = manifest::set_published_format(&workspace, archibald_store::FORMAT)?;
    }
    let date = calendar::today();
    let repository = manifest::repository(&workspace)?;
    let changelog_files = package.changelogs();
    let mut changelogs = Vec::new();
    for ((changelog, file), language) in files
        .changelogs
        .iter_mut()
        .zip(changelog_files)
        .zip(LANGUAGES)
    {
        changelog.release(&next, &date).map_err(in_file(file))?;
        let text = changelog.render(language, &repository, package.tag_prefix());
        changelogs.push((file, text));
    }
    // L'application : le numéro et le format publié sont dans le même fichier, le `Cargo.toml`
    // racine, déjà mis à jour pour le format.
    let base = match package {
        Package::App => &workspace,
        Package::Launcher => &files.manifest,
    };
    let manifest = manifest::set_version(base, package.section(), &next)?;
    write_file(&files.root.join(package.manifest()), &manifest)?;
    // Écrits seulement maintenant : un refus dans un journal n'en laisse aucun à moitié changé.
    for (file, text) in &changelogs {
        write_file(&files.root.join(file), text)?;
    }
    // Le Cargo.lock suit, sans réseau : seules les versions des crates du workspace changent.
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let status = Command::new(cargo)
        .args(["update", "--workspace", "--offline", "--quiet"])
        .current_dir(&files.root)
        .status()
        .map_err(|e| format!("cargo update : {e}"))?;
    if !status.success() {
        return Err("cargo update --workspace a échoué".to_owned());
    }
    println!(
        "{current} → {next} ({date}) : {}, Cargo.lock, {}",
        package.manifest(),
        changelog_files.join(", ")
    );
    Ok(())
}

/// Le manifeste joint à chaque archive de l'application : le lanceur y lit la version, le format
/// des données qu'elle écrit et le lanceur qu'il lui faut.
fn print_manifest() -> Result<(), String> {
    let files = PackageFiles::load(Package::App)?;
    print!(
        "version = \"{}\"\nformat = {}\nmin_launcher = \"{}\"\n",
        files.version()?,
        archibald_store::FORMAT,
        manifest::min_launcher(&files.workspace)?
    );
    Ok(())
}

fn set_up_signing(backup: &str) -> Result<(), String> {
    let repo = PackageFiles::load(Package::App)?;
    let repository = manifest::repository(&repo.workspace)?;
    signing::set_up(&repo.root, &repository, backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        s.parse().unwrap()
    }

    #[test]
    fn a_patch_never_changes_the_data_format() {
        assert!(ensure_patch_keeps_format(&v("0.1.0"), &v("0.1.1"), 3, 3).is_ok());
        let refused = ensure_patch_keeps_format(&v("0.1.0"), &v("0.1.1"), 3, 4).unwrap_err();
        assert!(refused.contains("bump minor"), "{refused}");
        assert!(ensure_patch_keeps_format(&v("0.1.0"), &v("0.2.0"), 3, 4).is_ok());
        assert!(ensure_patch_keeps_format(&v("0.1.3"), &v("1.0.0"), 3, 4).is_ok());
    }

    #[test]
    fn a_leading_word_picks_the_package() {
        assert_eq!(
            split_package(&["launcher", "patch"]),
            (Package::Launcher, &["patch"][..])
        );
        assert_eq!(
            split_package(&["app", "patch"]),
            (Package::App, &["patch"][..])
        );
        assert_eq!(
            split_package(&["--release"]),
            (Package::App, &["--release"][..])
        );
    }

    /// Le dépôt lui-même : le format publié et le lanceur minimal se lisent, et le manifeste
    /// produit se relit comme le lanceur le lira.
    #[test]
    fn the_repository_has_publication_metadata() {
        let files = PackageFiles::load(Package::App).unwrap();
        assert!(manifest::published_format(&files.workspace).unwrap() <= archibald_store::FORMAT);
        manifest::min_launcher(&files.workspace).unwrap();
        PackageFiles::load(Package::Launcher)
            .unwrap()
            .check()
            .unwrap();
    }
}
