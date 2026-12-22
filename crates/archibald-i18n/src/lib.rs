//! Traductions embarquées. Ajouter une langue : une variante de [`Lang`], les bras que le
//! compilateur réclame, et les fichiers `locales/<code>.*.toml`. Les tests vérifient que toutes
//! les langues ont les mêmes clés.

use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Fr,
    En,
}

macro_rules! embedded_locale_files {
    ($code:literal) => {
        [
            include_str!(concat!("../locales/", $code, ".common.toml")),
            include_str!(concat!("../locales/", $code, ".canvas.toml")),
            include_str!(concat!("../locales/", $code, ".app.toml")),
            include_str!(concat!("../locales/", $code, ".export.toml")),
            include_str!(concat!("../locales/", $code, ".launcher.toml")),
        ]
    };
}

type Translations = HashMap<String, String>;

impl Lang {
    pub const ALL: [Self; 2] = [Self::Fr, Self::En];

    pub fn code(self) -> &'static str {
        match self {
            Self::Fr => "fr",
            Self::En => "en",
        }
    }

    /// Nom de la langue dans cette langue.
    pub fn native_name(self) -> &'static str {
        match self {
            Self::Fr => "Français",
            Self::En => "English",
        }
    }

    /// Depuis un code ou une locale système (`fr`, `fr-FR`, `en_US`…).
    pub fn from_locale(locale: &str) -> Option<Self> {
        let code = locale.split(['-', '_', '.']).next()?.to_ascii_lowercase();
        Self::ALL.into_iter().find(|l| l.code() == code)
    }

    fn locale_files(self) -> [&'static str; 5] {
        match self {
            Self::Fr => embedded_locale_files!("fr"),
            Self::En => embedded_locale_files!("en"),
        }
    }

    fn translations(self) -> &'static Translations {
        static TABLES: OnceLock<HashMap<Lang, Translations>> = OnceLock::new();
        let load = || {
            Self::ALL
                .into_iter()
                .map(|lang| (lang, parse_locale_files(&lang.locale_files())))
                .collect()
        };
        &TABLES.get_or_init(load)[&self]
    }

    /// Texte traduit. Une clé inconnue est rendue telle quelle, pour être visible sans planter.
    pub fn tr(self, key: &'static str) -> &'static str {
        self.translations().get(key).map_or(key, String::as_str)
    }

    /// Comme [`Lang::tr`], en remplaçant chaque `{nom}` par sa valeur. En une seule passe : une
    /// valeur saisie par l'utilisateur qui contient `{autre}` n'est jamais interprétée.
    pub fn tr_with(self, key: &'static str, args: &[(&str, &str)]) -> String {
        let mut rest = self.tr(key);
        let mut out = String::with_capacity(rest.len());
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            rest = &rest[start + 1..];
            let found = args.iter().find_map(|(name, value)| {
                let after = rest.strip_prefix(name)?.strip_prefix('}')?;
                Some((value, after))
            });
            if let Some((value, after)) = found {
                out.push_str(value);
                rest = after;
            } else {
                out.push('{');
            }
        }
        out + rest
    }
}

/// Chaque fichier est une suite de tables TOML ; la clé finale est `table.cle`.
fn parse_locale_files(files: &[&str]) -> Translations {
    let mut out = Translations::new();
    for file in files {
        let root: HashMap<String, HashMap<String, String>> =
            toml::from_str(file).expect("embedded locale file is valid");
        for (section, entries) in root {
            for (key, value) in entries {
                let full = format!("{section}.{key}");
                assert!(
                    out.insert(full.clone(), value).is_none(),
                    "duplicate key {full}"
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .filter_map(|s| s.split_once('}'))
            .map(|(n, _)| n)
            .collect()
    }

    #[test]
    fn every_language_has_the_same_keys_and_placeholders() {
        let reference = Lang::Fr.translations();
        let keys = |t: &Translations| t.keys().cloned().collect::<BTreeSet<_>>();
        for lang in Lang::ALL {
            let table = lang.translations();
            let diff: Vec<_> = keys(reference)
                .symmetric_difference(&keys(table))
                .cloned()
                .collect();
            assert!(diff.is_empty(), "{lang:?}: missing or extra keys {diff:?}");
            for (key, text) in table {
                assert!(!text.trim().is_empty(), "{lang:?}: {key} is empty");
                assert_eq!(
                    placeholders(text),
                    placeholders(&reference[key]),
                    "{lang:?}: {key}"
                );
            }
        }
    }

    #[test]
    fn locale_codes_are_recognised() {
        assert_eq!(Lang::from_locale("fr-FR"), Some(Lang::Fr));
        assert_eq!(Lang::from_locale("en_US.UTF-8"), Some(Lang::En));
        assert_eq!(Lang::from_locale("de"), None);
    }

    #[test]
    fn unknown_key_is_returned_as_is() {
        assert_eq!(Lang::Fr.tr("nope.nope"), "nope.nope");
    }

    #[test]
    fn arguments_are_substituted() {
        assert_eq!(
            Lang::Fr.tr_with("x {a} {b}", &[("a", "1"), ("b", "2")]),
            "x 1 2"
        );
    }

    #[test]
    fn a_value_is_never_read_as_a_placeholder() {
        let args = [("a", "{b}"), ("b", "é")];
        assert_eq!(Lang::Fr.tr_with("{a} {b} {c} {", &args), "{b} é {c} {");
    }
}
