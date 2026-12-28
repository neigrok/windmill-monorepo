use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::canonical_combining_class;

// Where a name stands among others, as the accounts' database lists them: by its letters, then by their accents, then with small letters before capitals.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub struct CollationKey {
    letters: Vec<char>,
    accented: Vec<char>,
    capitals: Vec<bool>,
}

impl CollationKey {
    // Names equal by all three are equal, and whoever lists them breaks the tie.
    pub fn new(name: &str) -> CollationKey {
        let decomposed: Vec<char> = name.nfd().collect();
        let letters = decomposed.iter().filter(|letter| canonical_combining_class(**letter) == 0);

        CollationKey {
            letters: letters.flat_map(|letter| letter.to_lowercase()).collect(),
            accented: decomposed.iter().flat_map(|letter| letter.to_lowercase()).collect(),
            capitals: decomposed.iter().map(|letter| letter.is_uppercase()).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    // The catalogue's names are plain letters that no version moves, so a person's own accented names need the version itself held: a newer one is taken once `collation.json` was read against it.
    #[test]
    fn letters_and_accents_are_told_apart_by_the_unicode_the_order_was_checked_with() {
        assert_eq!(unicode_normalization::UNICODE_VERSION, (18, 0, 0));
    }
}
