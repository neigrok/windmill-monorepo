use std::collections::BTreeSet;
use std::fmt;
use std::iter;

use sha2::{Digest, Sha256};

use crate::errors::NoStartNamed;

// What separates two words: six ASCII blanks and nothing of Unicode's, or a cut made before would move.
const BLANKS: [char; 6] = [' ', '\t', '\r', '\n', '\u{b}', '\u{c}'];

// A piece of a page: the body's own bytes, and where in the body they begin.
#[derive(Clone, PartialEq, Eq)]
pub struct Passage {
    start: usize,
    text: String,
}

impl Passage {
    pub fn new(start: usize, text: String) -> Passage {
        Passage { start, text }
    }

    pub fn start(&self) -> usize {
        self.start
    }

    pub fn end(&self) -> usize {
        self.start + self.text.len()
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

// A person's words reach no log, so no type that holds them prints them.
impl fmt::Debug for Passage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Passage({}..{})", self.start, self.end())
    }
}

// What makes two texts one passage: the same words, however the blanks between them are spelled.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Identity(String);

impl Identity {
    pub fn new(text: &str) -> Identity {
        let words: Vec<&str> = Stretch::new(0, text).words().collect();
        Identity(words.join(" "))
    }

    pub fn hash(&self) -> IdentityHash {
        IdentityHash(Sha256::digest(&self.0).into())
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Identity({} bytes)", self.0.len())
    }
}

// SHA-256 of an identity, by which a dismissal outlives the passages it was made on.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IdentityHash([u8; 32]);

impl IdentityHash {
    pub fn held(bytes: [u8; 32]) -> IdentityHash {
        IdentityHash(bytes)
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

// A few words can be guessed from their hash, so none is printed.
impl fmt::Debug for IdentityHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("IdentityHash(..)")
    }
}

// A page cut as finely as the grammar goes. A segmenter groups the atoms by number, and so never writes a word.
pub struct Atoms<'a> {
    body: &'a str,
    atoms: Vec<Stretch<'a>>,
}

impl<'a> Atoms<'a> {
    // Bumped by hand when a cut moves, since only a new version cuts the pages already written again.
    pub const GRAMMAR_VERSION: &'static str = "atoms.v3";
    // Past this many words an atom is a breath that may hold three topics, and its vector then matches none.
    pub const LONG_WORDS: usize = 25;
    // The embedder refuses text past 512 tokens, and Russian runs to 5.6 a word.
    pub const MAX_UNIT_WORDS: usize = 80;
    // What a segmenter is told, digested into its version.
    pub const PROMPT: &'static str = include_str!("prompts/segment.txt");

