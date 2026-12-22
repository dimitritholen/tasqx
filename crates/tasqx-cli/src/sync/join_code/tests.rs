use super::*;

const ACCOUNT: &str = "0123456789abcdef0123456789abcdef";
const KEY_ID: &str = "fedcba9876543210fedcba9876543210";

fn values(bucket: &str, object_key: &str) -> Values {
    let pairs = [
        ("account_id", ACCOUNT),
        ("bucket", bucket),
        ("access_key_id", KEY_ID),
        ("object_key", object_key),
    ];
    pairs.map(|(k, v)| (k.to_string(), v.to_string())).into()
}

fn usual() -> Values {
    values("tasqx", "tasqx/snapshot.tqx")
}

fn refused(typed: &str) -> String {
    let e = read(typed).unwrap_err();
    assert_eq!(e.code, tasqx_core::ErrorCode::BadRequest);
    e.message
}

/// A code with these bytes behind the head, and the checksum they have.
fn code_of(mut payload: Vec<u8>) -> String {
    payload.extend(crc32(&payload).to_be_bytes());
    format!("{HEAD}{}", base32(&payload))
}

#[test]
fn a_code_gives_back_every_setting() {
    let long = "team é/".repeat(40);
    for (bucket, key) in [
        ("tasqx", "tasqx/snapshot.tqx"),
        ("cafe", "abcd"),
        (
            "a-bucket-with-the-longest-name-that-cloudflare-takes-63-letters",
            "x",
        ),
        ("tasqx", long.as_str()),
    ] {
        let given = values(bucket, key);
        assert_eq!(read(&write(&given).unwrap()).unwrap(), given);
    }
}

/// The number that the sync page and D354 give.
#[test]
fn the_code_of_a_usual_setup_is_short() {
    let code = write(&usual()).unwrap();
    assert_eq!(code.chars().filter(|c| *c != '-').count(), 76, "{code}");
    assert!(code.starts_with("TQX1-"), "{code}");
    assert!(code.split('-').all(|group| group.len() == 4), "{code}");
}

#[test]
fn spaces_breaks_capitals_and_look_alikes_do_not_matter() {
    let code = write(&usual()).unwrap();
    let lines: String = code.replace('-', " ").replacen(' ', "\r\n", 3);
    for typed in [
        code.to_lowercase(),
        lines,
        code.replace('-', ""),
        code.replace('-', "\u{2013}"),
        format!(" `{code}` "),
        code.replace('0', "O").replace('1', "l"),
        code.replace('1', "I"),
    ] {
        assert_eq!(read(&typed).unwrap(), usual(), "{typed:?}");
    }
}

#[test]
fn every_single_mistake_and_every_cut_is_refused_without_the_code() {
    let code = write(&usual()).unwrap().replace('-', "");
    let digits: Vec<char> = code.chars().collect();
    for at in 0..digits.len() {
        for wrong in ALPHABET.chars().filter(|c| *c != digits[at]) {
            let mut typed = digits.clone();
            typed[at] = wrong;
            let typed: String = typed.into_iter().collect();
            assert!(!refused(&typed).contains(&typed[4..12]));
        }
        assert!(read(&code[..at]).is_err(), "cut at {at}");
        let mut swapped = digits.clone();
        if at > 0 && swapped[at] != swapped[at - 1] {
            swapped.swap(at, at - 1);
            assert!(read(&swapped.into_iter().collect::<String>()).is_err());
        }
    }
    let mistyped = refused(&code[..40]);
    assert!(
        mistyped.contains("not complete, or has a typing mistake"),
        "{mistyped}"
    );
    assert!(mistyped.contains("Nothing was changed"), "{mistyped}");
}

#[test]
fn what_is_no_code_and_a_later_version_are_told_apart() {
    for typed in ["", "hunter2", "https://example.com", "TQ9"] {
        let why = refused(typed);
        assert!(why.contains("not a tasqx join code"), "{why}");
        assert!(typed.is_empty() || !why.contains(typed), "{why}");
    }
    let later = write(&usual()).unwrap().replacen("TQX1", "TQX2", 1);
    assert!(refused(&later).contains("another version of tasqx"));
}

/// It is shown to be agreed to, and the connector takes any character but a
/// control character in it.
#[test]
fn an_object_key_keeps_its_characters_and_is_shown_without_one_that_is_not_seen() {
    let odd = "a\\ b\u{202e}\u{e9}";
    let given = values("tasqx", odd);
    assert_eq!(read(&write(&given).unwrap()).unwrap(), given);
    assert_eq!(spelled_out(odd), r"a\\ b\u{202e}\u{e9}");
    for bad in [" a", "/a", "a\u{85}b", &"k".repeat(1025)] {
        assert!(write(&values("tasqx", bad)).is_err(), "{bad:?}");
    }
}

/// Its checksum is right: whoever made it did so on purpose.
#[test]
fn a_code_made_by_hand_is_checked_like_any_input() {
    let value = |v: &str| [&[(v.len() as u8) << 1][..], v.as_bytes()].concat();
    let code = |bucket: &str| {
        let rest = [value(KEY_ID), value("k")].concat();
        code_of([value(ACCOUNT), value(bucket), rest].concat())
    };
    assert_eq!(read(&code("tasqx")).unwrap(), values("tasqx", "k"));
    let long = "a".repeat(64);
    for bad in [
        "a\u{1b}[2Jb",
        "a\nb",
        "a\u{202e}b",
        "a\u{61c}b",
        "caf\u{e9}",
        "a b",
        "",
        &long,
    ] {
        let why = refused(&code(bad));
        assert!(why.contains("no usable value for bucket"), "{why:?}");
        assert!(!why.chars().any(char::is_control), "{why:?}");
    }
    let whole = [value(ACCOUNT), value("b"), value(KEY_ID), value("k")].concat();
    for payload in [
        vec![],
        vec![0xff; 40],
        whole[..60].to_vec(),
        [whole.clone(), vec![0]].concat(),
        [vec![(3 << 1), 0xff, 0xfe, 0xfd], whole.clone()].concat(),
    ] {
        assert!(read(&code_of(payload.clone())).is_err(), "{payload:?}");
    }
}

#[test]
fn settings_that_are_not_all_there_make_no_code() {
    let mut half = usual();
    half.remove("bucket");
    assert!(write(&half).unwrap_err().message.contains("bucket"));
}

#[test]
fn the_checksum_is_the_usual_one() {
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
}
