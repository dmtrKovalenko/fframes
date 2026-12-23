//! Where a line of text may break, for `text_break_lines` and captions.
//!
//! Text is split at whitespace. Thai, Lao, Khmer and Burmese do not put spaces between
//! words, so inside a chunk of those scripts the words come from the ICU4X LSTM models.
//! For Thai, some of these positions are then closed again, where Thai writing keeps the
//! text together although a model or a space would allow a break.

use icu_segmenter::{LineSegmenter, options::LineBreakOptions};
use std::{cmp::Reverse, collections::HashSet, ops::Add, sync::LazyLock};

/// Thai repetition mark, ๆ.
const MAI_YAMOK: char = '\u{0e46}';
/// Thai abbreviation mark, ฯ.
const PAIYANNOI: char = '\u{0e2f}';
/// Authors put it between two words that belong on the same line.
const WORD_JOINER: char = '\u{2060}';
/// Words that form one word with what follows them: การ, ความ, นัก and ผู้.
const PREFIXES: [&str; 4] = [
    "\u{0e01}\u{0e32}\u{0e23}",
    "\u{0e04}\u{0e27}\u{0e32}\u{0e21}",
    "\u{0e19}\u{0e31}\u{0e01}",
    "\u{0e1c}\u{0e39}\u{0e49}",
];

/// The files of `line_break/`, deflated by the build script.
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

/// A piece of a line of text that a new line may start with.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Piece<'a> {
    pub text: &'a str,
    /// A space goes between this piece and the one before it.
    pub space_before: bool,
    /// Stays on the line of the piece before it, see [`width_needed`].
    pub keep_with_previous: bool,
}

/// Splits one line of text (without `\n`) into its pieces.
pub(crate) fn pieces(line: &str) -> Vec<Piece<'_>> {
    let parts: Vec<(&str, bool)> = line
        .split_whitespace()
        .flat_map(|word| {
            split_word(word)
                .into_iter()
                .enumerate()
                .map(|(index, text)| (text, index == 0))
        })
        .collect();
    let kept = kept_with_previous(&parts);

    parts
        .into_iter()
        .zip(kept)
        .map(|((text, space_before), keep_with_previous)| Piece {
            text,
            space_before,
            keep_with_previous,
        })
        .collect()
}

/// For each part of a line, given as its text and whether a space precedes it: does it
/// stay on the line of the part before it?
pub(crate) fn kept_with_previous(parts: &[(&str, bool)]) -> Vec<bool> {
    // ๆ never starts a line, not even in the recommended spelling with a space: "เด็ก ๆ".
    let mut kept: Vec<bool> = parts
        .iter()
        .map(|(text, _)| {
            text.starts_with(MAI_YAMOK)
                || text.starts_with(WORD_JOINER)
                || starts_with_trailing_mark(text)
        })
        .collect();
    for index in 1..parts.len() {
        kept[index] |= parts[index - 1].0.ends_with(WORD_JOINER);
    }

    // Words are looked up in runs of parts that are written without spaces.
    let mut start = 0;
    while start < parts.len() {
        let end = parts[start + 1..]
            .iter()
            .position(|&(_, space_before)| space_before)
            .map_or(parts.len(), |index| start + 1 + index);
        keep_thai_words_whole(&parts[start..end], &mut kept[start..end]);
        start = end;
    }

    // Nothing comes before the first part. Captions lay out all lines of a cue in one
    // list, so a line starting with ๆ must not pull at the line above it.
    if let Some(first) = kept.first_mut() {
        *first = false;
    }

    kept
}

/// Does `text` start with ฯ or ฯลฯ ("and so on"), which follow the words they belong to?
/// A ฯ that begins a word of its own does not count, as in ฯพณฯ, a title that belongs to
/// the name after it.
fn starts_with_trailing_mark(text: &str) -> bool {
    text.strip_prefix(PAIYANNOI)
        .is_some_and(|rest| rest.starts_with("\u{0e25}\u{0e2f}") || !rest.starts_with(is_thai))
}

