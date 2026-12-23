use std::collections::{HashMap, HashSet};

use crate::rules::SelectionRules;

// The words that are no anchor for this writer: English's own, and those a large share of the passages carry.
pub struct Vocabulary {
    common: HashSet<String>,
}

impl Vocabulary {
    // The share is what serves every other language, where each word would else look rare.
    pub fn new(passages: &[&str], rules: &SelectionRules) -> Vocabulary {
        let mut common: HashSet<String> =
            ENGLISH_COMMON_WORDS.iter().map(|word| (*word).to_owned()).collect();

        if let Some(threshold) = rules.common_threshold(passages.len()) {
            let mut carrying: HashMap<String, usize> = HashMap::new();
            for passage in passages {
                for word in Vocabulary::words(passage) {
                    *carrying.entry(word).or_default() += 1;
                }
            }

            let frequent = carrying.into_iter().filter(|(_, passages)| *passages >= threshold);
            common.extend(frequent.map(|(word, _)| word));
        }

        Vocabulary { common }
    }

    // Whether the two share an uncommon word. Without one there is no echo, whatever the vectors say.
    pub fn is_anchored(&self, passage: &str, other: &str) -> bool {
        let shared = &Vocabulary::words(passage) & &Vocabulary::words(other);

        shared.iter().any(|word| !self.common.contains(word))
    }

    // Folded letter by letter, since a whole word's lower case turns a last Σ to ς. Nothing is stemmed.
    fn words(text: &str) -> HashSet<String> {
        text.split(|character| !Vocabulary::is_letter(character))
            .filter(|word| !word.is_empty())
            .map(|word| word.chars().flat_map(char::to_lowercase).collect())
            .collect()
    }

    // Latin, Greek and Cyrillic letters and the digits. A script not named has no words, and so no anchors.
    fn is_letter(character: char) -> bool {
        matches!(
            character,
            '0'..='9'
                | 'A'..='Z'
                | 'a'..='z'
                | 'À'..='Ö'
                | 'Ø'..='ö'
                | 'ø'..='ÿ'
                | 'Ά'
                | 'Έ'..='Ί'
                | 'Ό'
                | 'Ύ'
                | 'Ώ'
                | 'Α'..='Ρ'
                | 'Σ'..='Ϋ'
                | 'ά'..='ώ'
                | '\u{400}'..='\u{481}'
                | '\u{48a}'..='\u{4ff}'
        )
    }
}

