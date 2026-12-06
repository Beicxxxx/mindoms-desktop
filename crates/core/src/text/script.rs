//! Character classes used by the quote rule and the font fallback chain.

/// Whether `c` is a full-width character: CJK ideographs, kana, Hangul, CJK punctuation and
/// full-width forms. These are drawn by the CJK font (vivo Sans), never by Inter.
pub fn is_fullwidth(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF       // Hangul Jamo
        | 0x2E80..=0x2FDF     // CJK radicals, Kangxi radicals
        | 0x2FF0..=0x2FFF     // ideographic description characters
        | 0x3000..=0x303F     // CJK symbols and punctuation (incl. ideographic space)
        | 0x3040..=0x30FF     // Hiragana, Katakana
        | 0x3100..=0x312F     // Bopomofo
        | 0x3130..=0x318F     // Hangul compatibility Jamo
        | 0x3190..=0x31FF     // Kanbun, Bopomofo ext., CJK strokes, Katakana ext.
        | 0x3200..=0x33FF     // enclosed CJK, CJK compatibility
        | 0x3400..=0x4DBF     // CJK ext. A
        | 0x4E00..=0x9FFF     // CJK unified ideographs
        | 0xA960..=0xA97F     // Hangul Jamo ext. A
        | 0xAC00..=0xD7AF     // Hangul syllables
        | 0xD7B0..=0xD7FF     // Hangul Jamo ext. B
        | 0xF900..=0xFAFF     // CJK compatibility ideographs
        | 0xFE10..=0xFE1F     // vertical forms
        | 0xFE30..=0xFE4F     // CJK compatibility forms
        | 0xFF01..=0xFF60     // full-width ASCII variants and brackets
        | 0xFFE0..=0xFFE6     // full-width signs
        | 0x20000..=0x3FFFF   // CJK ext. B and later, compatibility supplement
    )
}

/// Spaces the quote rule looks through. The ideographic space U+3000 is *not* one of them:
/// it is itself a full-width character.
pub fn is_skippable_space(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t' | '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}'
    )
}

/// Line and paragraph breaks. The quote rule never looks across one.
pub fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

/// A letter that is not full-width (Latin, Greek, Cyrillic …). Used for the apostrophe rule.
pub fn is_narrow_letter(c: char) -> bool {
    c.is_alphabetic() && !is_fullwidth(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes() {
        for c in [
            '你',
            'の',
            'カ',
            '한',
            '，',
            '。',
            '：',
            '　',
            '（',
            '\u{20000}',
        ] {
            assert!(is_fullwidth(c), "{c:?}");
        }
        for c in ['a', 'Z', '1', ',', ':', '“', '’', 'é', 'Ж', 'ｱ'] {
            assert!(!is_fullwidth(c), "{c:?}");
        }
        assert!(is_skippable_space(' '));
        assert!(!is_skippable_space('\u{3000}'));
        assert!(is_line_break('\n'));
    }
}
