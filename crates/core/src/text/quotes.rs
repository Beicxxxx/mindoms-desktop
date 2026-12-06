//! Context rule for curly quotes (M1 plan §3, decided by the user).
//!
//! * A matched pair is judged as a unit: if the text inside, or the nearest character just
//!   outside either quote, is full-width, both quotes are full-width (CJK font); otherwise both
//!   are half-width (Inter).
//! * A lone quote looks at its neighbours: full-width if either side is full-width.
//! * `’` between two narrow letters (`don’t`) is an apostrophe and always half-width.
//! * At the start or end of a line only the side that has a character counts.
//! * Ordinary spaces between a quote and its neighbour are skipped; the rule looks one character
//!   further. It never looks across a line break.
//! * Nested pairs are judged independently; the inner pair does not follow the outer one.

use super::script::{is_fullwidth, is_line_break, is_narrow_letter, is_skippable_space};

/// How a quote is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteWidth {
    /// Full-width form from the CJK font.
    Full,
    /// Half-width form from Inter.
    Half,
}

const LDQ: char = '\u{201C}';
const RDQ: char = '\u{201D}';
const LSQ: char = '\u{2018}';
const RSQ: char = '\u{2019}';

fn is_open(c: char) -> bool {
    c == LDQ || c == LSQ
}

fn is_close(c: char) -> bool {
    c == RDQ || c == RSQ
}

fn closer_for(open: char) -> char {
    if open == LDQ {
        RDQ
    } else {
        RSQ
    }
}

/// Nearest character before `i`, skipping ordinary spaces and stopping at a line break.
fn neighbour_before(cs: &[char], i: usize) -> Option<char> {
    cs[..i]
        .iter()
        .rev()
        .copied()
        .take_while(|&c| !is_line_break(c))
        .find(|&c| !is_skippable_space(c))
}

/// Nearest character after `i`, skipping ordinary spaces and stopping at a line break.
fn neighbour_after(cs: &[char], i: usize) -> Option<char> {
    cs[i + 1..]
        .iter()
        .copied()
        .take_while(|&c| !is_line_break(c))
        .find(|&c| !is_skippable_space(c))
}

fn fullwidth_opt(c: Option<char>) -> bool {
    c.is_some_and(is_fullwidth)
}

/// Returns `(char index, width)` for every curly quote in `text`, in text order.
/// Indices count Unicode scalar values (`str::chars`), not bytes.
pub fn classify(text: &str) -> Vec<(usize, QuoteWidth)> {
    let cs: Vec<char> = text.chars().collect();
    let mut out: Vec<Option<QuoteWidth>> = vec![None; cs.len()];

    // 1. Apostrophes.
    for i in 1..cs.len().saturating_sub(1) {
        if cs[i] == RSQ && is_narrow_letter(cs[i - 1]) && is_narrow_letter(cs[i + 1]) {
            out[i] = Some(QuoteWidth::Half);
        }
    }

    // 2. Pairs. A stack per line keeps nesting independent; a closer matches the nearest
    //    unmatched opener of the same kind, discarding openers above it (they stay lone).
    let mut stack: Vec<usize> = Vec::new();
    for i in 0..cs.len() {
        if is_line_break(cs[i]) {
            stack.clear();
            continue;
        }
        if out[i].is_some() {
            continue;
        }
        if is_open(cs[i]) {
            stack.push(i);
        } else if is_close(cs[i]) {
            if let Some(pos) = stack.iter().rposition(|&o| closer_for(cs[o]) == cs[i]) {
                let o = stack[pos];
                stack.truncate(pos);
                let inside = cs[o + 1..i].iter().any(|&c| is_fullwidth(c));
                let outside = fullwidth_opt(neighbour_before(&cs, o))
                    || fullwidth_opt(neighbour_after(&cs, i));
                let w = if inside || outside {
                    QuoteWidth::Full
                } else {
                    QuoteWidth::Half
                };
                out[o] = Some(w);
                out[i] = Some(w);
            }
        }
    }

    // 3. Lone quotes.
    for i in 0..cs.len() {
        if out[i].is_none() && (is_open(cs[i]) || is_close(cs[i])) {
            let full =
                fullwidth_opt(neighbour_before(&cs, i)) || fullwidth_opt(neighbour_after(&cs, i));
            out[i] = Some(if full {
                QuoteWidth::Full
            } else {
                QuoteWidth::Half
            });
        }
    }

    out.into_iter()
        .enumerate()
        .filter_map(|(i, w)| w.map(|w| (i, w)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::QuoteWidth::{Full, Half};
    use super::*;

    fn widths(s: &str) -> Vec<QuoteWidth> {
        classify(s).into_iter().map(|(_, w)| w).collect()
    }

    // The acceptance cases from M1 plan §3, in order.
    #[test]
    fn plan_cases() {
        assert_eq!(widths("他说“你好”"), [Full, Full]);
        assert_eq!(widths("He said “hello”"), [Half, Half]);
        assert_eq!(widths("打开 “Settings”"), [Full, Full]);
        assert_eq!(widths("“Wi-Fi” is on"), [Half, Half]);
        assert_eq!(widths("don’t"), [Half]);
        assert_eq!(widths("“好”"), [Full, Full]);
        assert_eq!(widths("他说：“Press ‘OK’ now”"), [Full, Half, Half, Full]);
        assert_eq!(widths("“他说‘OK’”"), [Full, Full, Full, Full]);
    }

    #[test]
    fn lone_quotes() {
        assert_eq!(widths("中文“"), [Full]);
        assert_eq!(widths("abc”"), [Half]);
        assert_eq!(widths("” 好"), [Full]);
    }

    #[test]
    fn spaces_are_skipped_but_line_breaks_stop() {
        assert_eq!(widths("好   “x”"), [Full, Full]);
        // The quote on line 2 must not see the CJK text of line 1.
        assert_eq!(widths("你好\n“x”"), [Half, Half]);
        assert_eq!(widths("“x”\n好"), [Half, Half]);
    }

    #[test]
    fn ideographic_space_counts_as_fullwidth() {
        assert_eq!(widths("x\u{3000}“a”"), [Full, Full]);
    }

    #[test]
    fn apostrophe_inside_single_quotes() {
        // ‘don’t’: the middle ’ is an apostrophe, the outer pair is Latin.
        assert_eq!(widths("‘don’t’"), [Half, Half, Half]);
        // Apostrophe inside a CJK-context pair stays half-width.
        assert_eq!(widths("他说“don’t”"), [Full, Half, Full]);
    }

    #[test]
    fn possessive_plural_is_lone_half() {
        assert_eq!(widths("students’ books"), [Half]);
    }

    #[test]
    fn mismatched_kinds_fall_back_to_lone_rule() {
        // “ closed by ’: no pair; each is judged alone.
        assert_eq!(widths("中“a’ b"), [Full, Half]);
    }

    #[test]
    fn indices_are_char_indices() {
        let r = classify("你“a”");
        assert_eq!(r.iter().map(|&(i, _)| i).collect::<Vec<_>>(), [1, 3]);
    }
}
