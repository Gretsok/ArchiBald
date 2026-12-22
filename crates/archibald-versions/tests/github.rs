//! Contre le vrai dépôt GitHub : demande le réseau, donc ignoré par défaut.
//! `cargo test -p archibald-versions --test github -- --ignored`

use archibald_versions::{Platform, ReleaseClient, ReleaseFamily, Version};

#[test]
#[ignore = "réseau"]
fn reads_and_verifies_the_published_0_1_0() {
    let client = ReleaseClient::new();
    let releases = client.fetch_releases().expect("liste des versions");
    let first = releases
        .iter()
        .find(|r| r.family == ReleaseFamily::App && r.version == Version::new(0, 1, 0))
        .expect("la 0.1.0 est publiée");
    let (bytes, _) = client
        .download_verified(first, Platform::WindowsX86_64)
        .expect("archive téléchargée et vérifiée");
    assert!(bytes.len() > 1_000_000, "{} octets", bytes.len());
}
