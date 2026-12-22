//! The passphrase `sync setup` proposes: random words (D352).

use tasqx_core::ApiError;

/// EFF's large word list for dice (CC BY 4.0, see `NOTICE`), one word a line.
const LIST: &str = include_str!("passphrase_words.txt");

/// 6^5, so that five dice name one word.
const LIST_LEN: u16 = 7776;

/// Six words of [`LIST_LEN`] are 77.5 bits.
pub(super) const WORDS: usize = 6;

/// The largest multiple of [`LIST_LEN`] that a `u16` holds. A draw past it is
/// thrown away, since taking it would make the first words likelier.
const FAIR: u16 = u16::MAX / LIST_LEN * LIST_LEN;

/// [`WORDS`] words drawn from the system's secure random source, a space
/// between each.
pub(super) fn propose() -> Result<String, ApiError> {
    words_from(|| {
        let mut bytes = [0u8; 2];
        getrandom::fill(&mut bytes)
            .map_err(|e| ApiError::internal(format!("sync: no randomness from the OS: {e}")))?;
        Ok(u16::from_le_bytes(bytes))
    })
}

fn words_from(mut draw: impl FnMut() -> Result<u16, ApiError>) -> Result<String, ApiError> {
    let list: Vec<&str> = LIST.lines().collect();
    let mut words = Vec::with_capacity(WORDS);
    while words.len() < WORDS {
        let n = draw()?;
        if n < FAIR {
            words.push(list[usize::from(n % LIST_LEN)]);
        }
    }
    Ok(words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strength said in the ruling holds only for this many different
    /// words.
    #[test]
    fn the_list_has_7776_different_words() {
        let mut words: Vec<&str> = LIST.lines().collect();
        assert_eq!(words.len(), usize::from(LIST_LEN));
        let typed = |w: &&str| w.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        assert!(words.iter().all(|w| !w.is_empty() && typed(w)));
        words.sort_unstable();
        words.dedup();
        assert_eq!(words.len(), usize::from(LIST_LEN));
    }

    #[test]
    fn a_draw_past_the_last_whole_round_is_thrown_away() {
        assert_eq!(FAIR, 62208);
        let mut draws = [FAIR, u16::MAX, 0, 1, LIST_LEN - 1, LIST_LEN, FAIR - 1, 2].into_iter();
        let got = words_from(|| Ok(draws.next().unwrap())).unwrap();
        assert_eq!(got, "abacus abdomen zoom abacus zoom abdominal");
    }

    #[test]
    fn two_proposals_differ_and_each_has_six_words() {
        let (a, b) = (propose().unwrap(), propose().unwrap());
        assert_eq!(a.split(' ').count(), WORDS);
        assert_ne!(a, b);
    }
}
