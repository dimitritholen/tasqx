//! The join code (D354): the settings of an R2 setup that are not secret, for
//! a person to carry to another computer.
//!
//! A code is `TQX1`, the format's version in its last digit, and then these
//! bytes in Crockford's base32, which has no I, L, O or U:
//!
//! | part | bytes |
//! |---|---|
//! | each of [`SETTINGS`], in order | a length, then the value |
//! | the end | CRC-32 of all before it, big-endian |
//!
//! A length is `size << 1`, in groups of seven bits with the lowest first. Its
//! lowest bit is set for a value of hexadecimal digits, which is packed two to
//! a byte: an account ID and an Access Key ID are 32 of them. An empty object
//! key stands for [`USUAL_KEY`].
//!
//! The checksum finds mistakes, not intent. Anybody can make a code, so what is
//! in one is checked as any input is, and the connector checks it again.

use tasqx_core::remote::Values;
use tasqx_core::ApiError;

use super::reason::Reason;

const HEAD: &str = "TQX1";
/// What every version of a code begins with.
const MARK: &str = "TQX";
const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The settings a code holds. A version keeps its own, whatever connector is
/// installed: one more is a new version.
pub(super) const SETTINGS: [&str; 4] = ["account_id", "bucket", "access_key_id", "object_key"];

/// The object key that is left out, which most setups have.
pub(super) const USUAL_KEY: &str = "tasqx/snapshot.tqx";

/// The code for these settings. Any other in `values` is left out of it.
pub(super) fn write(values: &Values) -> Result<String, ApiError> {
    let mut bytes = Vec::new();
    for key in SETTINGS {
        let value = values.get(key).map(String::as_str).unwrap_or_default();
        if !is_usable(key, value) {
            return Err(ApiError::bad_request(format!(
                "sync: no join code can be made: the R2 connection here has no usable value for \
                 {key}. Run `tasqx sync setup r2` again"
            )));
        }
        let value = if (key, value) == ("object_key", USUAL_KEY) {
            ""
        } else {
            value
        };
        put(value, &mut bytes);
    }
    bytes.extend(crc32(&bytes).to_be_bytes());
    let code: Vec<char> = (HEAD.to_string() + &base32(&bytes)).chars().collect();
    let groups: Vec<String> = code.chunks(4).map(String::from_iter).collect();
    Ok(groups.join("-"))
}

/// The settings in a code as a person typed or pasted it: only its letters and
/// digits count. No refusal repeats any of it.
pub(super) fn read(typed: &str) -> Result<Values, ApiError> {
    let digits = typed.chars().filter(|c| c.is_alphanumeric());
    let code: String = digits
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    let Some(rest) = code.strip_prefix(HEAD) else {
        return Err(refusal(match code.starts_with(MARK) {
            true => {
                "this join code is of another version of tasqx, or has a typing mistake at its \
                 start. Use the same version of tasqx on both computers"
            }
            false => "that is not a tasqx join code, which begins with TQX1",
        }));
    };
    let mistyped = || {
        refusal(
            "this join code is not complete, or has a typing mistake. Copy it again from the \
             first computer, where `tasqx sync join` shows it",
        )
    };
    let bytes = unbase32(rest).ok_or_else(mistyped)?;
    let (payload, sum) = bytes.split_last_chunk::<4>().ok_or_else(mistyped)?;
    if crc32(payload).to_be_bytes() != *sum {
        return Err(mistyped());
    }
    settings_in(payload)
}

fn refusal(why: &str) -> ApiError {
    Reason::BadCode.of(ApiError::bad_request(format!(
        "sync join: {why}. Nothing was changed"
    )))
}

/// The values of a payload whose checksum is right.
fn settings_in(mut payload: &[u8]) -> Result<Values, ApiError> {
    let mut values = Values::new();
    for key in SETTINGS {
        let value = take(&mut payload).map(|v| match (key, v.as_str()) {
            ("object_key", "") => USUAL_KEY.to_string(),
            _ => v,
        });
        let value = value.filter(|v| is_usable(key, v)).ok_or_else(|| {
            refusal(&format!(
                "this join code holds no usable value for {key}, so tasqx did not make it"
            ))
        })?;
        values.insert(key.to_string(), value);
    }
    if !payload.is_empty() {
        return Err(refusal(
            "this join code holds more than settings, so tasqx did not make it",
        ));
    }
    Ok(values)
}

