//! Numéros de version au sens de SemVer : `MAJEUR.MINEUR.CORRECTIF[-préversion]`.

use std::{cmp::Ordering, fmt, str::FromStr};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pre: Vec<Ident>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Ident {
    Number(u64),
    Text(String),
}

/// Partie à monter : `patch` pour des corrections, `minor` pour des nouveautés, `major` pour une
/// rupture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Major,
    Minor,
    Patch,
}

impl Version {
    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    pub fn bump(&self, part: Part) -> Version {
        let (major, minor, patch) = match part {
            Part::Major => (self.major + 1, 0, 0),
            Part::Minor => (self.major, self.minor + 1, 0),
            // Une préversion de 1.2.3 se termine en 1.2.3, pas en 1.2.4.
            Part::Patch if self.is_prerelease() => (self.major, self.minor, self.patch),
            Part::Patch => (self.major, self.minor, self.patch + 1),
        };
        Version {
            major,
            minor,
            patch,
            pre: Vec::new(),
        }
    }
}

impl FromStr for Version {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || format!("numéro de version invalide : « {text} » (attendu : 1.2.3)");
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut numbers = core.split('.').map(number);
        let (Some(Some(major)), Some(Some(minor)), Some(Some(patch)), None) = (
            numbers.next(),
            numbers.next(),
            numbers.next(),
            numbers.next(),
        ) else {
            return Err(invalid());
        };
        let pre = match pre {
            None => Vec::new(),
            Some(pre) => pre
                .split('.')
                .map(|ident| match number(ident) {
                    Some(n) => Some(Ident::Number(n)),
                    None if !ident.is_empty()
                        && ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') =>
                    {
                        Some(Ident::Text(ident.to_owned()))
                    }
                    None => None,
                })
                .collect::<Option<_>>()
                .ok_or_else(invalid)?,
        };
        Ok(Version {
            major,
            minor,
            patch,
            pre,
        })
    }
}

/// Un nombre sans zéro de tête, comme SemVer l'exige.
fn number(text: &str) -> Option<u64> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !digits || (text.len() > 1 && text.starts_with('0')) {
        return None;
    }
    text.parse().ok()
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        for (i, ident) in self.pre.iter().enumerate() {
            f.write_str(if i == 0 { "-" } else { "." })?;
            match ident {
                Ident::Number(n) => write!(f, "{n}")?,
                Ident::Text(t) => f.write_str(t)?,
            }
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // Une préversion précède la version qu'elle prépare.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Ident {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Ident::Number(a), Ident::Number(b)) => a.cmp(b),
            (Ident::Number(_), Ident::Text(_)) => Ordering::Less,
            (Ident::Text(_), Ident::Number(_)) => Ordering::Greater,
            (Ident::Text(a), Ident::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for Ident {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn reads_and_writes_back() {
        for text in ["0.1.0", "12.0.3", "1.0.0-beta.2", "2.0.0-rc.1.x-y"] {
            assert_eq!(v(text).to_string(), text);
        }
    }

    #[test]
    fn rejects_what_is_not_a_version() {
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "01.2.3",
            "1.2.x",
            "1.2.3-",
            "1.2.3-a..b",
        ] {
            assert!(text.parse::<Version>().is_err(), "{text}");
        }
    }

    #[test]
    fn orders_like_semver() {
        let ordered = [
            "0.1.0",
            "0.1.1",
            "0.2.0",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.10.0",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn bumps_each_part() {
        assert_eq!(v("0.1.3").bump(Part::Patch), v("0.1.4"));
        assert_eq!(v("0.1.3").bump(Part::Minor), v("0.2.0"));
        assert_eq!(v("0.1.3").bump(Part::Major), v("1.0.0"));
        assert_eq!(v("1.0.0-rc.1").bump(Part::Patch), v("1.0.0"));
        assert_eq!(v("1.0.0-rc.1").bump(Part::Minor), v("1.1.0"));
    }

    #[test]
    fn knows_a_prerelease() {
        assert!(v("1.0.0-rc.1").is_prerelease());
        assert!(!v("1.0.0").is_prerelease());
    }
}
