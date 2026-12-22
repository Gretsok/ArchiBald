//! Quelle version installée ouvre quoi, et quelles versions proposer. Rien que du calcul : ni
//! disque, ni réseau.

use crate::release::Release;
use semver::Version;
use std::collections::BTreeSet;
use std::fmt;

/// Une lignée de versions : même majeure et même mineure, les correctifs n'y changent rien. C'est
/// ce sur quoi un projet se fige.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VersionLine {
    pub major: u64,
    pub minor: u64,
}

impl VersionLine {
    pub fn of(version: &Version) -> Self {
        Self {
            major: version.major,
            minor: version.minor,
        }
    }

    pub fn contains(&self, version: &Version) -> bool {
        Self::of(version) == *self
    }
}

impl fmt::Display for VersionLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Une version de l'application installée, et le format de données qu'elle écrit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledVersion {
    pub version: Version,
    pub format: i64,
}

/// Ce que demande le projet à ouvrir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectRequirement {
    pub format: i64,
    pub pin: Option<VersionLine>,
}

/// Tout ce qui décide de la version, du plus fort au plus faible.
#[derive(Clone, Debug, Default)]
pub struct VersionRequest {
    /// `+0.3.2` en premier argument, ou `ARCHIBALD_VERSION`.
    pub explicit: Option<Version>,
    pub project: Option<ProjectRequirement>,
    /// Version par défaut choisie par l'utilisateur.
    pub default: Option<Version>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionChoice {
    Use(Version),
    /// Aucune version installée ne convient : voilà ce qu'il faudrait installer.
    Missing(WantedVersion),
}

/// Une version qui conviendrait, installée ou non.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WantedVersion {
    Exact(Version),
    /// N'importe quel correctif de cette lignée (projet figé).
    Line(VersionLine),
    /// Une version qui écrit au moins ce format (projet plus récent que tout ce qui est installé).
    Format(i64),
    /// N'importe laquelle : la plus récente convient.
    Any,
}

