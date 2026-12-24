//! The id a moved row gets, the same in every store, and the way back.

use super::*;

/// The XOR mask a fold onto task `kept` applies: everything after the time
/// prefix, minus the version nibble and the variant bits.
fn fold_mask(kept: &str) -> [u8; 16] {
    let mut m = *Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("tasqx-fold:{kept}").as_bytes(),
    )
    .as_bytes();
    m[..6].fill(0);
    m[6] &= 0x0F;
    m[8] &= 0x3F;
    m
}

fn with_version(mut bytes: [u8; 16], version: u8) -> String {
    bytes[6] = (bytes[6] & 0x0F) | (version << 4);
    Uuid::from_bytes(bytes).to_string()
}

/// The id a row minted under a UUIDv7 `original` takes on task `kept`: the
/// same time prefix, the rest XORed with [`fold_mask`], stamped version 8. An
/// id that is not a UUIDv7 gets a v5 hash instead, which cannot be traced
/// back but is still the same on every store.
pub(super) fn folded_id(original: &str, kept: &str) -> String {
    match Uuid::parse_str(original) {
        Ok(u) if u.get_version_num() == 7 => {
            let mut bytes = *u.as_bytes();
            for (b, m) in bytes.iter_mut().zip(fold_mask(kept)) {
                *b ^= m;
            }
            with_version(bytes, 8)
        }
        _ => Uuid::new_v5(
            &Uuid::NAMESPACE_OID,
            format!("tasqx-fold:{kept}:{original}").as_bytes(),
        )
        .to_string(),
    }
}

/// The inverse of [`folded_id`] for a row `owner` holds: a version-8 id was
/// folded onto `owner`, so XORing its mask again gives the original back.
pub(in crate::engine) fn original_id(id: &str, owner: &str) -> String {
    match Uuid::parse_str(id) {
        Ok(u) if u.get_version_num() == 8 => {
            let mut bytes = *u.as_bytes();
            for (b, m) in bytes.iter_mut().zip(fold_mask(owner)) {
                *b ^= m;
            }
            with_version(bytes, 7)
        }
        _ => id.to_string(),
    }
}

/// The id on task `to` of a row that had `id` on task `from`: the same when the
/// task did not change, else what every fold onto `to` gives it.
pub(in crate::engine) fn id_on(id: &str, from: &str, to: &str) -> String {
    if from == to {
        return id.to_string();
    }
    folded_id(&original_id(id, from), to)
}
