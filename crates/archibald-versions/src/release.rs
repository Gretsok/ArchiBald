//! Les versions publiées sur GitHub : deux familles dans le même dépôt, distinguées par le
//! préfixe de leur tag (`v0.3.0` pour l'application, `launcher-v1.2.0` pour le lanceur).

use semver::Version;
use serde::Deserialize;

/// Nom du fichier des sommes SHA-256 joint à chaque version.
pub const CHECKSUMS: &str = "SHA256SUMS";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReleaseFamily {
    App,
    Launcher,
}

impl ReleaseFamily {
    pub fn tag_prefix(self) -> &'static str {
        match self {
            Self::App => "v",
            Self::Launcher => "launcher-v",
        }
    }

    /// Le tag d'une version de cette famille.
    pub fn tag(self, version: &Version) -> String {
        format!("{}{version}", self.tag_prefix())
    }

    /// Famille et version d'un tag ; `None` pour un tag qui n'est d'aucune famille.
    pub fn from_tag(tag: &str) -> Option<(Self, Version)> {
        [Self::Launcher, Self::App].into_iter().find_map(|family| {
            let version = Version::parse(tag.strip_prefix(family.tag_prefix())?).ok()?;
            Some((family, version))
        })
    }

    fn archive_stem(self) -> &'static str {
        match self {
            Self::App => "ArchiBald",
            Self::Launcher => "ArchiBald-Launcher",
        }
    }
}

/// Plateforme d'une archive, telle que la nomme le workflow de publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    WindowsX86_64,
    LinuxX86_64,
    MacosArm64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    TarGz,
}

impl Platform {
    /// Celle de ce binaire, si des archives existent pour elle.
    pub fn current() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("windows", "x86_64") => Some(Self::WindowsX86_64),
            ("linux", "x86_64") => Some(Self::LinuxX86_64),
            ("macos", "aarch64") => Some(Self::MacosArm64),
            _ => None,
        }
    }

    pub fn target(self) -> &'static str {
        match self {
            Self::WindowsX86_64 => "windows-x86_64",
            Self::LinuxX86_64 => "linux-x86_64",
            Self::MacosArm64 => "macos-arm64",
        }
    }

    pub fn archive_kind(self) -> ArchiveKind {
        match self {
            Self::LinuxX86_64 => ArchiveKind::TarGz,
            Self::WindowsX86_64 | Self::MacosArm64 => ArchiveKind::Zip,
        }
    }

    /// Nom de l'archive d'une famille pour cette plateforme.
    pub fn archive_name(self, family: ReleaseFamily) -> String {
        let ext = match self.archive_kind() {
            ArchiveKind::Zip => "zip",
            ArchiveKind::TarGz => "tar.gz",
        };
        format!("{}-{}.{ext}", family.archive_stem(), self.target())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub family: ReleaseFamily,
    pub version: Version,
    /// Marquée « préversion » sur GitHub, ou numéro de préversion (`1.0.0-rc.1`).
    pub prerelease: bool,
    /// Notes de version (Markdown).
    pub notes: String,
    /// Page de la version sur GitHub.
    pub page: String,
    pub assets: Vec<Asset>,
}

impl Release {
    pub fn is_stable(&self) -> bool {
        !self.prerelease && self.version.pre.is_empty()
    }

    /// La plus récente des versions stables que retient `accepts`.
    pub fn latest_stable(releases: &[Self], accepts: impl Fn(&Self) -> bool) -> Option<&Self> {
        releases
            .iter()
            .filter(|r| r.is_stable() && accepts(r))
            .max_by(|a, b| a.version.cmp(&b.version))
    }

    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }

    /// L'archive de cette version pour une plateforme.
    pub fn archive(&self, platform: Platform) -> Option<&Asset> {
        self.asset(&platform.archive_name(self.family))
    }
}

/// Une version telle que l'API GitHub la décrit (seulement ce qui sert).
#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Lit une page de `GET /repos/{dépôt}/releases`. Les brouillons et les tags d'aucune famille
/// sont ignorés ; l'ordre est celui des numéros, du plus récent au plus ancien.
pub fn parse_releases(json: &str) -> Result<Vec<Release>, serde_json::Error> {
    let api: Vec<ApiRelease> = serde_json::from_str(json)?;
    let mut releases: Vec<Release> = api
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let (family, version) = ReleaseFamily::from_tag(&r.tag_name)?;
            Some(Release {
                family,
                prerelease: r.prerelease || !version.pre.is_empty(),
                version,
                notes: r.body.unwrap_or_default(),
                page: r.html_url,
                assets: r
                    .assets
                    .into_iter()
                    .map(|a| Asset {
                        name: a.name,
                        url: a.browser_download_url,
                        size: a.size,
                    })
                    .collect(),
            })
        })
        .collect();
    releases.sort_by(|a, b| b.version.cmp(&a.version));
    Ok(releases)
}