/// Whether `value` can be the setting `key` at all, so that what a person agrees
/// to is short, and is what the connector gets. Only an object key can have a
/// character outside printable ASCII; it follows the connector's own rule.
fn is_usable(key: &str, value: &str) -> bool {
    let longest = match key {
        "account_id" => 32,
        "bucket" => 63,
        "access_key_id" => 128,
        _ => 1024,
    };
    let is_allowed = |c: char| match key {
        "object_key" => !c.is_control(),
        _ => c.is_ascii_graphic(),
    };
    !value.is_empty()
        && value.len() <= longest
        && value.trim() == value
        && !value.starts_with('/')
        && value.chars().all(is_allowed)
}

/// `value` with only printable ASCII in it: any other character as its number,
/// so that none is unseen, turns the text around or looks like another.
pub(super) fn spelled_out(value: &str) -> String {
    let spelled = |c: char| match c {
        '\\' => "\\\\".to_string(),
        ' '..='~' => c.to_string(),
        _ => c.escape_unicode().to_string(),
    };
    value.chars().map(spelled).collect()
}

fn put(value: &str, bytes: &mut Vec<u8>) {
    let packed = packed_hex(value);
    let (body, is_hex) = match &packed {
        Some(packed) => (packed.as_slice(), 1),
        None => (value.as_bytes(), 0),
    };
    let mut length = body.len() << 1 | is_hex;
    while length > 0x7f {
        bytes.push(length as u8 & 0x7f | 0x80);
        length >>= 7;
    }
    bytes.push(length as u8);
    bytes.extend(body);
}

/// The next value, off the front of `bytes`.
fn take(bytes: &mut &[u8]) -> Option<String> {
    let mut length = 0;
    // Two groups hold any length up to R2's longest object key and beyond.
    for shift in [0, 7] {
        let (group, rest) = bytes.split_first()?;
        *bytes = rest;
        length |= usize::from(group & 0x7f) << shift;
        if group & 0x80 == 0 {
            let (body, rest) = bytes.split_at_checked(length >> 1)?;
            *bytes = rest;
            return match length & 1 {
                1 => Some(body.iter().map(|b| format!("{b:02x}")).collect()),
                _ => String::from_utf8(body.to_vec()).ok(),
            };
        }
    }
    None
}

/// `value` two digits to a byte, when it is nothing but lowercase hexadecimal
/// digits, so that it comes back as it was.
fn packed_hex(value: &str) -> Option<Vec<u8>> {
    let digit = |b: &u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let digits: Vec<u8> = value.as_bytes().iter().map(digit).collect::<Option<_>>()?;
    let (pairs, odd) = digits.as_chunks::<2>();
    (!digits.is_empty() && odd.is_empty())
        .then(|| pairs.iter().map(|[high, low]| high << 4 | low).collect())
}

fn base32(bytes: &[u8]) -> String {
    let alphabet = ALPHABET.as_bytes();
    let bit = |at: usize| {
        let byte = bytes.get(at / 8).copied().unwrap_or(0);
        usize::from(byte >> (7 - at % 8) & 1)
    };
    let digits = (0..bytes.len() * 8).step_by(5);
    digits
        .map(|at| (at..at + 5).fold(0, |n, at| n << 1 | bit(at)))
        .map(|n| char::from(alphabet[n]))
        .collect()
}

/// The bytes, `None` for a character that no code has or a length that no
/// bytes have.
fn unbase32(digits: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let (mut held, mut bits) = (0u32, 0);
    for digit in digits.chars() {
        held = held << 5 | ALPHABET.find(digit)? as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    (bits < 5 && held == 0).then_some(bytes)
}

/// CRC-32 as zlib has it. It finds every mistake within 32 bits in a row, so
/// every wrong character and every two that changed places.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            crc >> 1 ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

#[cfg(test)]
mod tests;
