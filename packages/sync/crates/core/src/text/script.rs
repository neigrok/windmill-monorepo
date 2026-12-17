use std::iter;

use crate::errors::ScriptError;
use crate::limits::MERGE_WORK_CELLS;
use crate::text::tokens::{Token, Tokens};

// Work an edit script may take, (from tokens + 1) × (to tokens + 1) cells within MERGE_WORK_CELLS.
pub struct ScriptWork<'t, 'a> {
    from: &'t Tokens<'a>,
    to: &'t Tokens<'a>,
}

impl<'t, 'a> ScriptWork<'t, 'a> {
    pub const MAX_CELLS: u64 = MERGE_WORK_CELLS as u64;

    pub fn new(from: &'t Tokens<'a>, to: &'t Tokens<'a>) -> Result<Self, ScriptError> {
        let from_position_count = from.tokens().len() as u64 + 1;
        let to_position_count = to.tokens().len() as u64 + 1;
        let cells = from_position_count.saturating_mul(to_position_count);
        if cells > Self::MAX_CELLS {
            return Err(ScriptError::OverWorkBound {
                cells,
                max: Self::MAX_CELLS,
            });
        }

        Ok(Self { from, to })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Keep,
    Delete,
    Insert,
}

impl Op {
    pub fn name(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Delete => "delete",
            Self::Insert => "insert",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step<'a> {
    op: Op,
    token: Token<'a>,
}

impl<'a> Step<'a> {
    pub fn new(op: Op, token: Token<'a>) -> Self {
        Self { op, token }
    }

    pub fn op(&self) -> Op {
        self.op
    }

    pub fn token(&self) -> Token<'a> {
        self.token
    }
}

// Which edit of the base a hunk belongs to: the stored head's, or the write's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Head,
    Mine,
}

// One side's maximal run of deletions and insertions: the base range [start, end) and what replaces it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk<'a> {
    side: Side,
    start: usize,
    end: usize,
    inserted: Vec<Token<'a>>,
}

impl<'a> Hunk<'a> {
    pub(crate) fn new(side: Side, start: usize) -> Self {
        Self {
            side,
            start,
            end: start,
            inserted: Vec::new(),
        }
    }

    // The hunk takes the next base token into its range.
    pub(crate) fn delete(&mut self) {
        self.end += 1;
    }

    pub(crate) fn insert(&mut self, token: Token<'a>) {
        self.inserted.push(token);
    }

    pub fn side(&self) -> Side {
        self.side
    }

    pub fn start(&self) -> usize {
        self.start
    }

    pub fn end(&self) -> usize {
        self.end
    }

    pub fn inserted(&self) -> &[Token<'a>] {
        &self.inserted
    }

    pub fn is_whitespace_only(&self, base: &Tokens<'_>) -> bool {
        let deleted = &base.tokens()[self.start..self.end];
        deleted.iter().chain(&self.inserted).all(|token| token.is_whitespace())
    }
}

// The least shortest edit script under keep < delete < insert, traced on demand from its distances.
pub struct EditScript<'t, 'a> {
    from: &'t Tokens<'a>,
    to: &'t Tokens<'a>,
    width: usize,
    distances: Vec<u32>,
}

impl<'t, 'a> EditScript<'t, 'a> {
    pub fn new(work: ScriptWork<'t, 'a>) -> Self {
        let from = work.from.tokens();
        let to = work.to.tokens();
        let mut script = Self {
            from: work.from,
            to: work.to,
            width: to.len() + 1,
            distances: vec![0; (from.len() + 1) * (to.len() + 1)],
        };

        for from_at in (0..=from.len()).rev() {
            for to_at in (0..=to.len()).rev() {
                let distance = match (from.get(from_at), to.get(to_at)) {
                    (None, _) => (to.len() - to_at) as u32,
                    (_, None) => (from.len() - from_at) as u32,
                    (Some(ours), Some(theirs)) if ours == theirs => {
                        script.distance(from_at + 1, to_at + 1)
                    }
                    (Some(_), Some(_)) => {
                        let after_delete = script.distance(from_at + 1, to_at);
                        let after_insert = script.distance(from_at, to_at + 1);
                        1 + after_delete.min(after_insert)
                    }
                };
                script.distances[from_at * script.width + to_at] = distance;
            }
        }

        script
    }

    // The fewest edits that turn from[from_at..] into to[to_at..].
    pub fn distance(&self, from_at: usize, to_at: usize) -> u32 {
        self.distances[from_at * self.width + to_at]
    }

    // Keep an equal token, else delete when that stays on a shortest script, else insert.
    pub fn steps(&self) -> impl Iterator<Item = Step<'a>> + '_ {
        let from = self.from.tokens();
        let to = self.to.tokens();
        let mut from_at = 0;
        let mut to_at = 0;

        iter::from_fn(move || {
            let kept = from.get(from_at).filter(|token| to.get(to_at) == Some(*token));
            if let Some(token) = kept {
                from_at += 1;
                to_at += 1;
                return Some(Step::new(Op::Keep, *token));
            }

            let deleted = from
                .get(from_at)
                .filter(|_| self.distance(from_at + 1, to_at) + 1 == self.distance(from_at, to_at));
            if let Some(token) = deleted {
                from_at += 1;
                return Some(Step::new(Op::Delete, *token));
            }

            let token = to.get(to_at)?;
            to_at += 1;
            Some(Step::new(Op::Insert, *token))
        })
    }

    // The script's hunks as one side's, built as the trace goes, with no steps kept.
    pub fn hunks(&self, side: Side) -> Vec<Hunk<'a>> {
        let mut hunks = Vec::new();
        let mut open: Option<Hunk<'a>> = None;
        let mut position = 0;
        for step in self.steps() {
            match step.op() {
                Op::Keep => {
                    hunks.extend(open.take());
                    position += 1;
                }
                Op::Delete => {
                    open.get_or_insert_with(|| Hunk::new(side, position)).delete();
                    position += 1;
                }
                Op::Insert => {
                    open.get_or_insert_with(|| Hunk::new(side, position)).insert(step.token());
                }
            }
        }

        hunks.extend(open);
        hunks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_keeps_the_earliest_match_and_deletes_what_is_left_once_the_target_runs_out() {
        let from = Tokens::new("Big task Big task");
        let to = Tokens::new("Big task");

        let script = EditScript::new(ScriptWork::new(&from, &to).unwrap());

        let steps: Vec<(&str, &str)> =
            script.steps().map(|step| (step.op().name(), step.token().text())).collect();
        assert_eq!(
            steps,
            [
                ("keep", "Big"),
                ("keep", " "),
                ("keep", "task"),
                ("delete", " "),
                ("delete", "Big"),
                ("delete", " "),
                ("delete", "task"),
            ]
        );
    }
}