    pub fn new(body: &'a str) -> Atoms<'a> {
        let page = Stretch::new(0, body);
        let mut atoms = Vec::new();

        for line in page.split(&page.line_cuts()) {
            for clause in line.split(&line.clause_cuts()) {
                if clause.words().count() <= Atoms::LONG_WORDS {
                    atoms.push(clause);
                    continue;
                }
                for breath in clause.split(&clause.comma_cuts()) {
                    atoms.extend(breath.split(&breath.word_cuts()));
                }
            }
        }

        Atoms { body, atoms }
    }

    pub fn body(&self) -> &str {
        self.body
    }

    pub fn passages(&self) -> Vec<Passage> {
        self.atoms.iter().map(|atom| atom.passage()).collect()
    }

    // The page's units where there is nothing to decide: no atom, or one short one. A long one may hide a seam.
    pub fn settled(&self) -> Option<Vec<Passage>> {
        let is_settled = match self.atoms.as_slice() {
            [] => true,
            [atom] => atom.words().count() <= Atoms::LONG_WORDS,
            [_, _, ..] => false,
        };

        is_settled.then(|| self.passages())
    }

    // The page as a segmenter reads it, one atom a line.
    pub fn numbered(&self) -> String {
        let lines = self.atoms.iter().zip(1..).map(|(atom, number)| {
            let text = atom.text.replace(['\n', '\r'], " ");
            format!("{number}. {text}\n")
        });

        lines.collect()
    }

    // The atoms grouped at the starts named, from 1. An unusable start is passed over, since no grouping can misquote.
    pub fn units(&self, starts: &[i64]) -> Result<Units, NoStartNamed> {
        if starts.is_empty() && self.atoms.len() > 1 {
            return Err(NoStartNamed::new(self.atoms.len()));
        }

        let opening: BTreeSet<usize> = starts
            .iter()
            .filter_map(|start| usize::try_from(*start).ok())
            .filter(|start| (1..=self.atoms.len()).contains(start))
            .collect();
        let discarded = starts.len() - opening.len();

        let mut units: Vec<Stretch<'a>> = Vec::new();
        for (atom, number) in self.atoms.iter().zip(1..) {
            let joined = units
                .last()
                .filter(|_| !opening.contains(&number))
                .map(|unit| Stretch::new(unit.start, &self.body[unit.start..atom.end()]))
                .filter(|joined| joined.words().count() <= Atoms::MAX_UNIT_WORDS);

            match joined {
                Some(joined) => {
                    units.pop();
                    units.push(joined);
                }
                None => units.push(*atom),
            }
        }

        let passages = units.iter().map(|unit| unit.passage()).collect();
        Ok(Units::new(passages, discarded))
    }
}

// The ideas a page is made of, and how many starts of the segmenter's answer could not be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Units {
    passages: Vec<Passage>,
    discarded: usize,
}

impl Units {
    fn new(passages: Vec<Passage>, discarded: usize) -> Units {
        Units {
            passages,
            discarded,
        }
    }

    pub fn passages(&self) -> &[Passage] {
        &self.passages
    }

    pub fn into_passages(self) -> Vec<Passage> {
        self.passages
    }

    pub fn discarded(&self) -> usize {
        self.discarded
    }
}

// A run of the body without the blanks at its ends. Each `_cuts` names the places in it where one rule cuts.
#[derive(Clone, Copy)]
struct Stretch<'a> {
    start: usize,
    text: &'a str,
}

impl<'a> Stretch<'a> {
    const ITEM_MARKS: [char; 5] = ['+', '-', '–', '—', '•'];
    const TERMINATORS: [char; 4] = ['.', '!', '?', '…'];
    const CLOSERS: [char; 7] = ['"', '\'', ')', ']', '}', '”', '’'];
    const ABBREVIATIONS: [&'static str; 12] = [
        "mr", "mrs", "ms", "dr", "prof", "st", "jr", "sr", "vs", "etc", "e.g", "i.e",
    ];
    // Fewer words on either side of a comma are no topic of their own.
    const COMMA_MARGIN_WORDS: usize = 3;

    fn new(start: usize, text: &'a str) -> Stretch<'a> {
        let opened = text.trim_start_matches(BLANKS);

        Stretch {
            start: start + text.len() - opened.len(),
            text: opened.trim_end_matches(BLANKS),
        }
    }

    fn end(self) -> usize {
        self.start + self.text.len()
    }

    fn passage(self) -> Passage {
        Passage::new(self.start, self.text.to_owned())
    }

    fn words(self) -> impl Iterator<Item = &'a str> {
        self.text.split(BLANKS).filter(|word| !word.is_empty())
    }

    // The pieces between the cuts that hold a word.
    fn split(self, cuts: &[usize]) -> Vec<Stretch<'a>> {
        let starts = iter::once(0).chain(cuts.iter().copied());
        let ends = cuts.iter().copied().chain(iter::once(self.text.len()));

