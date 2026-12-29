//! Texte où se voient les parties qui répondent à une recherche.

use crate::rank::fold_case_and_accents;
use egui::{Color32, FontId, Stroke, TextFormat, text::LayoutJob};
use std::ops::Range;

/// Parties de `text` (en octets) où se trouve un mot du filtre, pour les mettre en gras. Rien si
/// le repli des accents ne garde pas un caractère pour un caractère : mieux vaut ne rien
/// souligner que souligner à côté.
pub fn matched_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let folded: Vec<String> = chars
        .iter()
        .map(|(_, c)| fold_case_and_accents(&c.to_string()))
        .collect();
    if folded.iter().any(|f| f.chars().count() != 1) {
        return Vec::new();
    }
    let folded: Vec<char> = folded.iter().filter_map(|f| f.chars().next()).collect();
    let mut found = Vec::new();
    for word in fold_case_and_accents(query).split_whitespace() {
        let word: Vec<char> = word.chars().collect();
        if word.is_empty() || word.len() > folded.len() {
            continue;
        }
        for start in 0..=folded.len() - word.len() {
            if folded[start..start + word.len()] == word[..] {
                let end = start + word.len();
                let to = chars.get(end).map_or(text.len(), |(at, _)| *at);
                found.push(chars[start].0..to);
            }
        }
    }
    found.sort_by_key(|r| r.start);
    // Fusionne ce qui se chevauche.
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in found {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// Ajoute `text`, les parties trouvées par `query` en gras.
pub fn append_marked(
    job: &mut LayoutJob,
    text: &str,
    query: &str,
    (font, bold): (&FontId, &FontId),
    color: Color32,
) {
    let plain = TextFormat::simple(font.clone(), color);
    let marked = TextFormat {
        // Souligné en plus du gras : la police à chasse fixe n'a pas de graisse à elle.
        underline: Stroke::new(1.0, color),
        ..TextFormat::simple(bold.clone(), color)
    };
    let mut at = 0;
    for range in matched_ranges(text, query) {
        job.append(&text[at..range.start], 0.0, plain.clone());
        job.append(&text[range.clone()], 0.0, marked.clone());
        at = range.end;
    }
    job.append(&text[at..], 0.0, plain);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_are_found_without_accents() {
        assert_eq!(matched_ranges("Réindexer", "reind"), vec![0..6]);
        assert_eq!(matched_ranges("POST /commandes", "post cmd"), vec![0..4]);
        assert_eq!(matched_ranges("aaa", "a aa"), vec![0..3]);
        assert!(
            matched_ranges("Œuvre", "oeu").is_empty(),
            "not one char for one char"
        );
    }
}