/// Choisit la version installée qui démarre.
///
/// Un projet figé prend le dernier correctif installé de sa lignée. Un projet libre prend la
/// version par défaut si elle sait l'ouvrir : si elle écrit un format plus récent, l'application
/// demandera avant de le mettre à jour. Les préversions ne sont choisies que si on les nomme
/// (explicitement ou comme version par défaut).
pub fn choose_version(installed: &[InstalledVersion], request: &VersionRequest) -> VersionChoice {
    let find = |v: &Version| installed.iter().find(|i| &i.version == v);
    let newest = |accepts: &dyn Fn(&InstalledVersion) -> bool| {
        installed
            .iter()
            .filter(|i| accepts(i))
            .max_by(|a, b| a.version.cmp(&b.version))
    };
    let newest_stable = |accepts: &dyn Fn(&InstalledVersion) -> bool| {
        newest(&|i| i.version.pre.is_empty() && accepts(i))
    };
    let default = request.default.as_ref().and_then(find);
    let (chosen, wanted) = match (&request.explicit, request.project) {
        (Some(version), _) => (find(version), WantedVersion::Exact(version.clone())),
        (
            None,
            Some(ProjectRequirement {
                pin: Some(line), ..
            }),
        ) => (
            newest_stable(&|i| line.contains(&i.version)),
            WantedVersion::Line(line),
        ),
        (None, Some(ProjectRequirement { format, pin: None })) => (
            default
                .filter(|d| d.format >= format)
                .or_else(|| newest_stable(&|i| i.format >= format)),
            WantedVersion::Format(format),
        ),
        (None, None) => (
            default
                .or_else(|| newest_stable(&|_| true))
                .or_else(|| newest(&|_| true)),
            WantedVersion::Any,
        ),
    };
    match chosen {
        Some(installed) => VersionChoice::Use(installed.version.clone()),
        None => VersionChoice::Missing(wanted),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateKind {
    /// Correctif d'une lignée installée : toujours sûr, proposé même sur un projet figé.
    Patch,
    /// Nouvelle mineure de la même majeure : proposée seulement hors projet figé.
    Minor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposedUpdate {
    pub kind: UpdateKind,
    pub release: Release,
}

/// Versions à proposer d'elles-mêmes, pour une famille (application ou lanceur) : le dernier
/// correctif de chaque lignée installée, et, si `pinned` est faux, la dernière mineure de la
/// majeure la plus récente installée. Jamais de majeure ni de préversion : on va les chercher
/// dans les réglages ou sur GitHub.
pub fn find_updates(
    installed: &[Version],
    available: &[Release],
    pinned: bool,
) -> Vec<ProposedUpdate> {
    let stable: Vec<&Version> = installed.iter().filter(|v| v.pre.is_empty()).collect();
    let lines: BTreeSet<VersionLine> = stable.iter().copied().map(VersionLine::of).collect();
    let mut offers = Vec::new();
    let mut offer = |kind, release: Option<&Release>| {
        offers.extend(
            release
                .cloned()
                .map(|release| ProposedUpdate { kind, release }),
        );
    };
    for line in &lines {
        let newest = installed.iter().filter(|v| line.contains(v)).max();
        let patch = Release::latest_stable(available, |r| line.contains(&r.version));
        offer(
            UpdateKind::Patch,
            patch.filter(|p| Some(&p.version) > newest),
        );
    }
    if !pinned && let Some(newest) = stable.into_iter().max() {
        // Une lignée déjà installée a son propre correctif, proposé ci-dessus.
        let minor = Release::latest_stable(available, |r| {
            r.version.major == newest.major
                && r.version.minor > newest.minor
                && !lines.contains(&VersionLine::of(&r.version))
        });
        offer(UpdateKind::Minor, minor);
    }
    offers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::ReleaseFamily;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn inst(s: &str, format: i64) -> InstalledVersion {
        InstalledVersion {
            version: v(s),
            format,
        }
    }

    fn line(major: u64, minor: u64) -> VersionLine {
        VersionLine { major, minor }
    }

    fn release(s: &str) -> Release {
        Release {
            family: ReleaseFamily::App,
            version: v(s),
            prerelease: !v(s).pre.is_empty(),
            notes: String::new(),
            page: String::new(),
            assets: Vec::new(),
        }
    }

    fn setup() -> Vec<InstalledVersion> {
        vec![
            inst("0.3.1", 4),
            inst("0.3.2", 4),
            inst("0.5.0", 6),
            inst("0.6.0-beta.1", 7),
        ]
    }

    #[test]
    fn explicit_wins_even_over_a_pin() {
        let r = VersionRequest {
            explicit: Some(v("0.3.1")),
            project: Some(ProjectRequirement {
                format: 6,
                pin: Some(line(0, 5)),
            }),
            default: Some(v("0.5.0")),
        };
        assert_eq!(choose_version(&setup(), &r), VersionChoice::Use(v("0.3.1")));
        let r = VersionRequest {
            explicit: Some(v("0.4.0")),
            ..VersionRequest::default()
        };
        assert_eq!(
            choose_version(&setup(), &r),
            VersionChoice::Missing(WantedVersion::Exact(v("0.4.0")))
        );
    }

    #[test]
    fn a_pinned_project_takes_the_newest_patch_of_its_line() {
        let pinned = |l| VersionRequest {
            project: Some(ProjectRequirement {
                format: 4,
                pin: Some(l),
            }),
            default: Some(v("0.5.0")),
            ..VersionRequest::default()
        };
        assert_eq!(
            choose_version(&setup(), &pinned(line(0, 3))),
            VersionChoice::Use(v("0.3.2"))
        );
        assert_eq!(
            choose_version(&setup(), &pinned(line(0, 4))),
            VersionChoice::Missing(WantedVersion::Line(line(0, 4)))
        );
    }

    #[test]
    fn a_free_project_takes_the_default_when_it_can_open_it() {
        let free = |format, default: &str| VersionRequest {
            project: Some(ProjectRequirement { format, pin: None }),
            default: Some(v(default)),
            ..VersionRequest::default()
        };
        // Format plus ancien : la version par défaut ouvrira et proposera la mise à jour.
        assert_eq!(
            choose_version(&setup(), &free(4, "0.5.0")),
            VersionChoice::Use(v("0.5.0"))
        );
        // La version par défaut est trop ancienne : la plus récente qui sait l'ouvrir.
        assert_eq!(
            choose_version(&setup(), &free(6, "0.3.2")),
            VersionChoice::Use(v("0.5.0"))
        );
        // Seule une préversion saurait : jamais choisie d'elle-même.
        assert_eq!(
            choose_version(&setup(), &free(7, "0.3.2")),
            VersionChoice::Missing(WantedVersion::Format(7))
        );
        // …sauf si l'utilisateur en a fait sa version par défaut.
        assert_eq!(
            choose_version(&setup(), &free(7, "0.6.0-beta.1")),
            VersionChoice::Use(v("0.6.0-beta.1"))
        );
    }

    #[test]
    fn without_a_project_the_default_or_the_newest_stable() {
        let r = VersionRequest {
            default: Some(v("0.3.1")),
            ..VersionRequest::default()
        };
        assert_eq!(choose_version(&setup(), &r), VersionChoice::Use(v("0.3.1")));
        // Version par défaut désinstallée depuis.
        let r = VersionRequest {
            default: Some(v("0.2.0")),
            ..VersionRequest::default()
        };
        assert_eq!(choose_version(&setup(), &r), VersionChoice::Use(v("0.5.0")));
        assert_eq!(
            choose_version(&[], &VersionRequest::default()),
            VersionChoice::Missing(WantedVersion::Any)
        );
        let only_beta = [inst("1.0.0-rc.1", 9)];
        assert_eq!(
            choose_version(&only_beta, &VersionRequest::default()),
            VersionChoice::Use(v("1.0.0-rc.1"))
        );
    }

    #[test]
    fn offers_patches_always_and_minors_only_when_free() {
        let installed = [v("0.3.1"), v("0.5.0")];
        let available: Vec<Release> = [
            "0.3.1",
            "0.3.2",
            "0.3.3",
            "0.4.0",
            "0.5.0",
            "0.5.1",
            "0.6.0",
            "0.7.0",
            "0.8.0-beta.1",
            "1.0.0",
        ]
        .into_iter()
        .map(release)
        .collect();
        let shown = |pinned| {
            find_updates(&installed, &available, pinned)
                .into_iter()
                .map(|o| (o.kind, o.release.version.to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown(false),
            [
                (UpdateKind::Patch, "0.3.3".to_owned()),
                (UpdateKind::Patch, "0.5.1".to_owned()),
                (UpdateKind::Minor, "0.7.0".to_owned()),
            ]
        );
        assert_eq!(
            shown(true),
            [
                (UpdateKind::Patch, "0.3.3".to_owned()),
                (UpdateKind::Patch, "0.5.1".to_owned()),
            ]
        );
        // À jour : rien à proposer.
        assert!(find_updates(&[v("1.0.0")], &available, false).is_empty());
    }
}
