use super::*;

const DOC: &[u8] = br#"{"tasks":[{"title":"Renew the passport"}]}"#;

fn sealed() -> Vec<u8> {
    seal(&SyncKey::cheap("correct horse battery staple"), DOC).unwrap()
}

#[test]
fn a_sealed_document_opens_with_its_passphrase() {
    let blob = sealed();
    assert!(blob.starts_with(MAGIC));
    assert_eq!(blob.len(), HEADER_LEN + DOC.len() + TAG_LEN);
    assert_eq!(open("correct horse battery staple", &blob).unwrap(), DOC);
}

#[test]
fn the_blob_carries_no_plaintext_and_differs_every_time() {
    let (a, b) = (sealed(), sealed());
    assert_ne!(a, b, "fresh salt and nonce each seal");
    assert!(!a.windows(8).any(|w| w == b"passport"));
}

#[test]
fn the_wrong_passphrase_is_refused() {
    assert_eq!(
        open("Correct horse battery staple", &sealed()),
        Err(OpenError::Unauthentic)
    );
}

#[test]
fn a_flipped_byte_anywhere_after_the_version_is_refused() {
    let blob = sealed();
    for i in MAGIC.len() + 1..blob.len() {
        let mut bad = blob.clone();
        bad[i] ^= 0x01;
        let got = open("correct horse battery staple", &bad);
        assert!(got.is_err(), "byte {i} flipped and it still opened");
    }
}

#[test]
fn a_truncated_blob_is_refused() {
    let blob = sealed();
    for len in [
        0,
        3,
        8,
        9,
        HEADER_LEN,
        HEADER_LEN + TAG_LEN - 1,
        blob.len() - 1,
    ] {
        let got = open("correct horse battery staple", &blob[..len]);
        assert!(got.is_err(), "{len} bytes opened");
    }
    assert_eq!(
        open("correct horse battery staple", &blob[..HEADER_LEN]),
        Err(OpenError::Truncated)
    );
}

#[test]
fn plaintext_is_refused_as_not_sealed() {
    assert_eq!(open("x", DOC), Err(OpenError::NotSealed));
    assert!(OpenError::NotSealed.to_string().contains("not encrypted"));
}

#[test]
fn an_unknown_version_and_a_greedy_header_are_refused_unopened() {
    let mut blob = sealed();
    blob[8] = 2;
    assert_eq!(open("x", &blob), Err(OpenError::UnknownVersion(2)));
    let mut blob = sealed();
    blob[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        open("x", &blob),
        Err(OpenError::KdfOutOfBounds(_))
    ));
}
