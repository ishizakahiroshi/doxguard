//! One comparison form for spellings of a term that look the same.
//!
//! Text can hold `ガ` as one character or as `カ` plus a combining mark (macOS
//! file names do). Both are decomposed here, so a term is found in either
//! spelling. Full-width and half-width forms are folded too, on request.

use std::ops::Range;

use unicode_normalization::{
    IsNormalized,
    char::{canonical_combining_class, decompose_canonical, decompose_compatible},
    is_nfc_quick,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct Folding {
    /// `noise.widthInsensitive`: `ＡＢＣ` is `ABC`, and `ｶﾞ` is `ガ`.
    pub width_insensitive: bool,
    /// `noise.asciiCaseInsensitive`, for letters that become ASCII only here: `Ａ`,
    /// and the `E` in `É`, which the caller already lowercased where the text stores
    /// it apart from its mark.
    pub ascii_case_insensitive: bool,
}

/// The ideographic space and the Halfwidth and Fullwidth Forms block.
fn is_width_form(character: char) -> bool {
    matches!(character, '\u{3000}' | '\u{ff00}'..='\u{ffef}')
}

/// Whether a decomposed character begins a new character for the reader. A
/// combining mark and a Hangul vowel or final consonant belong to the previous one.
fn begins_unit(character: char) -> bool {
    canonical_combining_class(character) == 0 && !matches!(character, '\u{1160}'..='\u{11ff}')
}

/// Text in comparison form, with the way back to the original.
pub(crate) struct Folded {
    pub(crate) text: String,
    /// Where each character (with its marks) starts, in `text` and in the
    /// original, and the end of both as the last entry.
    units: Vec<(usize, usize)>,
}

impl Folded {
    /// The original range of a match in `text`. `None` when the match cuts a
    /// character from its marks: `カ` is not in `ガ`, however it is spelled.
    pub(crate) fn original(&self, found: Range<usize>) -> Option<Range<usize>> {
        let at = |offset| {
            self.units
                .binary_search_by_key(&offset, |unit| unit.0)
                .ok()
                .map(|index| self.units[index].1)
        };
        Some(at(found.start)?..at(found.end)?)
    }
}

impl Folding {
    /// Whether folding `text` cannot reveal more than a plain comparison with
    /// other plain text does.
    pub(crate) fn is_plain(self, text: &str) -> bool {
        text.is_ascii()
            || (is_nfc_quick(text.chars()) == IsNormalized::Yes
                && !(self.width_insensitive && text.chars().any(is_width_form)))
    }

    /// Whether `character` continues an ASCII word.
    pub(crate) fn is_ascii_word(self, character: char) -> bool {
        character.is_ascii_alphanumeric()
            || (self.width_insensitive
                && matches!(character, '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ'))
    }

    fn decompose(self, character: char, emit: impl FnMut(char)) {
        if self.width_insensitive && is_width_form(character) {
            decompose_compatible(character, emit);
        } else {
            decompose_canonical(character, emit);
        }
    }

    /// A literal match must respect the same units as a folded match.
    pub(crate) fn is_boundary(self, text: &str, at: usize) -> bool {
        if at == 0 || at == text.len() || text.as_bytes()[at].is_ascii() {
            return true;
        }
        let mut first = None;
        self.decompose(text[at..].chars().next().unwrap(), |part| {
            first.get_or_insert(part);
        });
        first.is_some_and(begins_unit)
    }

    pub(crate) fn fold(self, original: &str) -> Folded {
        fn flush(marks: &mut Vec<char>, text: &mut String) {
            marks.sort_by_key(|mark| canonical_combining_class(*mark));
            text.extend(marks.drain(..));
        }
        let mut text = String::with_capacity(original.len());
        let mut units: Vec<(usize, usize)> = Vec::new();
        // Combining marks are put in one order, as in Unicode NFD.
        let mut marks = Vec::new();
        let mut decomposed = Vec::new();
        for (offset, character) in original.char_indices() {
            decomposed.clear();
            self.decompose(character, |part| decomposed.push(part));
            if self.ascii_case_insensitive {
                decomposed.iter_mut().for_each(char::make_ascii_lowercase);
            }
            if units.is_empty() || decomposed.first().is_some_and(|first| begins_unit(*first)) {
                flush(&mut marks, &mut text);
                units.push((text.len(), offset));
            }
            for &part in &decomposed {
                if canonical_combining_class(part) == 0 {
                    flush(&mut marks, &mut text);
                    text.push(part);
                } else {
                    marks.push(part);
                }
            }
        }
        flush(&mut marks, &mut text);
        units.push((text.len(), original.len()));
        Folded { text, units }
    }
}

#[cfg(test)]
mod tests {
    use unicode_normalization::UnicodeNormalization;

    use super::Folding;

    #[test]
    fn folding_equals_unicode_nfd_and_maps_every_unit_back() {
        for original in [
            "",
            "plain ASCII",
            "ガギグ パピプ がぎぐ",
            "カ\u{3099}キ\u{3099} ハ\u{309a}",
            "Cafe\u{301} Café a\u{323}\u{307} a\u{307}\u{323} ạ\u{307}",
            "각 가\u{11a8} \u{1100}\u{1161}\u{11a8}",
            "\u{3099}starts with a mark",
            "塚\u{fa10}",
        ] {
            let folded = Folding::default().fold(original);
            assert_eq!(folded.text, original.nfd().collect::<String>());
            assert_eq!(
                folded.original(0..folded.text.len()),
                Some(0..original.len())
            );
            for pair in folded.units.windows(2) {
                assert!(pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1);
                assert!(original.is_char_boundary(pair[0].1));
            }
        }
    }

    #[test]
    fn width_forms_fold_only_on_request() {
        let half = "ｶﾞ ﾊﾟ Ａｂ１\u{3000}ア";
        assert_eq!(Folding::default().fold(half).text, half);
        let folding = Folding {
            width_insensitive: true,
            ascii_case_insensitive: true,
        };
        assert_eq!(folding.fold(half).text, "カ\u{3099} ハ\u{309a} ab1 ア");
        // Characters outside the width block keep their form.
        assert_eq!(folding.fold("①㍿").text, "①㍿");
    }
}