/// Closes the positions inside the compound words of one run, such as ปัญญา|ประดิษฐ์.
fn keep_thai_words_whole(run: &[(&str, bool)], kept: &mut [bool]) {
    if run.len() < 2 || !run.iter().any(|(text, _)| text.chars().any(is_thai)) {
        return;
    }

    for index in 1..run.len() {
        let before = run[index - 1].0;
        // The model can return a prefix together with the word before it, as กดการ. A
        // listed word that only ends like a prefix, as บริการ, is not one.
        kept[index] |= PREFIXES.iter().any(|&prefix| {
            before == prefix || (before.ends_with(prefix) && !WORDS.set.contains(before))
        });
    }

    let mut text = String::new();
    // Where each part starts in `text`.
    let offsets: Vec<usize> = run
        .iter()
        .map(|(part, _)| {
            let offset = text.len();
            text.push_str(part);
            offset
        })
        .collect();
    for (start, end) in listed_words(&text, &offsets[1..]) {
        let inside =
            offsets.partition_point(|&at| at <= start)..offsets.partition_point(|&at| at < end);
        kept[inside].fill(true);
    }
}

/// The words of the Thai word list in `text` that run across one of the `breaks`, as byte
/// ranges in order. `breaks` are sorted positions in `text`. Where words overlap the longest one counts: a shorter word that starts
/// earlier must not take the first syllable of a longer one, as in มีนัก|ศึกษา.
fn listed_words(text: &str, breaks: &[usize]) -> Vec<(usize, usize)> {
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

/// The width that has to be free on the current line for `pieces[index]` to go there.
///
/// The first of several pieces that are kept together asks for all of them, so that they
/// move to the next line as one. If they are wider than `max` together, each piece only
/// asks for itself and a line may break between them after all.
pub(crate) fn width_needed<W>(pieces: &[(Piece<'_>, W)], index: usize, space: W, max: W) -> W
where
    W: Copy + PartialOrd + Add<Output = W>,
{
    let (piece, own) = pieces[index];
    if piece.keep_with_previous {
        return own;
    }

    let total = pieces[index + 1..]
        .iter()
        .take_while(|(next, _)| next.keep_with_previous)
        .fold(own, |total, &(next, width)| {
            if next.space_before {
                total + space + width
            } else {
                total + width
            }
        });
    if total <= max { total } else { own }
}

/// Splits a chunk without whitespace where the script allows a line break. Text of other
/// scripts keeps wrapping at whitespace only, also inside a mixed chunk. The parts always
/// join back into `chunk`.
fn split_word(chunk: &str) -> Vec<&str> {
    if !chunk.chars().any(is_unspaced_script) {
        return vec![chunk];
    }

    let segmenter = LineSegmenter::new_lstm(LineBreakOptions::default());
    // Where each part ends.
    let mut ends = Vec::new();
    let mut offset = 0;
    // The model reads each side of a word joiner on its own: inside a run it can change
    // how the words around it are found.
    let runs = split_after_mai_yamok(chunk).flat_map(|run| run.split_inclusive(WORD_JOINER));
    for run in runs {
        for end in segmenter.segment_str(run) {
            // Both marks belong to the word before them and must not start a line,
            // but the model can put a break in front of them.
            if end > 0 && !run[end..].starts_with([MAI_YAMOK, PAIYANNOI]) {
                ends.push(offset + end);
            }
        }
        offset += run.len();
    }

    // The model also applies the break rules of other scripts, such as after the slashes
    // of a URL written right behind Thai. Only keep the breaks next to these scripts.
    ends.retain(|&end| {
        end == chunk.len()
            || chunk[..end].ends_with(is_unspaced_script)
            || chunk[end..].starts_with(is_unspaced_script)
    });

    // Two listed words side by side may be separated, also where the model did not.
    if chunk.chars().any(is_thai) {
        let words = listed_words(chunk, &ends);
        let between = words.windows(2).filter(|pair| pair[0].1 == pair[1].0);
        ends.extend(between.map(|pair| pair[0].1));
        ends.sort_unstable();
        ends.dedup();
    }

    let mut start = 0;
    ends.into_iter()
        .map(|end| {
            let part = &chunk[start..end];
            start = end;
            part
        })
        .collect()
}

fn is_thai(c: char) -> bool {
    // Without the baht sign, ฿, which also shows up in Latin text.
    matches!(c, '\u{0e01}'..='\u{0e3e}' | '\u{0e40}'..='\u{0e7f}')
}

/// Thai vowels and tone signs that cannot start a syllable.
fn is_dependent_sign(c: char) -> bool {
    matches!(c, '\u{0e30}'..='\u{0e3a}' | '\u{0e45}' | '\u{0e47}'..='\u{0e4e}')
}

fn is_unspaced_script(c: char) -> bool {
    is_thai(c)
        || matches!(
            c,
            '\u{0e80}'..='\u{0eff}' // Lao
            | '\u{1000}'..='\u{109f}' // Burmese
            | '\u{1780}'..='\u{17ff}' // Khmer
        )
}

/// A Thai word ends after ๆ. Without a following space the model tends to miss that,
/// so the text is cut there before it reaches the model.
fn split_after_mai_yamok(chunk: &str) -> impl Iterator<Item = &str> {
    let mut start = 0;
    chunk
        .match_indices(MAI_YAMOK)
        .map(|(index, mark)| index + mark.len())
        // Only before a consonant or a leading vowel: punctuation stays with the mark.
        .filter(|&end| {
            chunk[end..]
                .starts_with(|c| matches!(c, '\u{0e01}'..='\u{0e2e}' | '\u{0e40}'..='\u{0e44}'))
        })
        .chain([chunk.len()])
        .map(move |end| {
            let run = &chunk[start..end];
            start = end;
            run
        })
}

#[cfg(test)]
mod tests {
    use super::{kept_with_previous, pieces};

    /// The line with a `|` at every position where it may break.
    fn breaks(line: &str) -> String {
        let mut result = String::new();
        for (index, piece) in pieces(line).iter().enumerate() {
            if index > 0 && !piece.keep_with_previous {
                result.push('|');
            }
            if index > 0 && piece.space_before {
                result.push(' ');
            }
            result.push_str(piece.text);
        }
        result
    }

    #[test]
    fn thai_breaks_between_words() {
        // A dictionary based segmenter reads this as ดีม|า|กเรา. ดีมาก and ไปเที่ยว are
        // entries of the word list, so they are not split.
        assert_eq!(
            breaks("อากาศดีมากเราจะไปเที่ยวทะเล"),
            "อากาศ|ดีมาก|เรา|จะ|ไปเที่ยว|ทะเล"
        );
    }

    #[test]
    fn thai_compound_words_stay_whole() {
        for word in [
            "นักศึกษา",
            "แอปพลิเคชัน",
            "แอปพลิเคชั่น",
            "เวอร์ชัน",
            "เวอร์ชั่น",
            "ดาวน์โหลด",
            "ปัญญาประดิษฐ์",
            "จังหวัดชลบุรี",
            "ติดตาม",
            "โรงพยาบาล",
            "การตั้งค่า",
            "แจ้งเตือน",
            "ผู้ดูแลระบบ",
        ] {
            let line = format!("เรามี{word}ที่ดี");
            let result = breaks(&line);
            assert!(result.contains(word), "{result}");
        }
    }

    #[test]
    fn compound_words_stay_whole_next_to_each_other() {
        let words = [
            "นักศึกษา",
            "แอปพลิเคชัน",
            "แอปพลิเคชั่น",
            "เวอร์ชัน",
            "เวอร์ชั่น",
            "ดาวน์โหลด",
            "ปัญญาประดิษฐ์",
            "จังหวัดชลบุรี",
            "ติดตาม",
        ];
        for first in words {
            for second in words {
                // A line may break between the two, never inside one of them.
                let result = breaks(&format!("{first}{second}"));
                assert!(
                    result == format!("{first}{second}") || result == format!("{first}|{second}"),
                    "{result}"
                );
            }
        }
    }

    #[test]
    fn a_word_spelled_across_two_others_adds_no_break() {
        // นก (bird) can be read across นาน|กว่า, followed by the listed ว่าที่.
        let result = breaks("ทำงานนานกว่าที่คาดไว้");
        assert!(
            result.contains("นาน") && !result.contains("นานก|"),
            "{result}"
        );
    }

    #[test]
    fn a_shorter_word_does_not_take_the_start_of_a_compound() {
        assert_eq!(breaks("เรามีนักศึกษา"), "เรา|มี|นักศึกษา");
    }

    #[test]
    fn mai_yamok_stays_with_its_word() {
        assert_eq!(breaks("เด็ก ๆ กินขนมต่าง ๆ"), "เด็ก ๆ| กิน|ขนม|ต่าง ๆ");
        assert_eq!(breaks("เด็กๆกินขนม"), "เด็กๆ|กิน|ขนม");
        assert_eq!(breaks("มากๆๆ"), "มากๆๆ");
        assert_eq!(breaks("(เด็กๆ)"), "(เด็กๆ)");
    }

    #[test]
    fn abbreviation_marks_do_not_start_a_line() {
        assert_eq!(breaks("ซื้อมะม่วงฯลฯ"), "ซื้อ|มะม่วงฯลฯ");
    }

    #[test]
    fn abbreviation_marks_stay_with_their_word_after_a_space_too() {
        assert_eq!(breaks("ซื้อมะม่วง ฯลฯ"), "ซื้อ|มะม่วง ฯลฯ");
        assert_eq!(breaks("กรุงเทพ ฯ"), "กรุงเทพ ฯ");
        // The title ฯพณฯ belongs to what follows it.
        assert_eq!(breaks("เรียน ฯพณฯ"), "เรียน| ฯพณฯ");
    }

    #[test]
    fn a_word_joiner_keeps_words_together() {
        // A company name that the word list does not know.
        assert_eq!(breaks("บริษัทสยามซอฟต์แวร์"), "บริษัท|สยาม|ซอฟต์แวร์");
        assert_eq!(
            breaks("บริษัทสยาม\u{2060}ซอฟต์แวร์"),
            "บริษัท|สยาม\u{2060}ซอฟต์แวร์"
        );
    }

    #[test]
    fn other_scripts_only_break_at_whitespace() {
        assert_eq!(
            breaks("well-known example.com/a/b ฿1,000/night 日本語の文章です a—b"),
            "well-known| example.com/a/b| ฿1,000/night| 日本語の文章です| a—b"
        );
    }

    #[test]
    fn other_scripts_stay_whole_inside_a_thai_chunk() {
        assert_eq!(breaks("ไทยexample.com/a/b"), "ไทยexample.com/a/b");
        assert_eq!(
            breaks("ดูที่https://example.com/thai-page/item"),
            "ดู|ที่https://example.com/thai-page/item"
        );
        assert_eq!(breaks("แบบstate-of-the-art"), "แบบstate-of-the-art");
    }

    #[test]
    fn the_first_part_of_a_line_has_nothing_to_stay_with() {
        assert_eq!(kept_with_previous(&[("ๆ", true)]), [false]);
    }

    #[test]
    fn lao_khmer_and_burmese_break_without_losing_text() {
        for chunk in [
            "ສະບາຍດີຍິນດີຕ້ອນຮັບ",
            "សូមស្វាគមន៍មកកាន់ប្រទេសកម្ពុជា",
            "မြန်မာနိုင်ငံမှကြိုဆိုပါတယ်",
        ] {
            let pieces = pieces(chunk);
            assert!(pieces.len() > 1, "{chunk} stayed whole");
            assert_eq!(pieces.iter().map(|p| p.text).collect::<String>(), chunk);
        }
    }

    #[test]
    fn parts_timed_one_by_one_are_kept_together_too() {
        // Text and "a space precedes it", as timed caption words come.
        assert_eq!(
            kept_with_previous(&[("ปัญญา", true), ("ประดิษฐ์", false), ("ๆ", true)]),
            [false, true, true]
        );
        // With a space between them these are two words.
        assert_eq!(
            kept_with_previous(&[("ปัญญา", true), ("ประดิษฐ์", true)]),
            [false, false]
        );
    }
}
