//! The Thai word list of the `thai-dictionary` feature. Its files are next to this one.

use std::{cmp::Reverse, collections::HashSet, sync::LazyLock};

/// `words_th.txt` and `extra_th.txt`, deflated by the build script.
static THAI_WORDS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/thai_words.deflate"));

struct Words {
    set: HashSet<&'static str>,
    longest_in_chars: usize,
}

/// Unpacked the first time Thai text is wrapped.
static WORDS: LazyLock<Words> = LazyLock::new(|| {
    // The bytes are written by our own build script, so unpacking does not fail. Should it
    // ever, lines still wrap between the words of the model.
    let text: &'static str = miniz_oxide::inflate::decompress_to_vec(THAI_WORDS)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
        .leak();
    let set: HashSet<&str> = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let longest_in_chars = set.iter().map(|word| word.chars().count()).max();
    Words {
        longest_in_chars: longest_in_chars.unwrap_or_default(),
        set,
    }
});

/// Is `word` missing from the word list?
pub(super) fn is_unlisted(word: &str) -> bool {
    !WORDS.set.contains(word)
}

/// The words of the Thai word list in `text` that run across one of the `breaks`, as byte
/// ranges in order. `breaks` are sorted positions in `text`. Where words overlap the longest
/// one counts: a shorter word that starts earlier must not take the first syllable of a
/// longer one, as in มีนัก|ศึกษา.
pub(super) fn listed_words(text: &str, breaks: &[usize]) -> Vec<(usize, usize)> {
    let words = &*WORDS;
    let at_break = |at: usize| at == 0 || at == text.len() || breaks.binary_search(&at).is_ok();
    let mut found: Vec<(usize, usize)> = Vec::new();
    // Not only where the model starts a word: it can miss the start of the second of two
    // words, as in แอปพลิเคชั่นเวอร์|ชั่น.
    for (start, _) in text.char_indices() {
        // A leading vowel, เ แ โ ใ ไ, belongs to the consonant after it.
        if text[..start].ends_with(|c| matches!(c, '\u{0e40}'..='\u{0e44}')) {
            continue;
        }
        // A word has to run past the next break.
        let Some(&next_break) = breaks.get(breaks.partition_point(|&at| at <= start)) else {
            break;
        };
        for (index, char) in text[start..].char_indices().take(words.longest_in_chars) {
            let end = start + index + char.len_utf8();
            if next_break < end
                // One side has to agree with the model, or this is two halves of other
                // words that happen to spell one, as นก in นาน|กว่า.
                && (at_break(start) || at_break(end))
                // A vowel or tone sign after the match belongs to its last consonant.
                && !text[end..].starts_with(is_dependent_sign)
                && words.set.contains(&text[start..end])
            {
                found.push((start, end));
            }
        }
    }

    found.sort_by_key(|&(start, end)| (Reverse(end - start), start));
    // The bytes of `text` that belong to a word already.
    let mut used = vec![false; text.len()];
    found.retain(|&(start, end)| {
        let free = !used[start..end].contains(&true);
        if free {
            used[start..end].fill(true);
        }
        free
    });
    found.sort_unstable();
    found
}

/// Thai vowels and tone signs that cannot start a syllable.
fn is_dependent_sign(c: char) -> bool {
    matches!(c, '\u{0e30}'..='\u{0e3a}' | '\u{0e45}' | '\u{0e47}'..='\u{0e4e}')
}
