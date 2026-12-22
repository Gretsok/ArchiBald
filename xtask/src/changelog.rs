//! Journal des modifications au format « Keep a Changelog », un fichier par langue.
//!
//! Le format est volontairement strict : une section `## [Unreleased]` (ou son équivalent dans la
//! langue du fichier) en tête, puis une section `## [X.Y.Z] - AAAA-MM-JJ` par version, de la plus
//! récente à la plus ancienne. Les liens de comparaison en fin de fichier sont recalculés à chaque
//! écriture : personne n'a à les tenir.

use crate::semver::Version;

/// Langue d'un journal : ce qui y change d'un fichier à l'autre.
#[derive(Clone, Copy, Debug)]
pub struct Language {
    /// Titre de la section des changements pas encore publiés.
    pub unreleased: &'static str,
}

pub const ENGLISH: Language = Language {
    unreleased: "Unreleased",
};

pub const FRENCH: Language = Language {
    unreleased: "Non publié",
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changelog {
    /// Titre et présentation, avant la première section.
    head: String,
    unreleased: String,
    releases: Vec<Release>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub date: String,
    pub body: String,
}

impl Changelog {
    pub fn parse(text: &str, language: Language) -> Result<Self, String> {
        let mut head = Vec::new();
        let mut unreleased: Option<Vec<&str>> = None;
        let mut releases: Vec<(Version, String, Vec<&str>)> = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let at = || format!("ligne {}", index + 1);
            if is_link_reference(line) {
                // Recalculés à l'écriture.
                continue;
            }
            let Some(title) = line.strip_prefix("## ") else {
                match releases.last_mut() {
                    Some((_, _, body)) => body.push(line),
                    None => match unreleased.as_mut() {
                        Some(body) => body.push(line),
                        None => head.push(line),
                    },
                }
                continue;
            };
            let (label, rest) = title
                .strip_prefix('[')
                .and_then(|t| t.split_once(']'))
                .ok_or_else(|| format!("{} : titre de section inattendu « {line} »", at()))?;
            if label == language.unreleased {
                if unreleased.is_some() || !releases.is_empty() {
                    return Err(format!(
                        "{} : la section [{label}] doit venir une seule fois, en tête",
                        at()
                    ));
                }
                unreleased = Some(Vec::new());
                continue;
            }
            let version: Version = label.parse().map_err(|e| format!("{} : {e}", at()))?;
            let date = rest
                .strip_prefix(" - ")
                .filter(|date| is_date(date))
                .ok_or_else(|| format!("{} : attendu « ## [{version}] - AAAA-MM-JJ »", at()))?;
            if unreleased.is_none() {
                return Err(format!(
                    "{} : la section [{}] doit précéder les versions",
                    at(),
                    language.unreleased
                ));
            }
            if let Some((previous, _, _)) = releases.last()
                && *previous <= version
            {
                return Err(format!(
                    "{} : les versions vont de la plus récente à la plus ancienne ({previous} puis {version})",
                    at()
                ));
            }
            releases.push((version, date.to_owned(), Vec::new()));
        }
        let unreleased =
            unreleased.ok_or_else(|| format!("section [{}] introuvable", language.unreleased))?;
        Ok(Changelog {
            head: join_trimmed(&head),
            unreleased: join_trimmed(&unreleased),
            releases: releases
                .into_iter()
                .map(|(version, date, body)| Release {
                    version,
                    date,
                    body: join_trimmed(&body),
                })
                .collect(),
        })
    }

    /// `tag_prefix` : `v` pour l'application, `launcher-v` pour le lanceur.
    pub fn render(&self, language: Language, repository: &str, tag_prefix: &str) -> String {
        let mut out = String::new();
        let mut block = |text: &str| {
            if !text.is_empty() {
                out.push_str(text);
                out.push_str("\n\n");
            }
        };
        block(&self.head);
        block(&format!("## [{}]", language.unreleased));
        block(&self.unreleased);
        for release in &self.releases {
            block(&format!("## [{}] - {}", release.version, release.date));
            block(&release.body);
        }
        let mut links = Vec::new();
        let mut later = language.unreleased.to_owned();
        let mut later_tag = "HEAD".to_owned();
        for release in &self.releases {
            let tag = format!("{tag_prefix}{}", release.version);
            links.push(format!(
                "[{later}]: {repository}/compare/{tag}...{later_tag}"
            ));
            later = release.version.to_string();
            later_tag = tag;
        }
        links.push(match self.releases.last() {
            Some(first) => format!(
                "[{later}]: {repository}/releases/tag/{tag_prefix}{}",
                first.version
            ),
            None => format!("[{later}]: {repository}/commits/HEAD"),
        });
        block(&links.join("\n"));
        out.truncate(out.trim_end().len());
        out.push('\n');
        out
    }

    pub fn versions(&self) -> Vec<&Version> {
        self.releases.iter().map(|r| &r.version).collect()
    }

    pub fn latest(&self) -> Option<&Version> {
        self.releases.first().map(|r| &r.version)
    }

    pub fn has_unreleased_changes(&self) -> bool {
        has_text(&self.unreleased)
    }

    /// Fait des changements en attente la version `version`, datée de `date`.
    pub fn release(&mut self, version: &Version, date: &str) -> Result<(), String> {
        if let Some(latest) = self.latest()
            && latest >= version
        {
            return Err(format!(
                "{version} ne suit pas la dernière version publiée, {latest}"
            ));
        }
        if !self.has_unreleased_changes() {
            return Err("aucun changement en attente à publier".to_owned());
        }
        let body = std::mem::take(&mut self.unreleased);
        self.releases.insert(
            0,
            Release {
                version: version.clone(),
                date: date.to_owned(),
                body,
            },
        );
        Ok(())
    }

    /// Les notes d'une version publiée.
    pub fn notes(&self, version: &Version) -> Result<&str, String> {
        let release = self
            .releases
            .iter()
            .find(|r| &r.version == version)
            .ok_or_else(|| format!("aucune section pour la version {version}"))?;
        if !has_text(&release.body) {
            return Err(format!("la section de la version {version} est vide"));
        }
        Ok(&release.body)
    }
}

