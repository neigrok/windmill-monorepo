use std::ops::Range;

use crate::text::script::{EditScript, Op};
use crate::text::tokens::Words;

// Which edit of the base a word belongs to: the stored head's, or the write's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Head,
    Mine,
}

// A maximal run of changes: the base words of one range gave way to the side's words of another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    side: Side,
    base: Range<usize>,
    words: Range<usize>,
}

impl Hunk {
    // None where nothing gave way and nothing was put in.
    pub fn new(side: Side, base: Range<usize>, words: Range<usize>) -> Option<Self> {
        let changes = !base.is_empty() || !words.is_empty();
        changes.then_some(Self { side, base, words })
    }

    pub fn side(&self) -> Side {
        self.side
    }

    pub fn base(&self) -> Range<usize> {
        self.base.clone()
    }

    pub fn words(&self) -> Range<usize> {
        self.words.clone()
    }
}

// One side's edit of the base, word by word of its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit<'a> {
    side: Side,
    base_count: usize,
    words: Words<'a>,
    // The base word each word stands for, none where the side put it in.
    kept: Vec<Option<usize>>,
}

impl<'a> Edit<'a> {
    pub fn new(side: Side, base: &Words<'a>, text: &'a str) -> Self {
        let words = Words::new(text);
        let mut kept = Vec::with_capacity(words.words().len());
        let mut position = 0;
        for step in EditScript::new(base.words(), words.words()).steps() {
            match step.op() {
                Op::Keep => {
                    kept.push(Some(position));
                    position += 1;
                }
                Op::Delete => position += 1,
                Op::Insert => kept.push(None),
            }
        }

        Self {
            side,
            base_count: base.words().len(),
            words,
            kept,
        }
    }

    pub fn words(&self) -> &Words<'a> {
        &self.words
    }

    // The words that stand for a base word: its position, then theirs.
    pub fn kept(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let kept = self.kept.iter().enumerate();
        kept.filter_map(|(index, position)| position.map(|position| (position, index)))
    }

    pub fn hunks(&self) -> Vec<Hunk> {
        let mut hunks = Vec::new();
        let mut base_start = 0;
        let mut word_start = 0;
        for (position, index) in self.kept() {
            hunks.extend(Hunk::new(
                self.side,
                base_start..position,
                word_start..index,
            ));
            base_start = position + 1;
            word_start = index + 1;
        }

        let base_rest = base_start..self.base_count;
        hunks.extend(Hunk::new(self.side, base_rest, word_start..self.kept.len()));
        hunks
    }
}
