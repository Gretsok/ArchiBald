//! Quelle version installée ouvre quoi, et quelles versions proposer. Rien que du calcul : ni
//! disque, ni réseau.

use crate::release::Release;
use semver::Version;
use std::fmt;

/// Une lignée de versions : même majeure et même mineure, les correctifs n'y changent rien. C'est
/// ce sur quoi un projet se fige.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Line {
    pub major: u64,
    pub minor: u64,
}

impl Line {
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

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Une version de l'application installée, et le format de données qu'elle écrit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: Version,
    pub format: i64,
}

/// Ce que demande le projet à ouvrir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Project {
    pub format: i64,
    pub pin: Option<Line>,
}

/// Tout ce qui décide de la version, du plus fort au plus faible.
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// `+0.3.2` en premier argument, ou `ARCHIBALD_VERSION`.
    pub explicit: Option<Version>,
    pub project: Option<Project>,
    /// Version par défaut choisie par l'utilisateur.
    pub default: Option<Version>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Use(Version),
    /// Aucune version installée ne convient : voilà ce qu'il faudrait installer.
    Missing(Need),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    Exact(Version),
    /// N'importe quel correctif de cette lignée (projet figé).
    Line(Line),
    /// Une version qui écrit au moins ce format (projet plus récent que tout ce qui est installé).
    Format(i64),
    /// Rien n'est installé.
    Any,
}

