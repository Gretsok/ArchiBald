//! D'où vient une version : les sommes SHA-256 prouvent qu'une archive est intacte, pas qui l'a
//! publiée, puisqu'elles sont au même endroit. Le fichier des sommes est donc signé (Ed25519) par
//! une clé que GitHub ne publie pas ; sa clé publique est compilée ici.
//!
//! `SHA256SUMS.sig` a deux lignes : le tag de la version, puis la signature en hexadécimal. Le
//! texte signé est [`signed_message`]. Le tag en fait partie : une ancienne version, bien signée,
//! ne peut pas être republiée sous un numéro plus récent.

use crate::release::ReleaseFamily;
use crate::{VersionError, matches_sha256};
use base64::{Engine, prelude::BASE64_STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;

/// Nom du fichier de signature joint à chaque version, à côté des sommes.
pub const SIGNATURE: &str = "SHA256SUMS.sig";

/// Lue aussi par le workflow de publication, qui contrôle que sa clé privée y répond.
const RELEASE_KEY: &str = include_str!("../release-key.pem");

/// Versions publiées avant la signature : la somme SHA-256 de leur `SHA256SUMS`, relevée le
/// 22 décembre 2026. Ce qu'elles contiennent ne peut plus changer sans être refusé.
const UNSIGNED: [(&str, &str); 3] = [
    (
        "v0.1.0",
        "39c0325d31d0cf971696de01a4cd01699ee9c04ecb2daa417fb21c562faea82f",
    ),
    (
        "launcher-v0.1.0",
        "779898b4bd11e2d8e948041d220eb4ce95cdcf0c8a554625324231c92feb4fa2",
    ),
    (
        "v0.2.0",
        "d983d6d1205c32ecfdd9bb8d297472c516bcf12d1d012f75e4e2427c2a6d8e4b",
    ),
];

/// Ce qu'on sait de l'origine d'un fichier de sommes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Publié par le projet, pour cette version-là.
    Known(ReleaseFamily, Version),
    /// Rien ne le prouve.
    Unknown,
}

fn signed_message(tag: &str, sums: &str) -> String {
    format!("ArchiBald release {tag}\n{sums}")
}

/// La clé d'un fichier PEM ; `None` s'il n'en contient pas. Une clé illisible est une erreur :
/// elle ne doit pas revenir à ne rien exiger.
fn parse_key(pem: &str) -> Result<Option<VerifyingKey>, VersionError> {
    const BEGIN: &str = "-----BEGIN PUBLIC KEY-----";
    /// En-tête DER fixe d'une clé publique Ed25519 (RFC 8410).
    const HEADER: [u8; 12] = [48, 42, 48, 5, 6, 3, 43, 101, 112, 3, 33, 0];
    if !pem.contains("-----BEGIN") {
        return Ok(None);
    }
    let key = || {
        let (body, _) = pem.split_once(BEGIN)?.1.split_once("-----END")?;
        let body: String = body.split_whitespace().collect();
        let der = BASE64_STANDARD.decode(body).ok()?;
        let bytes: &[u8; 32] = der.strip_prefix(&HEADER)?.try_into().ok()?;
        VerifyingKey::from_bytes(bytes).ok()
    };
    key().map(Some).ok_or(VersionError::Signature)
}

/// Contrôle l'origine de `sums`. Une signature exigée et absente, ou fausse, est une erreur.
pub fn origin(sums: &str, signature: Option<&str>) -> Result<Origin, VersionError> {
    origin_with(parse_key(RELEASE_KEY)?.as_ref(), sums, signature)
}

fn origin_with(
    key: Option<&VerifyingKey>,
    sums: &str,
    signature: Option<&str>,
) -> Result<Origin, VersionError> {
    let known = |tag: &str| {
        let (family, version) = ReleaseFamily::from_tag(tag).ok_or(VersionError::Signature)?;
        Ok(Origin::Known(family, version))
    };
    if let Some((tag, _)) = UNSIGNED
        .iter()
        .find(|(_, digest)| matches_sha256(sums.as_bytes(), digest))
    {
        return known(tag);
    }
    let Some(key) = key else {
        return Ok(Origin::Unknown);
    };
    let (tag, hex) = signature
        .and_then(|text| text.trim_end().split_once('\n'))
        .ok_or(VersionError::Signature)?;
    let tag = tag.trim_end();
    let signature = decode_hex(hex.trim())
        .and_then(|bytes| Signature::from_slice(&bytes).ok())
        .ok_or(VersionError::Signature)?;
    key.verify_strict(signed_message(tag, sums).as_bytes(), &signature)
        .map_err(|_| VersionError::Signature)?;
    known(tag)
}

/// Contrôle que `sums` est bien celui de cette version.
pub fn check_release(
    family: ReleaseFamily,
    version: &Version,
    sums: &str,
    signature: Option<&str>,
) -> Result<(), VersionError> {
    accepts(family, version, origin(sums, signature)?)
}