/// Du texte en plus des titres : une section qui n'a que `### Added` ne dit rien.
fn has_text(body: &str) -> bool {
    body.lines()
        .map(str::trim)
        .any(|line| !line.is_empty() && !line.starts_with('#'))
}

fn is_link_reference(line: &str) -> bool {
    line.starts_with('[')
        && line
            .split_once("]: ")
            .is_some_and(|(label, _)| !label.contains(']'))
}

fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// Les lignes, sans les lignes vides du début et de la fin.
fn join_trimmed(lines: &[&str]) -> String {
    lines.join("\n").trim_matches('\n').trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = "https://github.com/owner/repo";

    const SAMPLE: &str = "# Changelog

All notable changes.

## [Unreleased]

### Added

- Dark theme.

## [0.2.0] - 2026-12-20

### Fixed

- Crash on start.

## [0.1.0] - 2026-12-18

First release.

[Unreleased]: https://example.com/old
[0.2.0]: https://example.com/old
";

    fn v(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn reads_every_section() {
        let log = Changelog::parse(SAMPLE, ENGLISH).unwrap();
        assert_eq!(log.versions(), [&v("0.2.0"), &v("0.1.0")]);
        assert!(log.has_unreleased_changes());
        assert_eq!(
            log.notes(&v("0.2.0")).unwrap(),
            "### Fixed\n\n- Crash on start."
        );
        assert_eq!(log.notes(&v("0.1.0")).unwrap(), "First release.");
    }

    #[test]
    fn writes_back_with_fresh_links() {
        let log = Changelog::parse(SAMPLE, ENGLISH).unwrap();
        let text = log.render(ENGLISH, REPO, "v");
        assert!(text.starts_with("# Changelog\n\nAll notable changes.\n\n## [Unreleased]\n"));
        assert!(text.ends_with(
            "[Unreleased]: https://github.com/owner/repo/compare/v0.2.0...HEAD\n\
             [0.2.0]: https://github.com/owner/repo/compare/v0.1.0...v0.2.0\n\
             [0.1.0]: https://github.com/owner/repo/releases/tag/v0.1.0\n"
        ));
        // Relire ce qu'on a écrit ne change rien.
        assert_eq!(Changelog::parse(&text, ENGLISH).unwrap(), log);
        assert_eq!(
            Changelog::parse(&text, ENGLISH)
                .unwrap()
                .render(ENGLISH, REPO, "v"),
            text
        );
    }

    #[test]
    fn releases_what_is_pending() {
        let mut log = Changelog::parse(SAMPLE, ENGLISH).unwrap();
        log.release(&v("0.3.0"), "2026-12-24").unwrap();
        assert!(!log.has_unreleased_changes());
        assert_eq!(
            log.notes(&v("0.3.0")).unwrap(),
            "### Added\n\n- Dark theme."
        );
        let text = log.render(ENGLISH, REPO, "v");
        assert!(text.contains("## [Unreleased]\n\n## [0.3.0] - 2026-12-24\n\n### Added\n"));
        assert!(text.contains("[0.3.0]: https://github.com/owner/repo/compare/v0.2.0...v0.3.0"));
    }

    #[test]
    fn refuses_an_empty_or_backward_release() {
        let mut log = Changelog::parse(SAMPLE, ENGLISH).unwrap();
        assert!(log.release(&v("0.2.0"), "2026-12-24").is_err());
        assert!(log.release(&v("0.1.5"), "2026-12-24").is_err());
        log.release(&v("0.3.0"), "2026-12-24").unwrap();
        assert!(
            log.release(&v("0.4.0"), "2026-12-25").is_err(),
            "nothing pending"
        );

        let headings_only = SAMPLE.replace("- Dark theme.", "");
        let mut log = Changelog::parse(&headings_only, ENGLISH).unwrap();
        assert!(!log.has_unreleased_changes());
        assert!(log.release(&v("0.3.0"), "2026-12-24").is_err());
    }

    #[test]
    fn speaks_the_language_of_the_file() {
        let french =
            "# Journal\n\n## [Non publié]\n\n## [0.1.0] - 2026-12-18\n\nPremière version.\n";
        let log = Changelog::parse(french, FRENCH).unwrap();
        assert_eq!(log.notes(&v("0.1.0")).unwrap(), "Première version.");
        assert!(
            log.render(FRENCH, REPO, "v")
                .contains("[Non publié]: https://github.com/owner/repo/compare/v0.1.0...HEAD")
        );
        assert!(Changelog::parse(french, ENGLISH).is_err());
    }

    #[test]
    fn without_any_release_links_to_the_history() {
        let log =
            Changelog::parse("# Changelog\n\n## [Unreleased]\n\n- Start.\n", ENGLISH).unwrap();
        assert!(log.latest().is_none());
        assert!(
            log.render(ENGLISH, REPO, "v")
                .ends_with("[Unreleased]: https://github.com/owner/repo/commits/HEAD\n")
        );
    }

    #[test]
    fn rejects_a_loose_format() {
        let cases = [
            ("no unreleased", "# C\n\n## [0.1.0] - 2026-12-18\n\nx\n"),
            (
                "unreleased after",
                "# C\n\n## [0.1.0] - 2026-12-18\n\nx\n\n## [Unreleased]\n",
            ),
            ("twice", "# C\n\n## [Unreleased]\n\n## [Unreleased]\n"),
            ("no date", "# C\n\n## [Unreleased]\n\n## [0.1.0]\n\nx\n"),
            (
                "bad date",
                "# C\n\n## [Unreleased]\n\n## [0.1.0] - 18/12/2026\n\nx\n",
            ),
            (
                "bad version",
                "# C\n\n## [Unreleased]\n\n## [v0.1.0] - 2026-12-18\n\nx\n",
            ),
            ("other heading", "# C\n\n## [Unreleased]\n\n## Notes\n"),
            (
                "out of order",
                "# C\n\n## [Unreleased]\n\n## [0.1.0] - 2026-12-18\n\nx\n\n## [0.2.0] - 2026-12-19\n\ny\n",
            ),
        ];
        for (what, text) in cases {
            assert!(Changelog::parse(text, ENGLISH).is_err(), "{what}");
        }
    }

    #[test]
    fn missing_or_empty_notes_are_errors() {
        let log = Changelog::parse(
            "# C\n\n## [Unreleased]\n\n## [0.1.0] - 2026-12-18\n\n### Added\n",
            ENGLISH,
        )
        .unwrap();
        assert!(log.notes(&v("0.1.0")).is_err(), "headings only");
        assert!(log.notes(&v("9.9.9")).is_err(), "no such version");
    }
}
