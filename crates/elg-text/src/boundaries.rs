//! Boundaries in text, as byte offsets: where a word or a paragraph around a point starts and ends.
//!
//! There is no grapheme or word segmentation beyond this: a word is a run of word bytes (ASCII
//! letters, digits and `_`, and any byte of a non-ASCII character) or a run of other bytes.

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_continuation(byte: u8) -> bool {
    byte & 0xC0 == 0x80
}

/// Moves `byte` back to the start of the character it is in.
pub fn character_boundary(text: &str, byte: usize) -> usize {
    let bytes = text.as_bytes();
    let mut byte = byte.min(bytes.len());
    while byte > 0 && byte < bytes.len() && is_continuation(bytes[byte]) {
        byte -= 1;
    }
    byte
}

/// The word around `byte`: the run of word characters, or of other characters, it is in, never
/// crossing a line break. At the end of the text it is the run that ends there; on a line break
/// it is empty.
pub fn word_around(text: &str, byte: usize) -> (usize, usize) {
    let byte = character_boundary(text, byte);
    let bytes = text.as_bytes();
    if bytes.get(byte) == Some(&b'\n')
        || (bytes.get(byte) == Some(&b'\r') && bytes.get(byte + 1) == Some(&b'\n'))
    {
        return (byte, byte);
    }

    let word = if byte < text.len() {
        text[byte..].chars().next().is_some_and(is_word_char)
    } else {
        text[..byte]
            .chars()
            .next_back()
            .is_some_and(|c| c != '\n' && c != '\r' && is_word_char(c))
    };

    let mut begin = byte;
    for (idx, c) in text[..byte].char_indices().rev() {
        if c == '\n' || c == '\r' || is_word_char(c) != word {
            break;
        }
        begin = idx;
    }

    let mut end = byte;
    for (rel, c) in text[byte..].char_indices() {
        if c == '\n' || c == '\r' || is_word_char(c) != word {
            break;
        }
        end = byte + rel + c.len_utf8();
    }

    (begin, end)
}

/// The paragraph around `byte`: the text between the line breaks before and after it, which are not
/// part of it. On a line break it is the paragraph that ends there.
pub fn paragraph_around(text: &str, byte: usize) -> (usize, usize) {
    let bytes = text.as_bytes();
    let byte = byte.min(bytes.len());
    let begin = if byte == 0 {
        0
    } else {
        bytes[..byte]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1)
    };
    let mut end = bytes[byte..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |i| byte + i);
    if end > begin && bytes[end - 1] == b'\r' {
        end -= 1;
    }
    (begin, end.max(begin))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_the_run_of_word_characters_or_of_others_around_a_byte() {
        let text = "say hello_world, ok";
        assert_eq!(word_around(text, 6), (4, 15));
        assert_eq!(word_around(text, 4), (4, 15));
        assert_eq!(word_around(text, 15), (15, 17));
        assert_eq!(word_around(text, text.len()), (17, 19));
        assert_eq!(word_around("", 0), (0, 0));
    }

    #[test]
    fn a_word_does_not_cross_a_line_break_and_keeps_non_ascii_characters_whole() {
        let text = "one\ntwo";
        assert_eq!(word_around(text, 1), (0, 3));
        assert_eq!(word_around(text, 5), (4, 7));
        assert_eq!(word_around(text, 3), (3, 3), "a line break is no word");
        let accented = "caf\u{e9} au";
        assert_eq!(word_around(accented, 4), (0, 5));
    }

    #[test]
    fn a_paragraph_runs_between_the_line_breaks_around_a_byte() {
        let text = "first\nsecond line\nthird";
        assert_eq!(paragraph_around(text, 2), (0, 5));
        assert_eq!(paragraph_around(text, 5), (0, 5));
        assert_eq!(paragraph_around(text, 6), (6, 17));
        assert_eq!(paragraph_around(text, text.len()), (18, 23));
        assert_eq!(paragraph_around("\n\n", 1), (1, 1));
    }

    #[test]
    fn offsets_past_the_end_and_inside_characters_are_handled() {
        assert_eq!(word_around("abc", 99), (0, 3));
        assert_eq!(paragraph_around("abc", 99), (0, 3));
        assert_eq!(character_boundary("\u{e9}", 1), 0);
        assert_eq!(character_boundary("\u{e9}", 5), 2);
    }
}
