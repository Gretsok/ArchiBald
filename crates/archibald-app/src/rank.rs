//! Classement des résultats d'une recherche, insensible à la casse et aux accents.

/// Plus petit = meilleur ; `None` si `text` ne correspond pas. Une recherche vide accepte tout.
pub fn rank(query: &str, text: &str) -> Option<u32> {
    rank_folded(&fold(query), text)
}

/// Comme `rank`, pour une recherche déjà passée par `fold` : à préférer sur une longue liste.
pub fn rank_folded(query: &str, text: &str) -> Option<u32> {
    let text = fold(text);
    // Chaque mot compte : « cde pay » trouve « Commandes / Paiement ».
    query.split_whitespace().try_fold(0, |total, word| {
        rank_word(word, &text).map(|rank| total + rank)
    })
}

fn rank_word(word: &str, text: &str) -> Option<u32> {
    let length = text.chars().count().min(99) as u32;
    if text == word {
        return Some(0);
    }
    if text.starts_with(word) {
        return Some(100 + length);
    }
    if let Some(at) = text.find(word) {
        let starts_word = text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        return Some(if starts_word { 200 } else { 300 } + length);
    }
    // Lettres dans l'ordre, pas forcément voisines.
    let mut letters = text.chars();
    word.chars()
        .all(|wanted| letters.any(|c| c == wanted))
        .then_some(400 + length)
}

/// Sans majuscule ni accent. Sert des milliers de fois par lettre tapée : les lettres courantes
/// passent par le chemin le plus court.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
        } else {
            c.to_lowercase().for_each(|c| push_plain(&mut out, c));
        }
    }
    out
}

fn push_plain(out: &mut String, c: char) {
    out.push(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        'œ' => return out.push_str("oe"),
        'æ' => return out.push_str("ae"),
        other => other,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_and_case_are_ignored() {
        assert_eq!(rank("ELEMENT", "élément"), Some(0));
        assert!(rank("oeuvre", "Œuvre").is_some());
    }

    #[test]
    fn closer_matches_come_first() {
        let mut names = [
            "Compaction",
            "Sous-paiement",
            "Paiement",
            "Paie",
            "Répaiement",
        ];
        names.sort_by_key(|n| rank("paie", n).unwrap_or(u32::MAX));
        assert_eq!(names[..2], ["Paie", "Paiement"]);
        assert_eq!(names[2], "Sous-paiement");
        assert_eq!(rank("xyz", "Paiement"), None);
    }

    #[test]
    fn every_word_must_match() {
        assert!(rank("cde pai", "Commandes / Paiement").is_some());
        assert!(rank("cde zzz", "Commandes / Paiement").is_none());
        assert_eq!(rank("", "n'importe quoi"), Some(0));
    }
}