/// Choisit la version installée qui démarre.
///
/// Un projet figé prend le dernier correctif installé de sa lignée. Un projet libre prend la
/// version par défaut si elle sait l'ouvrir : si elle écrit un format plus récent, l'application
/// demandera avant de le mettre à jour. Les préversions ne sont choisies que si on les nomme
/// (explicitement ou comme version par défaut).
pub fn choose(installed: &[Installed], request: &Request) -> Choice {
    let has = |v: &Version| installed.iter().any(|i| &i.version == v);
    if let Some(v) = &request.explicit {
        return match has(v) {
            true => Choice::Use(v.clone()),
            false => Choice::Missing(Need::Exact(v.clone())),
        };
    }
    let newest_stable = |keep: &dyn Fn(&Installed) -> bool| {
        installed
            .iter()
            .filter(|i| i.version.pre.is_empty() && keep(i))
            .map(|i| &i.version)
            .max()
            .cloned()
    };
    let default = request
        .default
        .as_ref()
        .and_then(|d| installed.iter().find(|i| &i.version == d));
    match request.project {
        Some(Project {
            pin: Some(line), ..
        }) => newest_stable(&|i| line.contains(&i.version))
            .map_or(Choice::Missing(Need::Line(line)), Choice::Use),
        Some(Project { format, pin: None }) => {
            if let Some(d) = default.filter(|d| d.format >= format) {
                return Choice::Use(d.version.clone());
            }
            newest_stable(&|i| i.format >= format)
                .map_or(Choice::Missing(Need::Format(format)), Choice::Use)
        }
        None => {
            if let Some(d) = default {
                return Choice::Use(d.version.clone());
            }
            newest_stable(&|_| true)
                .or_else(|| installed.iter().map(|i| &i.version).max().cloned())
                .map_or(Choice::Missing(Need::Any), Choice::Use)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OfferKind {
    /// Correctif d'une lignée installée : toujours sûr, proposé même sur un projet figé.
    Patch,
    /// Nouvelle mineure de la même majeure : proposée seulement hors projet figé.
    Minor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub kind: OfferKind,
    pub release: Release,
}

/// Versions à proposer d'elles-mêmes, pour une famille (application ou lanceur) : le dernier
/// correctif de chaque lignée installée, et, si `pinned` est faux, la dernière mineure de la
/// majeure la plus récente installée. Jamais de majeure ni de préversion : on va les chercher
/// dans les réglages ou sur GitHub.
pub fn offers(installed: &[Version], available: &[Release], pinned: bool) -> Vec<Offer> {
    let stable: Vec<&Release> = available.iter().filter(|r| r.is_stable()).collect();
    let mut lines: Vec<Line> = installed
        .iter()
        .filter(|v| v.pre.is_empty())
        .map(Line::of)
        .collect();
    lines.sort();
    lines.dedup();
    let mut out = Vec::new();
    for line in &lines {
        let have = installed.iter().filter(|v| line.contains(v)).max();
        let best = stable
            .iter()
            .filter(|r| line.contains(&r.version))
            .max_by(|a, b| a.version.cmp(&b.version));
        if let (Some(have), Some(best)) = (have, best)
            && best.version > *have
        {
            out.push(Offer {
                kind: OfferKind::Patch,
                release: (*best).clone(),
            });
        }
    }
    let newest = installed.iter().filter(|v| v.pre.is_empty()).max();
    if !pinned && let Some(newest) = newest {
        let installed_lines = |r: &&&Release| !lines.contains(&Line::of(&r.version));
        let minor = stable
            .iter()
            .filter(|r| r.version.major == newest.major && r.version.minor > newest.minor)
            .filter(installed_lines)
            .max_by(|a, b| a.version.cmp(&b.version));
        if let Some(minor) = minor {
            out.push(Offer {
                kind: OfferKind::Minor,
                release: (*minor).clone(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::Family;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn inst(s: &str, format: i64) -> Installed {
        Installed {
            version: v(s),
            format,
        }
    }

    fn line(major: u64, minor: u64) -> Line {
        Line { major, minor }
    }

    fn release(s: &str) -> Release {
        Release {
            family: Family::App,
            version: v(s),
            prerelease: !v(s).pre.is_empty(),
            notes: String::new(),
            page: String::new(),
            assets: Vec::new(),
        }
    }

    fn setup() -> Vec<Installed> {
        vec![
            inst("0.3.1", 4),
            inst("0.3.2", 4),
            inst("0.5.0", 6),
            inst("0.6.0-beta.1", 7),
        ]
    }

    #[test]
    fn explicit_wins_even_over_a_pin() {
        let r = Request {
            explicit: Some(v("0.3.1")),
            project: Some(Project {
                format: 6,
                pin: Some(line(0, 5)),
            }),
            default: Some(v("0.5.0")),
        };
        assert_eq!(choose(&setup(), &r), Choice::Use(v("0.3.1")));
        let r = Request {
            explicit: Some(v("0.4.0")),
            ..Request::default()
        };
        assert_eq!(
            choose(&setup(), &r),
            Choice::Missing(Need::Exact(v("0.4.0")))
        );
    }

    #[test]
    fn a_pinned_project_takes_the_newest_patch_of_its_line() {
        let pinned = |l| Request {
            project: Some(Project {
                format: 4,
                pin: Some(l),
            }),
            default: Some(v("0.5.0")),
            ..Request::default()
        };
        assert_eq!(
            choose(&setup(), &pinned(line(0, 3))),
            Choice::Use(v("0.3.2"))
        );
        assert_eq!(
            choose(&setup(), &pinned(line(0, 4))),
            Choice::Missing(Need::Line(line(0, 4)))
        );
    }

    #[test]
    fn a_free_project_takes_the_default_when_it_can_open_it() {
        let free = |format, default: &str| Request {
            project: Some(Project { format, pin: None }),
            default: Some(v(default)),
            ..Request::default()
        };
        // Format plus ancien : la version par défaut ouvrira et proposera la mise à jour.
        assert_eq!(choose(&setup(), &free(4, "0.5.0")), Choice::Use(v("0.5.0")));
        // La version par défaut est trop ancienne : la plus récente qui sait l'ouvrir.
        assert_eq!(choose(&setup(), &free(6, "0.3.2")), Choice::Use(v("0.5.0")));
        // Seule une préversion saurait : jamais choisie d'elle-même.
        assert_eq!(
            choose(&setup(), &free(7, "0.3.2")),
            Choice::Missing(Need::Format(7))
        );
        // …sauf si l'utilisateur en a fait sa version par défaut.
        assert_eq!(
            choose(&setup(), &free(7, "0.6.0-beta.1")),
            Choice::Use(v("0.6.0-beta.1"))
        );
    }

    #[test]
    fn without_a_project_the_default_or_the_newest_stable() {
        let r = Request {
            default: Some(v("0.3.1")),
            ..Request::default()
        };
        assert_eq!(choose(&setup(), &r), Choice::Use(v("0.3.1")));
        // Version par défaut désinstallée depuis.
        let r = Request {
            default: Some(v("0.2.0")),
            ..Request::default()
        };
        assert_eq!(choose(&setup(), &r), Choice::Use(v("0.5.0")));
        assert_eq!(choose(&[], &Request::default()), Choice::Missing(Need::Any));
        let only_beta = [inst("1.0.0-rc.1", 9)];
        assert_eq!(
            choose(&only_beta, &Request::default()),
            Choice::Use(v("1.0.0-rc.1"))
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
            offers(&installed, &available, pinned)
                .into_iter()
                .map(|o| (o.kind, o.release.version.to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown(false),
            [
                (OfferKind::Patch, "0.3.3".to_owned()),
                (OfferKind::Patch, "0.5.1".to_owned()),
                (OfferKind::Minor, "0.7.0".to_owned()),
            ]
        );
        assert_eq!(
            shown(true),
            [
                (OfferKind::Patch, "0.3.3".to_owned()),
                (OfferKind::Patch, "0.5.1".to_owned()),
            ]
        );
        // À jour : rien à proposer.
        assert!(offers(&[v("1.0.0")], &available, false).is_empty());
    }
}
