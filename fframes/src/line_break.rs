//! Where a line of text may break: at whitespace, and with the `thai` feature also between
//! Thai words, which are written without spaces.

/// A part of a line that a new line may start with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Piece<'a> {
    pub text: &'a str,
    /// A space goes between this piece and the one before it.
    pub space_before: bool,
}

/// Splits one line of text (without `\n`) into its pieces.
#[cfg(not(feature = "thai"))]
pub(crate) fn pieces(line: &str) -> impl Iterator<Item = Piece<'_>> {
    line.split_whitespace().map(|text| Piece {
        text,
        space_before: true,
    })
}

#[cfg(feature = "thai")]
pub(crate) fn pieces(line: &str) -> impl Iterator<Item = Piece<'_>> {
    thai::chunks(line).flat_map(|chunk| {
        let mut start = 0;
        thai::word_ends(chunk).into_iter().map(move |end| {
            let piece = Piece {
                text: &chunk[start..end],
                space_before: start == 0,
            };
            start = end;
            piece
        })
    })
}

#[cfg(feature = "thai")]
mod thai {
    use charabia::Segment;

    /// Authors put it between two words that belong on the same line.
    const WORD_JOINER: char = '\u{2060}';

    /// The parts between whitespace. ๆ (repeat the word) and ฯ (abbreviation) belong to the
    /// text before them, also in the recommended spelling with a space: "เด็ก ๆ".
    pub(super) fn chunks(line: &str) -> impl Iterator<Item = &str> {
        let mut words = line.split_whitespace().peekable();
        std::iter::from_fn(move || {
            let first = words.next()?;
            let start = first.as_ptr() as usize - line.as_ptr() as usize;
            let mut end = start + first.len();
            while let Some(mark) = words.next_if(|next| {
                line[end..]
                    .strip_prefix(' ')
                    .is_some_and(|rest| rest.starts_with(next))
                    && is_trailing_mark(next)
            }) {
                end += 1 + mark.len();
            }
            Some(&line[start..end])
        })
    }

    /// ฯพณฯ is a title and belongs to the name after it.
    fn is_trailing_mark(word: &str) -> bool {
        word.starts_with(['ๆ', 'ฯ']) && !word.starts_with("ฯพณฯ")
    }

    /// Where the words of a chunk end. Text of other scripts stays whole.
    pub(super) fn word_ends(chunk: &str) -> Vec<usize> {
        let mut ends = Vec::new();
        let mut offset = 0;
        for run in chunk.split_inclusive(|c| !is_thai(c)) {
            let thai = run.trim_end_matches(|c| !is_thai(c));
            let mut end = offset;
            for word in thai.segment_str() {
                end += word.len();
                if end < offset + thai.len() && may_break(chunk, end) {
                    ends.push(end);
                }
            }
            offset += run.len();
        }
        ends.push(chunk.len());

        // The dictionary returns text it does not know letter by letter. A consonant alone
        // is no word, so it stays with the word before it, or the next one at the start.
        let mut start = 0;
        let mut kept: Vec<usize> = Vec::with_capacity(ends.len());
        for end in ends {
            if (start > 0 && is_lone_consonant(&chunk[start..end]))
                || (kept.len() == 1 && is_lone_consonant(&chunk[..start]))
            {
                kept.pop();
            }
            kept.push(end);
            start = end;
        }
        kept
    }

    fn may_break(chunk: &str, at: usize) -> bool {
        let (before, after) = chunk.split_at(at);
        // Marks, vowels and tone signs stay with their consonant, digits with their number.
        let stays = after.starts_with(|c| matches!(c, WORD_JOINER | 'ฯ'..='\u{0e3a}' | 'ๅ'..='๎'))
            || before.ends_with(|c| matches!(c, 'เ'..='ไ'))
            || (before.ends_with(is_digit) && after.starts_with(is_digit));
        !stays
    }

    fn is_digit(c: char) -> bool {
        matches!(c, '๐'..='๙')
    }

    fn is_thai(c: char) -> bool {
        // Without the baht sign, which also shows up in Latin text.
        matches!(c, 'ก'..='\u{0e3a}' | 'เ'..='๛')
    }

    /// Tone signs do not make a consonant a word, and in กกต. the last one belongs to the
    /// abbreviation. ณ ("at") is a word.
    fn is_lone_consonant(text: &str) -> bool {
        let mut letters = text.chars().filter(|c| !matches!(c, '.' | '็'..='๎'));
        matches!(letters.next(), Some('ก'..='ฮ')) && letters.next().is_none() && text != "ณ"
    }
}

#[cfg(all(test, feature = "thai"))]
mod tests {
    use super::pieces;

    /// The line with a `|` at every position where it may break.
    #[test]
    fn thai_lines_break_between_words() {
        for expected in [
            "วันนี้|อากาศ|ดีมาก|เรา|จะ|ไปเที่ยว|ทะเล",
            "เด็ก ๆ| กิน|ขนม",
            "เด็กๆ|กิน|ขนม",
            "ซื้อ|มะม่วง ฯลฯ",
            "เรียน| ฯพณฯ",
            "สยาม\u{2060}ซอฟต์แวร์",
            "ราคา|๑๒๓๔",
            "กกต.",
            "well-known| example.com/a/b| ฿1,000/night| 日本語の文章です| a—b",
            "ใช้iPhone",
        ] {
            let line = expected.replace('|', "");
            let mut result = String::new();
            for (index, piece) in pieces(&line).enumerate() {
                if index > 0 {
                    result.push('|');
                    if piece.space_before {
                        result.push(' ');
                    }
                }
                result.push_str(piece.text);
            }
            assert_eq!(result, expected);
        }
    }
}
