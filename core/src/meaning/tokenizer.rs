//! WordPiece tokens the way BERT's uncased tokenizer makes them: clean the text, lowercase it,
//! strip accents, split at spaces and punctuation, then break each word into the longest pieces in
//! the vocabulary, later pieces marked with "##".

use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;
use unicode_properties::{GeneralCategory, GeneralCategoryGroup, UnicodeGeneralCategory};

/// The longest word broken into pieces; longer words are unknown.
const MAX_WORD_CHARS: usize = 100;

pub struct Tokenizer {
    ids: HashMap<String, usize>,
    pub unk: Option<usize>,
}

impl Tokenizer {
    pub fn new(vocab: Vec<String>) -> Tokenizer {
        let ids: HashMap<String, usize> =
            vocab.into_iter().enumerate().map(|(i, w)| (w, i)).collect();
        let unk = ids.get("[UNK]").copied();
        Tokenizer { ids, unk }
    }

    pub fn id(&self, token: &str) -> Option<usize> {
        self.ids.get(token).copied()
    }

    /// The text's token ids, without [CLS] or [SEP]. None is a word with no pieces in a
    /// vocabulary that has no [UNK].
    pub fn ids(&self, text: &str) -> Vec<Option<usize>> {
        let mut out = Vec::new();
        for w in words(text) {
            self.pieces(&w, &mut out);
        }
        out
    }

    fn pieces(&self, w: &str, out: &mut Vec<Option<usize>>) {
        let bounds: Vec<usize> = w.char_indices().map(|(i, _)| i).chain([w.len()]).collect();
        let chars = bounds.len() - 1;
        if chars > MAX_WORD_CHARS {
            out.push(self.unk);
            return;
        }
        let start = out.len();
        let mut i = 0;
        let mut piece = String::new();
        while i < chars {
            let found = (i + 1..=chars).rev().find_map(|j| {
                piece.clear();
                if i > 0 {
                    piece.push_str("##");
                }
                piece.push_str(&w[bounds[i]..bounds[j]]);
                self.id(&piece).map(|id| (id, j))
            });
            let Some((id, j)) = found else {
                out.truncate(start);
                out.push(self.unk);
                return;
            };
            out.push(Some(id));
            i = j;
        }
    }
}

/// The text cleaned, lowercased and without accents, split into words and single punctuation marks.
fn words(text: &str) -> Vec<String> {
    let mut clean = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '\0' || c == '\u{FFFD}' || (c.is_control() && !matches!(c, '\t' | '\n' | '\r')) {
            continue;
        }
        if c.is_whitespace() {
            clean.push(' ');
        } else if is_cjk(c) || is_punct(c) {
            clean.extend([' ', c, ' ']);
        } else {
            // One letter for one letter, as Go lowercases.
            clean.extend(c.to_lowercase().next());
        }
    }
    let plain: String = clean
        .nfd()
        .filter(|c| c.general_category() != GeneralCategory::NonspacingMark)
        .nfc()
        .collect();
    plain.split_whitespace().map(String::from).collect()
}

/// BERT's punctuation: ASCII symbols, and Unicode punctuation.
fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation() || c.general_category_group() == GeneralCategoryGroup::Punctuation
}

/// A CJK ideograph, which BERT treats as a word of its own.
fn is_cjk(c: char) -> bool {
    matches!(u32::from(c),
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F
        | 0x2B740..=0x2B81F | 0x2B820..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_as_bert_does() {
        let vocab = [
            "[UNK]", "god", "so", "loved", "the", "world", ",", "!", "un", "##believ", "##able",
            "moise",
        ];
        let tok = Tokenizer::new(vocab.map(String::from).to_vec());
        for (text, want) in [
            ("God so LOVED the world!", vec![1, 2, 3, 4, 5, 7]),
            ("so,world", vec![2, 6, 5]),
            ("unbelievable", vec![8, 9, 10]),
            ("unbelievably", vec![0]),
            ("Moïse\u{0}\tso", vec![11, 2]),
        ] {
            let got: Vec<usize> = tok.ids(text).into_iter().flatten().collect();
            assert_eq!(got, want, "{text}");
        }
    }
}