fn accepts(family: ReleaseFamily, version: &Version, origin: Origin) -> Result<(), VersionError> {
    let tag = family.tag(version);
    let same = match origin {
        Origin::Known(f, v) => f == family && v == *version,
        // Sans clé, on ne sait rien des nouvelles versions, mais les anciennes sont connues.
        Origin::Unknown => !UNSIGNED.iter().any(|(old, _)| *old == tag),
    };
    if same {
        Ok(())
    } else {
        Err(VersionError::Signature)
    }
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    // Paire d'essai faite par `openssl genpkey -algorithm ed25519`, et ce qu'en tire la commande du
    // workflow : la publication et la vérification parlent bien du même format.
    const OPENSSL_KEY: &str = include_str!("../tests/signature/key.pem");
    const OPENSSL_SUMS: &str = include_str!("../tests/signature/SHA256SUMS");
    const OPENSSL_SIGNATURE: &str = include_str!("../tests/signature/SHA256SUMS.sig");

    fn sign(key: &SigningKey, tag: &str, sums: &str) -> String {
        let signature = key.sign(signed_message(tag, sums).as_bytes());
        let hex: String = signature
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("{tag}\n{hex}\n")
    }

    #[test]
    fn the_embedded_key_is_absent_or_valid() {
        parse_key(RELEASE_KEY).unwrap();
    }

    #[test]
    fn a_damaged_key_is_an_error_not_an_open_door() {
        assert!(parse_key("rien").unwrap().is_none());
        let damaged = OPENSSL_KEY.replace("MCow", "MCox");
        assert!(matches!(parse_key(&damaged), Err(VersionError::Signature)));
        let other = "-----BEGIN RSA PUBLIC KEY-----\nAAAA\n-----END RSA PUBLIC KEY-----";
        assert!(matches!(parse_key(other), Err(VersionError::Signature)));
    }

    #[test]
    fn what_openssl_signs_is_accepted() {
        let key = parse_key(OPENSSL_KEY).unwrap().unwrap();
        let origin = origin_with(Some(&key), OPENSSL_SUMS, Some(OPENSSL_SIGNATURE)).unwrap();
        assert_eq!(
            origin,
            Origin::Known(ReleaseFamily::App, Version::new(9, 8, 7))
        );
    }

    #[test]
    fn a_required_signature_cannot_be_missing_forged_or_moved() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let public = key.verifying_key();
        let check = |sums: &str, signature: Option<&str>| {
            origin_with(Some(&public), sums, signature).map_err(|e| e.to_string())
        };
        let good = sign(&key, "launcher-v1.0.0", "sommes\n");
        assert!(check("sommes\n", Some(&good)).is_ok());
        assert!(check("sommes\r\n", Some(&good)).is_err(), "sommes changées");
        assert!(check("sommes\n", None).is_err());
        assert!(check("sommes\n", Some("")).is_err());
        assert!(check("sommes\n", Some("launcher-v1.0.0\nzz")).is_err());
        let moved = good.replace("1.0.0", "2.0.0");
        assert!(check("sommes\n", Some(&moved)).is_err(), "autre version");
        let stranger = sign(&SigningKey::from_bytes(&[8; 32]), "v1.0.0", "sommes\n");
        assert!(check("sommes\n", Some(&stranger)).is_err());
    }

    #[test]
    fn a_release_only_accepts_its_own_origin() {
        let v = Version::new(1, 0, 0);
        let known = Origin::Known(ReleaseFamily::App, v.clone());
        assert!(accepts(ReleaseFamily::App, &v, known.clone()).is_ok());
        assert!(accepts(ReleaseFamily::Launcher, &v, known.clone()).is_err());
        assert!(accepts(ReleaseFamily::App, &Version::new(2, 0, 0), known).is_err());
        assert!(accepts(ReleaseFamily::App, &v, Origin::Unknown).is_ok());
    }

    #[test]
    fn versions_published_before_signing_cannot_change() {
        let old = Version::new(0, 2, 0);
        assert!(accepts(ReleaseFamily::App, &old, Origin::Unknown).is_err());
        for (tag, digest) in UNSIGNED {
            assert!(ReleaseFamily::from_tag(tag).is_some(), "{tag}");
            assert_eq!(digest.len(), 64);
        }
        let sums = "b5c9f217256605dc8c94ae88e7243cd0e0db8d3c79b69b27f0446d8f4213c86f  \
                    ArchiBald-linux-x86_64.tar.gz\n\
                    58dc8eab57ea7804dec3520a7c431b4b22731cc86bc0cc0f3cb696e36a7e82b7  \
                    ArchiBald-macos-arm64.zip\n\
                    7897d8f6801a918c91a38b32f77b1214617673d05ba779a198d407ba3f349bb7  \
                    ArchiBald-windows-x86_64.zip\n";
        assert_eq!(
            origin(sums, None).unwrap(),
            Origin::Known(ReleaseFamily::App, old)
        );
    }
}