        starts
            .zip(ends)
            .map(|(start, end)| Stretch::new(self.start + start, &self.text[start..end]))
            .filter(|piece| !piece.text.is_empty())
            .collect()
    }

    fn line_cuts(self) -> Vec<usize> {
        self.text.match_indices('\n').map(|(at, _)| at).collect()
    }

    // Before an item's mark, after a sentence with what closes it, and after a semicolon or a colon.
    fn clause_cuts(self) -> Vec<usize> {
        let mut cuts = Vec::new();
        let mut at = 0;

        while let Some(here) = self.text[at..].chars().next() {
            let (before, rest) = self.text.split_at(at);
            let after = &rest[here.len_utf8()..];

            // A dash between blanks joins clauses in Russian; a digit after the mark is a number's sign.
            let opens_item = Stretch::ITEM_MARKS.contains(&here)
                && before.ends_with(BLANKS)
                && after.starts_with(|next: char| !next.is_ascii_digit());
            if opens_item {
                cuts.push(at);
                at += here.len_utf8();
                continue;
            }

            at += here.len_utf8();
            if matches!(here, ';' | ':') && after.starts_with(BLANKS) {
                cuts.push(at);
            }

            if Stretch::TERMINATORS.contains(&here) {
                let past_closers = after.trim_start_matches(Stretch::CLOSERS);
                let stopped_word = before.rsplit(BLANKS).next().filter(|_| here == '.');
                let is_abbreviation = stopped_word.is_some_and(|word| {
                    Stretch::ABBREVIATIONS.iter().any(|known| known.eq_ignore_ascii_case(word))
                });

                if past_closers.starts_with(BLANKS) && !is_abbreviation {
                    at = self.text.len() - past_closers.len();
                    cuts.push(at);
                }
            }
        }

        cuts
    }

    // After each comma with enough words on both sides, counted from the cut before.
    fn comma_cuts(self) -> Vec<usize> {
        let margin = Stretch::COMMA_MARGIN_WORDS;
        let mut cuts = Vec::new();
        let mut start = 0;

        for (comma, _) in self.text.match_indices(',') {
            let end = comma + 1;
            let left = Stretch::new(start, &self.text[start..end]);
            let right = Stretch::new(end, &self.text[end..]);
            if self.text[end..].starts_with(BLANKS)
                && left.words().take(margin).count() == margin
                && right.words().take(margin).count() == margin
            {
                cuts.push(end);
                start = end;
            }
        }

        cuts
    }

    // After every so many words as the embedder can read, where the writer left no seam at all.
    fn word_cuts(self) -> Vec<usize> {
        let mut cuts = Vec::new();
        let mut words = 0;
        let mut end = 0;

        for piece in self.text.split_inclusive(BLANKS) {
            end += piece.len();
            if piece.trim_end_matches(BLANKS).is_empty() {
                continue;
            }

            words += 1;
            if words == Atoms::MAX_UNIT_WORDS {
                cuts.push(end);
                words = 0;
            }
        }

        cuts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atoms(body: &str) -> Vec<String> {
        texts(&Atoms::new(body).passages())
    }

    fn texts(passages: &[Passage]) -> Vec<String> {
        passages.iter().map(|passage| passage.text().to_owned()).collect()
    }

    // Every passage as `start-end:text`, once the body is seen to hold it there.
    fn places(body: &str, passages: &[Passage]) -> Vec<String> {
        let place = |passage: &Passage| {
            assert_eq!(&body[passage.start()..passage.end()], passage.text());
            format!("{}-{}:{}", passage.start(), passage.end(), passage.text())
        };

        passages.iter().map(place).collect()
    }

    #[test]
    fn a_page_is_cut_at_its_lines_and_its_sentences_and_keeps_its_own_bytes() {
        let body = " café ☕ closed. tired!\r\n\n- called mum\u{b}\n1. ran 3.5 miles\t";

        let atoms = Atoms::new(body);

        assert_eq!(
            places(body, &atoms.passages()),
            [
                "1-18:café ☕ closed.",
                "19-25:tired!",
                "28-40:- called mum",
                "42-44:1.",
                "45-58:ran 3.5 miles",
            ]
        );
    }

    #[test]
    fn a_sentence_ends_after_its_stops_and_what_closes_them() {
        assert_eq!(
            atoms("he said \"i'm done.\" i left… (really?!) not sure... fine.) ok"),
            [
                "he said \"i'm done.\"",
                "i left…",
                "(really?!)",
                "not sure...",
                "fine.)",
                "ok"
            ]
        );
        assert_eq!(
            atoms("“нет.” ушёл. [да!] ’так.’ всё} да.} конец.' и"),
            [
                "“нет.”",
                "ушёл.",
                "[да!]",
                "’так.’",
                "всё} да.}",
                "конец.'",
                "и"
            ]
        );
        assert_eq!(
            atoms("see a.b and v1.2.x and stop.now"),
            ["see a.b and v1.2.x and stop.now"]
        );
    }

    #[test]
    fn an_abbreviation_ends_no_sentence() {
        assert_eq!(
            atoms("Dr. Nowak and mr. or mrs. Lee, ms. Ray, prof. Fox, st. Ann, jr. and sr. men"),
            ["Dr. Nowak and mr. or mrs. Lee, ms. Ray, prof. Fox, st. Ann, jr. and sr. men"]
        );
        assert_eq!(
            atoms("us vs. them, etc. and e.g. this, i.e. that. next"),
            ["us vs. them, etc. and e.g. this, i.e. that.", "next"]
        );
        assert_eq!(
            atoms("is he a dr? yes, a dr.. ok"),
            ["is he a dr?", "yes, a dr..", "ok"]
        );
    }

    #[test]
    fn a_dash_or_a_mark_between_blanks_opens_an_atom_and_a_sign_does_not() {
        assert_eq!(
            atoms("уехать в сербию — но это ничего не решит + спать • раз – два - три"),
            [
                "уехать в сербию",
                "— но это ничего не решит",
                "+ спать",
                "• раз",
                "– два",
                "- три"
            ]
        );
        assert_eq!(
            atoms("было 3 - 2 в нашу пользу, -5 градусов и какой-то снег +"),
            ["было 3", "- 2 в нашу пользу, -5 градусов и какой-то снег +"]
        );
    }

    #[test]
    fn a_colon_or_a_semicolon_before_a_blank_ends_an_atom() {
        assert_eq!(
            atoms("план: встать в 7:30; потом сон;да"),
            ["план:", "встать в 7:30;", "потом сон;да"]
        );
    }

    #[test]
    fn only_a_long_line_is_cut_at_its_commas_and_never_near_its_ends() {
        let twenty_five = "one two three, four five six, seven eight nine ten eleven twelve \
            thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty more words up to here";
        assert_eq!(twenty_five.split(' ').count(), 25);
        assert_eq!(atoms(twenty_five), [twenty_five]);

        let longer = format!(
            "no, no,{twenty_five}, and all of 1,000 not quite, two more, not yet the end, so it goes"
        );
        assert_eq!(
            atoms(&longer),
            [
                "no, no,one two three,",
                "four five six,",
                "seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen \
                 eighteen nineteen twenty more words up to here,",
                "and all of 1,000 not quite,",
                "two more, not yet the end,",
                "so it goes",
            ]
        );
    }

    #[test]
    fn a_run_without_a_seam_is_cut_where_the_embedder_ends() {
        let body = ["word"; 161].join(" \t");

        let lengths: Vec<usize> =
            atoms(&body).iter().map(|atom| atom.split_whitespace().count()).collect();

        assert_eq!(lengths, [80, 80, 1]);
        assert_eq!(atoms(&["word"; 80].join(" ")).len(), 1);
    }

    #[test]
    fn a_page_with_nothing_to_decide_is_settled_without_a_segmenter() {
        let settled = |body: &str| Atoms::new(body).settled().map(|units| texts(&units));
        let short = ["word"; 25].join(" ");
        let long = ["word"; 26].join(" ");

        assert_eq!(settled(" \n\t "), Some(vec![]));
        assert_eq!(settled("tired"), Some(vec!["tired".to_owned()]));
        assert_eq!(settled(&short), Some(vec![short.clone()]));
        assert_eq!(settled(&long), None);
        assert_eq!(settled("tired. again."), None);
    }

    #[test]
    fn a_segmenter_reads_one_numbered_atom_a_line() {
        let atoms = Atoms::new("надо поспать. еще и заболел.\nхочется\rв сербию");

        assert_eq!(
            atoms.numbered(),
            "1. надо поспать.\n2. еще и заболел.\n3. хочется в сербию\n"
        );
    }

    #[test]
    fn atoms_are_grouped_at_the_starts_a_segmenter_names() {
        let body = "устал. еще и заболел.\nхочется в сербию. но это ничего не решит.";
        let atoms = Atoms::new(body);

        let units = atoms.units(&[1, 2, 3]).unwrap();
        assert_eq!(units.discarded(), 0);
        assert_eq!(
            texts(units.passages()),
            [
                "устал.",
                "еще и заболел.",
                "хочется в сербию. но это ничего не решит."
            ]
        );

        let whole = atoms.units(&[1]).unwrap();
        assert_eq!(texts(&whole.into_passages()), [body]);
    }

    #[test]
    fn a_start_that_names_no_atom_is_counted_and_passed_over() {
        let atoms = Atoms::new("one. two. three.");

        let units = atoms.units(&[4, 3, 3, 0, -2]).unwrap();

        assert_eq!(units.discarded(), 4);
        assert_eq!(texts(units.passages()), ["one. two.", "three."]);
    }

    #[test]
    fn an_answer_without_a_start_decides_nothing() {
        assert_eq!(
            Atoms::new("one. two.").units(&[]),
            Err(NoStartNamed::new(2))
        );
        assert_eq!(
            texts(Atoms::new("one").units(&[]).unwrap().passages()),
            ["one"]
        );
    }

    #[test]
    fn a_unit_is_split_before_it_is_more_than_the_embedder_reads() {
        let sentence = "nine words are in this one and no more.";
        let body = [sentence; 10].join(" ");

        let units = Atoms::new(&body).units(&[1]).unwrap();

        let lengths: Vec<usize> =
            units.passages().iter().map(|unit| unit.text().split(' ').count()).collect();
        assert_eq!(lengths, [72, 18]);

        let fitting = format!(
            "{} and eight words more to make it eighty.",
            [sentence; 8].join(" ")
        );
        assert_eq!(
            Atoms::new(&fitting).units(&[1]).unwrap().passages().len(),
            1
        );
    }

    #[test]
    fn an_identity_forgives_a_blank_and_nothing_else() {
        let identity = Identity::new("  i  went\tto\r\nthe \u{b}\u{c} shop ");

        assert_eq!(identity, Identity::new("i went to the shop"));
        assert_eq!(identity.hash(), Identity::new("i went to the shop").hash());
        assert_ne!(identity, Identity::new("I went to the shop"));
        assert_ne!(identity, Identity::new("i went to the shop."));
        assert_ne!(Identity::new("a b"), Identity::new("a\u{a0}b"));
    }

    #[test]
    fn an_identity_is_stored_as_the_sha_256_of_its_words() {
        let hash = Identity::new(" abc ").hash();

        let hex: String = hash.bytes().iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(IdentityHash::held(*hash.bytes()), hash);
        assert_eq!(format!("{hash:?}"), "IdentityHash(..)");
    }

    #[test]
    fn no_word_of_a_page_is_printed() {
        let passage = Passage::new(4, "Big task".to_owned());

        assert_eq!(format!("{passage:?}"), "Passage(4..12)");
        assert_eq!(
            format!("{:?}", Identity::new("Big  task")),
            "Identity(8 bytes)"
        );
    }
}