/// Somme SHA-256 attendue pour `name`, lue dans un fichier au format de `sha256sum`
/// (`<hex>  <nom>`, ou `<hex> *<nom>` en mode binaire).
pub fn expected_sha256(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hex, file) = line.split_once(' ')?;
        let file = file.trim_start_matches(' ').trim_start_matches('*');
        let valid = hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit());
        (valid && file == name).then(|| hex.to_ascii_lowercase())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const API: &str = r#"[
      {"tag_name": "launcher-v1.0.0", "body": "lanceur", "draft": false, "prerelease": false,
       "html_url": "https://github.com/o/r/releases/tag/launcher-v1.0.0",
       "assets": [{"name": "ArchiBald-Launcher-windows-x86_64.zip",
                   "browser_download_url": "https://e/l.zip", "size": 10}]},
      {"tag_name": "v0.2.0", "body": null, "draft": false, "prerelease": false,
       "html_url": "https://github.com/o/r/releases/tag/v0.2.0",
       "assets": [{"name": "ArchiBald-linux-x86_64.tar.gz",
                   "browser_download_url": "https://e/a.tgz", "size": 20},
                  {"name": "SHA256SUMS", "browser_download_url": "https://e/s", "size": 1}]},
      {"tag_name": "v0.3.0-beta.1", "draft": false, "prerelease": true, "assets": []},
      {"tag_name": "v9.0.0", "draft": true, "prerelease": false, "assets": []},
      {"tag_name": "nightly", "draft": false, "prerelease": false, "assets": []},
      {"tag_name": "v0.1.0", "draft": false, "prerelease": false, "assets": [], "extra": 1}
    ]"#;

    #[test]
    fn tags_tell_the_family() {
        let v = |s| Version::parse(s).unwrap();
        assert_eq!(
            ReleaseFamily::from_tag("v0.3.0"),
            Some((ReleaseFamily::App, v("0.3.0")))
        );
        assert_eq!(
            ReleaseFamily::from_tag("launcher-v1.2.0"),
            Some((ReleaseFamily::Launcher, v("1.2.0")))
        );
        assert_eq!(ReleaseFamily::from_tag("v0.3"), None);
        assert_eq!(ReleaseFamily::from_tag("version-1"), None);
        assert_eq!(ReleaseFamily::Launcher.tag(&v("1.2.0")), "launcher-v1.2.0");
    }

    #[test]
    fn parses_both_families_without_drafts_or_strangers() {
        let releases = parse_releases(API).unwrap();
        let shown: Vec<(ReleaseFamily, String, bool)> = releases
            .iter()
            .map(|r| (r.family, r.version.to_string(), r.is_stable()))
            .collect();
        assert_eq!(
            shown,
            [
                (ReleaseFamily::Launcher, "1.0.0".to_owned(), true),
                (ReleaseFamily::App, "0.3.0-beta.1".to_owned(), false),
                (ReleaseFamily::App, "0.2.0".to_owned(), true),
                (ReleaseFamily::App, "0.1.0".to_owned(), true),
            ]
        );
        let app = &releases[2];
        assert_eq!(
            app.archive(Platform::LinuxX86_64).map(|a| a.url.as_str()),
            Some("https://e/a.tgz")
        );
        assert!(app.archive(Platform::WindowsX86_64).is_none());
        assert!(app.asset(CHECKSUMS).is_some());
        assert_eq!(releases[0].notes, "lanceur");
    }

    #[test]
    fn asset_names_match_the_publication_workflow() {
        assert_eq!(
            Platform::WindowsX86_64.archive_name(ReleaseFamily::App),
            "ArchiBald-windows-x86_64.zip"
        );
        assert_eq!(
            Platform::LinuxX86_64.archive_name(ReleaseFamily::Launcher),
            "ArchiBald-Launcher-linux-x86_64.tar.gz"
        );
        assert_eq!(
            Platform::MacosArm64.archive_name(ReleaseFamily::App),
            "ArchiBald-macos-arm64.zip"
        );
    }

    #[test]
    fn reads_sha256sum_files() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let sums = format!(
            "{a}  ArchiBald-linux-x86_64.tar.gz\n{b} *ArchiBald-windows-x86_64.zip\nbad  x\n"
        );
        assert_eq!(
            expected_sha256(&sums, "ArchiBald-linux-x86_64.tar.gz"),
            Some(a)
        );
        assert_eq!(
            expected_sha256(&sums, "ArchiBald-windows-x86_64.zip"),
            Some("b".repeat(64))
        );
        assert_eq!(expected_sha256(&sums, "x"), None);
        assert_eq!(expected_sha256(&sums, "absent"), None);
    }
}
