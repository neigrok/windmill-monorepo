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
    // Whether the other side's text already has the word this side put in.
    told: Vec<bool>,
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
            told: vec![false; kept.len()],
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

    // Where this text has the run whole at the hunk's place, from `first` on, a word of it put in there.
    pub fn find_run(&self, run: &[&str], hunk: &Hunk, first: usize) -> Option<usize> {
        let stands_before = |kept: &Option<usize>| kept.is_some_and(|at| at < hunk.base.start);
        let stands_after = |kept: &Option<usize>| kept.is_some_and(|at| at >= hunk.base.end);
        let left = self.kept.iter().rposition(stands_before);
        let right = self.kept.iter().position(stands_after).unwrap_or(self.kept.len());
        let reaches_left = left.map_or(0, |left| (left + 1).saturating_sub(run.len()));

        (first.max(reaches_left)..=right).find(|start| {
            let stretch = *start..start + run.len();
            let is_whole = self.words.words().get(stretch.clone()) == Some(run);
            is_whole
                && !self.told[stretch.clone()].contains(&true)
                && self.kept[stretch].contains(&None)
        })
    }

    // A run the other text already has is told there, by words that then all count as put in by the other.
    pub fn tell_once(&mut self, other: &mut Edit<'a>) {
        let mut first = 0;
        for hunk in self.hunks() {
            let run = &self.words.words()[hunk.words()];
            if run.is_empty() {
                continue;
            }

            let Some(start) = other.find_run(run, &hunk, first) else {
                continue;
            };
            first = start + run.len();
            other.kept[start..first].fill(None);
            self.told[hunk.words()].fill(true);
        }
    }

    // The words a hunk puts into the result.
    pub fn put(&self, hunk: &Hunk) -> impl Iterator<Item = usize> + '_ {
        hunk.words().filter(|index| !self.told[*index])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_the_other_text_has_whole_is_told_there_and_takes_the_kept_words_within_it() {
        let base = Words::new("tea cake");
        let mut head = Edit::new(Side::Head, &base, "had tea late cake");
        let mut mine = Edit::new(Side::Mine, &base, "tea had tea late cake");

        mine.tell_once(&mut head);

        assert_eq!(mine.told, [false, true, true, true, false]);
        assert_eq!(head.hunks(), [Hunk::new(Side::Head, 0..1, 0..3).unwrap()]);
    }
}