// English's words of no weight. What they leave is a name, a place, a number, a rare word.
const ENGLISH_COMMON_WORDS: [&str; 190] = [
    // Pronouns, articles, determiners.
    "i",
    "me",
    "my",
    "mine",
    "you",
    "your",
    "yours",
    "he",
    "him",
    "his",
    "she",
    "her",
    "hers",
    "it",
    "its",
    "we",
    "us",
    "our",
    "ours",
    "they",
    "them",
    "their",
    "who",
    "what",
    "which",
    "this",
    "that",
    "these",
    "those",
    "a",
    "an",
    "the",
    "some",
    "any",
    "all",
    "no",
    "one",
    "other",
    "such",
    "same",
    // Auxiliaries and the handful of verbs every sentence leans on.
    "am",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "being",
    "have",
    "has",
    "had",
    "do",
    "does",
    "did",
    "doing",
    "will",
    "would",
    "can",
    "could",
    "should",
    "shall",
    "may",
    "might",
    "must",
    "get",
    "got",
    "go",
    "going",
    "went",
    "gone",
    "come",
    "came",
    "make",
    "made",
    "want",
    "need",
    "like",
    "say",
    "said",
    // Prepositions, conjunctions, the adverbs of degree.
    "of",
    "in",
    "on",
    "at",
    "to",
    "for",
    "with",
    "from",
    "by",
    "about",
    "into",
    "over",
    "under",
    "after",
    "before",
    "between",
    "through",
    "up",
    "down",
    "out",
    "off",
    "again",
    "then",
    "than",
    "so",
    "but",
    "and",
    "or",
    "if",
    "because",
    "as",
    "while",
    "when",
    "where",
    "why",
    "how",
    "not",
    "too",
    "very",
    "also",
    "still",
    "back",
    "here",
    "there",
    "now",
    "just",
    "really",
    "even",
    "only",
    "ever",
    "never",
    "always",
    "more",
    "most",
    "much",
    "many",
    "bit",
    "lot",
    "well",
    "good",
    "bad",
    "better",
    "best",
    // The words a journal is made of.
    "today",
    "tonight",
    "yesterday",
    "tomorrow",
    "day",
    "days",
    "night",
    "nights",
    "morning",
    "evening",
    "week",
    "month",
    "year",
    "time",
    "times",
    "feel",
    "feeling",
    "felt",
    "think",
    "thinking",
    "thought",
    "know",
    "knew",
    "thing",
    "things",
    // What an apostrophe leaves behind, since words end at it.
    "s",
    "t",
    "m",
    "d",
    "ll",
    "re",
    "ve",
    "don",
    "didn",
    "doesn",
    "isn",
    "wasn",
    "aren",
    "weren",
    "couldn",
    "wouldn",
    "shouldn",
    "haven",
    "hadn",
    "dont",
    "cant",
    "im",
    "ive",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn is_anchored(passage: &str, other: &str) -> bool {
        Vocabulary::new(&[], &SelectionRules::SHIPPED).is_anchored(passage, other)
    }

    #[test]
    fn a_name_or_a_number_both_hold_is_an_anchor() {
        assert!(is_anchored(
            "marta came after work",
            "ran into Marta at the station"
        ));
        assert!(is_anchored("i turned 30 last week", "30 of them came"));
        assert!(is_anchored("i want to learn c++.", "i like c++."));

        assert!(!is_anchored("i turned 30 last week", "31 of them came"));
        assert!(!is_anchored("marta", ""));
    }

    #[test]
    fn english_words_that_everybody_uses_are_no_anchor() {
        assert!(!is_anchored(
            "he was again today and i did not know what to say",
            "she was like that again today and i didn't know"
        ));
        assert!(!is_anchored(
            "the kitchen was cold this morning",
            "the office was loud this morning"
        ));
    }

    #[test]
    fn a_word_is_folded_in_every_alphabet_that_has_two_cases() {
        assert!(is_anchored("Устал от всего", "опять устал"));
        assert!(is_anchored("ЁЛКА стоит", "ёлка упала"));
        assert!(is_anchored("Ünnepel", "ünnepel"));
        assert!(is_anchored("ΏΡΑ", "ώρα"));
        assert!(is_anchored("Ґанок", "ґанок"));

        // Folded letter by letter, a last sigma stays a sigma.
        assert!(is_anchored("ΟΔΟΣ", "οδοσ"));
        assert!(!is_anchored("ΟΔΟΣ", "οδος"));
        assert!(!is_anchored("работа", "работе"));
    }

    #[test]
    fn what_is_no_letter_ends_a_word_and_joins_none() {
        assert!(is_anchored("«Работа» съела вечер", "работа опять до ночи"));
        assert!(is_anchored("марта\u{a0}пришла", "это\u{2019}марта"));
        assert!(is_anchored("piano×violin÷drum", "violin"));
        assert!(is_anchored("тысяча\u{482}знак", "знак"));

        assert!(!is_anchored("тишина — и всё", "молчание — снова"));
        assert!(!is_anchored("🙂🙂 …", "🙂 …"));
    }

    #[test]
    fn each_alphabet_is_known_from_its_first_letter_to_its_last() {
        let joins_a_word = |letter: char| !is_anchored(&format!("{letter}zz"), "zz");

        let letters = "09AZazÀÖØöøÿΆΈΊΌΎΏΑΡΣΫάώ\u{400}\u{481}\u{48a}\u{4ff}";
        let neighbours =
            "/:@[`{¿×÷\u{100}\u{387}\u{38b}\u{38d}ΐ\u{3a2}\u{3cf}\u{3ff}\u{482}\u{489}\u{500}";
        assert_eq!(
            letters.chars().filter(|letter| !joins_a_word(*letter)).count(),
            0
        );
        assert_eq!(
            neighbours.chars().filter(|letter| joins_a_word(*letter)).count(),
            0
        );
    }

    #[test]
    fn a_script_without_known_letters_has_no_anchor() {
        assert!(!is_anchored("今日はつかれた", "今日はつかれた"));
        assert!(!is_anchored("আমি ক্লান্ত", "আমি ক্লান্ত"));
        assert!(!is_anchored("ΐ", "ΐ"));
    }

    #[test]
    fn a_word_the_writer_uses_all_the_time_is_no_anchor() {
        let passages = [
            "Кайф полный, кайф",
            "кайф и прогулка",
            "Кайф, наконец",
            "хочется в сербию",
            "Хочется уже в сербию",
            "на работе запара",
            "болит голова",
            "спина в порядке",
            "надо много итераций",
            "ничего не успеваю",
            "опять мигрень",
            "купил билеты",
        ];

        let vocabulary = Vocabulary::new(&passages, &SelectionRules::SHIPPED);
        assert!(!vocabulary.is_anchored("Кайф какой-то", "кайф весь вечер"));
        assert!(vocabulary.is_anchored("Хочется уже", "хочется снова"));
        assert!(!vocabulary.is_anchored("i want the thing", "i want to get the thing"));

        let too_few = Vocabulary::new(&passages[..7], &SelectionRules::SHIPPED);
        assert!(too_few.is_anchored("Кайф какой-то", "кайф весь вечер"));
    }
}
