//! Comparer des noms comme un lecteur : sans majuscule ni accent.

/// Sans majuscule ni accent. Sert des milliers de fois par lettre tapée : les lettres courantes
/// passent par le chemin le plus court.
pub fn fold_case_and_accents(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
        } else {
            c.to_lowercase()
                .for_each(|c| push_without_accent(&mut out, c));
        }
    }
    out
}

fn push_without_accent(out: &mut String, c: char) {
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
