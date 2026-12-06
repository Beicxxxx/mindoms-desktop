//! Text rules shared by every component that draws text.
//!
//! * [`script`] classifies characters (full-width or not).
//! * [`quotes`] decides, per curly quote, whether it is drawn full-width with the CJK font or
//!   half-width with Inter (M1 plan §3).
//! * [`font_overrides`] turns those decisions into UTF-16 ranges for `IDWriteTextLayout`.

pub mod quotes;
pub mod script;

pub use quotes::{classify, QuoteWidth};

/// Which font family a forced range uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverrideFamily {
    /// The primary Latin family (Inter).
    Latin,
    /// The first CJK family in the fallback chain (vivo Sans, then Microsoft YaHei).
    Cjk,
}

/// A range of UTF-16 code units whose font family must be forced, bypassing fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontOverride {
    /// Start, in UTF-16 code units (what DirectWrite counts).
    pub start: u32,
    /// Length, in UTF-16 code units.
    pub len: u32,
    pub family: OverrideFamily,
}

/// Font overrides for every curly quote in `text`.
///
/// Inter has glyphs for the curly quotes, so without an override DirectWrite would always draw
/// them half-width. Quotes judged full-width get the CJK family; half-width ones are pinned to
/// Inter explicitly so a user-chosen interface font cannot change the rule.
pub fn font_overrides(text: &str) -> Vec<FontOverride> {
    let decisions = classify(text);
    if decisions.is_empty() {
        return Vec::new();
    }
    // Map char index -> UTF-16 offset.
    let mut utf16_at = Vec::with_capacity(text.len() + 1);
    let mut off = 0u32;
    for c in text.chars() {
        utf16_at.push(off);
        off += c.len_utf16() as u32;
    }
    decisions
        .into_iter()
        .map(|(i, w)| FontOverride {
            start: utf16_at[i],
            len: 1, // every curly quote is in the BMP
            family: match w {
                QuoteWidth::Full => OverrideFamily::Cjk,
                QuoteWidth::Half => OverrideFamily::Latin,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_use_utf16_offsets() {
        // U+20000 is outside the BMP and takes two UTF-16 units.
        let text = "\u{20000}“好”";
        let o = font_overrides(text);
        assert_eq!(o.len(), 2);
        assert_eq!(o[0].start, 2);
        assert_eq!(o[1].start, 4);
        assert!(o.iter().all(|r| r.family == OverrideFamily::Cjk));
    }

    #[test]
    fn half_width_quotes_are_pinned_to_latin() {
        let o = font_overrides("He said “hi”");
        assert_eq!(o.len(), 2);
        assert!(o.iter().all(|r| r.family == OverrideFamily::Latin));
    }
}
