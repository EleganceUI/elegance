//! Which characters ask to be drawn as emoji, and which only join the character before them.

/// Characters that are emoji unless the text says otherwise (a subset of Emoji_Presentation).
const EMOJI_BY_DEFAULT: &[(u32, u32)] = &[
    (0x231A, 0x231B),
    (0x23E9, 0x23EC),
    (0x23F0, 0x23F0),
    (0x23F3, 0x23F3),
    (0x25FD, 0x25FE),
    (0x2614, 0x2615),
    (0x2648, 0x2653),
    (0x267F, 0x267F),
    (0x2693, 0x2693),
    (0x26A1, 0x26A1),
    (0x26AA, 0x26AB),
    (0x26BD, 0x26BE),
    (0x26C4, 0x26C5),
    (0x26CE, 0x26CE),
    (0x26D4, 0x26D4),
    (0x26EA, 0x26EA),
    (0x26F2, 0x26F3),
    (0x26F5, 0x26F5),
    (0x26FA, 0x26FA),
    (0x26FD, 0x26FD),
    (0x2705, 0x2705),
    (0x270A, 0x270B),
    (0x2728, 0x2728),
    (0x274C, 0x274C),
    (0x274E, 0x274E),
    (0x2753, 0x2755),
    (0x2757, 0x2757),
    (0x2795, 0x2797),
    (0x27B0, 0x27B0),
    (0x27BF, 0x27BF),
    (0x2B1B, 0x2B1C),
    (0x2B50, 0x2B50),
    (0x2B55, 0x2B55),
    (0x1F004, 0x1F004),
    (0x1F0CF, 0x1F0CF),
    (0x1F18E, 0x1F18E),
    (0x1F191, 0x1F19A),
    (0x1F1E6, 0x1F1FF),
    (0x1F201, 0x1F201),
    (0x1F21A, 0x1F21A),
    (0x1F22F, 0x1F22F),
    (0x1F232, 0x1F236),
    (0x1F238, 0x1F23A),
    (0x1F250, 0x1F251),
    (0x1F300, 0x1F64F),
    (0x1F680, 0x1F6FF),
    (0x1F7E0, 0x1F7EB),
    (0x1F90C, 0x1F9FF),
    (0x1FA70, 0x1FAFF),
];

/// Characters that are part of the one before them: combining marks, variation selectors, the
/// zero width joiner, the keycap mark, skin tone modifiers and tags.
const JOINERS: &[(u32, u32)] = &[
    (0x0300, 0x036F),
    (0x200D, 0x200D),
    (0x20E3, 0x20E3),
    (0xFE00, 0xFE0F),
    (0x1F3FB, 0x1F3FF),
    (0xE0020, 0xE007F),
    (0xE0100, 0xE01EF),
];

const TEXT_PRESENTATION: char = '\u{FE0E}';
const EMOJI_PRESENTATION: char = '\u{FE0F}';

fn in_ranges(ranges: &[(u32, u32)], c: char) -> bool {
    let c = u32::from(c);

    ranges.iter().any(|&(low, high)| (low..=high).contains(&c))
}

/// Whether `c`, followed by `next`, is to be drawn as an emoji: when the next character says so
/// (U+FE0F) or `c` is one by default and the next does not say it is text (U+FE0E).
pub(crate) fn wants_emoji(c: char, next: Option<char>) -> bool {
    match next {
        Some(EMOJI_PRESENTATION) => true,
        Some(TEXT_PRESENTATION) => false,
        // Nothing before this is an emoji by default; most text is.
        _ if c < '\u{231A}' => false,
        _ => in_ranges(EMOJI_BY_DEFAULT, c),
    }
}

/// Whether `c` is part of the character before it, and takes its font.
pub(crate) fn is_joiner(c: char) -> bool {
    in_ranges(JOINERS, c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selector_decides_and_otherwise_the_character_does() {
        assert!(wants_emoji('\u{2764}', Some('\u{FE0F}')));
        assert!(!wants_emoji('\u{1F600}', Some('\u{FE0E}')));
        assert!(wants_emoji('\u{1F600}', None));
        assert!(!wants_emoji('a', Some('b')));
    }

    #[test]
    fn joiners_are_the_marks_selectors_and_modifiers() {
        for c in ['\u{0301}', '\u{200D}', '\u{FE0F}', '\u{1F3FD}', '\u{20E3}'] {
            assert!(is_joiner(c), "{c:?}");
        }

        assert!(!is_joiner('a'));
        assert!(!is_joiner('\u{1F600}'));
    }
}
