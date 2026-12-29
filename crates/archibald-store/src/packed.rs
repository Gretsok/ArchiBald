//! Le projet de départ d'une transaction, compressé. En clair, chaque transaction ajoutait au
//! fichier une copie de tout le projet, et un très gros projet dépassait ce qu'une valeur SQLite
//! admet ici : on ne pouvait plus y ouvrir de transaction, donc plus y laisser écrire une IA.

use crate::{StoreError, sql::Result};
use base64::{
    engine::general_purpose::STANDARD_NO_PAD, read::DecoderReader, write::EncoderStringWriter,
};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use serde::Serialize;
use std::{
    borrow::Cow,
    io::{BufWriter, Read, Write},
};

/// Un texte en clair est du JSON, qui ne commence jamais ainsi.
const MARK: &str = "zlib:";
/// Un fichier minuscule peut se déplier sans fin : au-delà, il n'est pas honnête.
const MAX_UNPACKED: u64 = 1 << 30;

fn corrupt(error: impl std::fmt::Display) -> StoreError {
    crate::sql::corrupt(format!("invalid packed snapshot: {error}"))
}

/// Compresse au fil de l'écriture, sans tenir le texte entier en mémoire.
pub(crate) fn pack<T: Serialize>(value: &T) -> Result<String> {
    let text = EncoderStringWriter::from_consumer(MARK.to_owned(), &STANDARD_NO_PAD);
    // Le niveau 1 divise déjà la taille par dix ; les suivants coûtent bien plus de temps.
    let mut packer = BufWriter::new(ZlibEncoder::new(text, Compression::fast()));
    serde_json::to_writer(&mut packer, value).map_err(corrupt)?;
    packer.flush().map_err(corrupt)?;
    let packer = packer.into_inner().map_err(corrupt)?;
    Ok(packer.finish().map_err(corrupt)?.into_inner())
}

/// Le JSON, qu'il ait été compressé ou écrit en clair par une version plus ancienne.
pub(crate) fn unpack(text: &str) -> Result<Cow<'_, str>> {
    unpack_within(text, MAX_UNPACKED)
}

fn unpack_within(text: &str, limit: u64) -> Result<Cow<'_, str>> {
    let Some(packed) = text.strip_prefix(MARK) else {
        return Ok(Cow::Borrowed(text));
    };
    let decoder = DecoderReader::new(packed.as_bytes(), &STANDARD_NO_PAD);
    let mut json = String::new();
    let read = ZlibDecoder::new(decoder)
        .take(limit + 1)
        .read_to_string(&mut json)
        .map_err(corrupt)?;
    if read as u64 > limit {
        return Err(corrupt("too large"));
    }
    Ok(Cow::Owned(json))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_packed_comes_back() {
        let value: Vec<_> = (0..500)
            .map(|i| format!("Système n° {i} « été »"))
            .collect();
        let json = serde_json::to_string(&value).unwrap();
        let packed = pack(&value).unwrap();
        assert!(packed.len() < json.len() / 2, "{}", packed.len());
        assert_eq!(unpack(&packed).unwrap(), json);
        assert_eq!(unpack(&json).unwrap(), json, "écrit en clair autrefois");
    }

    #[test]
    fn a_trapped_or_damaged_text_is_refused() {
        let bomb = pack(&"x".repeat(100_000)).unwrap();
        // Le moteur de compression, donc la taille, dépend de ce qui est compilé avec cette crate.
        assert!(bomb.len() < 5_000, "{}", bomb.len());
        assert!(unpack_within(&bomb, 10_000).is_err());
        assert!(unpack_within(&bomb, 100_002).is_ok());
        // Coupé n'importe où, même là où le base64 reste juste.
        for end in MARK.len()..bomb.len() {
            assert!(unpack(&bomb[..end]).is_err(), "coupé à {end}");
        }
        assert!(unpack(&format!("{MARK}pas du base64 !")).is_err());
    }
}
