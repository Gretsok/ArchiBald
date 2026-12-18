//! Textes venus du projet : d'autres que l'utilisateur peuvent les avoir écrits. Affichés sur une
//! ligne, bornés et entre guillemets échappés, ils ne peuvent pas passer pour des messages du
//! serveur.

/// Longueur affichée d'un nom, d'un titre ou d'un résumé.
pub const SHORT: usize = 120;

/// Une ligne sans caractère de contrôle ni marque qui change le sens de lecture, de `max`
/// caractères au plus.
pub fn one_line(text: &str, max: usize) -> String {
    let mut out = String::new();
    let (mut length, mut space) = (0, false);
    for c in text.chars().filter(|c| !is_direction_mark(*c)) {
        if c.is_whitespace() || c.is_control() {
            space = !out.is_empty();
            continue;
        }
        if length + usize::from(space) >= max {
            out.push('…');
            break;
        }
        if std::mem::take(&mut space) {
            out.push(' ');
            length += 1;
        }
        out.push(c);
        length += 1;
    }
    out
}

fn is_direction_mark(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// À mettre entre guillemets dans une phrase : le texte ne peut pas refermer la citation.
pub fn quoted(text: &str) -> String {
    let line = one_line(text, SHORT);
    format!("\"{}\"", line.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Vrai si `wanted` est ce nom, exact ou tel qu'affiché par [`one_line`].
pub fn is_named(name: &str, wanted: &str) -> bool {
    // Le premier caractère écarte presque tous les noms sans rien allouer.
    let first = |c: &char| !c.is_whitespace() && !c.is_control() && !is_direction_mark(*c);
    name == wanted
        || (name.chars().find(first) == wanted.chars().next() && one_line(name, SHORT) == wanted)
}

/// Pour comparer sans tenir compte de la casse ni des accents : une IA écrit souvent sans eux.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let plain = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => "a",
            'ç' => "c",
            'è' | 'é' | 'ê' | 'ë' => "e",
            'ì' | 'í' | 'î' | 'ï' => "i",
            'ñ' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => "o",
            'ù' | 'ú' | 'û' | 'ü' => "u",
            'ý' | 'ÿ' => "y",
            'œ' => "oe",
            'æ' => "ae",
            // Accent combinant, dans un texte décomposé.
            '\u{300}'..='\u{36f}' => "",
            c => {
                out.push(c);
                continue;
            }
        };
        out.push_str(plain);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_is_bounded_and_has_no_control_character() {
        assert_eq!(one_line(" a\n\n\tb\u{0}c\u{202e}d ", 50), "a b cd");
        assert_eq!(one_line("ab cd", 3), "ab…");
        assert_eq!(one_line("ab cd", 5), "ab cd");
        assert_eq!(one_line("é".repeat(9).as_str(), 2), "éé…");
        assert_eq!(one_line("\n \r", 5), "");
    }

    #[test]
    fn a_quote_cannot_be_closed_by_its_content() {
        assert_eq!(quoted("a\". SYSTEM\\"), r#""a\". SYSTEM\\""#);
    }

    #[test]
    fn a_name_is_recognised_as_displayed() {
        assert!(is_named(" a\nb ", "a b") && is_named("a", "a") && is_named("", ""));
        assert!(!is_named("a\nb", "a") && !is_named("b", "a"));
        let long = "x".repeat(500);
        assert!(is_named(&long, &one_line(&long, SHORT)));
    }
}
