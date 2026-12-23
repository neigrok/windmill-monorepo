use std::iter;

use crate::limits::MERGE_WORK_CELLS;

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
    word: &'a str,
}

impl<'a> Step<'a> {
    pub fn new(op: Op, word: &'a str) -> Self {
        Self { op, word }
    }

    pub fn op(&self) -> Op {
        self.op
    }

    pub fn word(&self) -> &'a str {
        self.word
    }
}

// The least shortest script under keep < delete < insert, traced from its distances.
pub struct LeastScript<'t, 'a> {
    from: &'t [&'a str],
    to: &'t [&'a str],
    width: usize,
    distances: Vec<u32>,
}

impl<'t, 'a> LeastScript<'t, 'a> {
    // None where its (from + 1) × (to + 1) cells are over MERGE_WORK_CELLS, before any work is done.
    pub fn new(from: &'t [&'a str], to: &'t [&'a str]) -> Option<Self> {
        let width = to.len() + 1;
        let cells = width.saturating_mul(from.len() + 1);
        if cells > MERGE_WORK_CELLS {
            return None;
        }

        let mut script = Self {
            from,
            to,
            width,
            distances: vec![0; cells],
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
        Some(script)
    }

    // The fewest edits that turn from[from_at..] into to[to_at..].
    pub fn distance(&self, from_at: usize, to_at: usize) -> u32 {
        self.distances[from_at * self.width + to_at]
    }

    // Keep an equal word, else delete when that stays on a shortest script, else insert.
    pub fn steps(&self) -> impl Iterator<Item = Step<'a>> + '_ {
        let mut from_at = 0;
        let mut to_at = 0;

        iter::from_fn(move || {
            let ours = self.from.get(from_at);
            let theirs = self.to.get(to_at);
            if let Some(word) = ours.filter(|word| theirs == Some(*word)) {
                from_at += 1;
                to_at += 1;
                return Some(Step::new(Op::Keep, word));
            }

            let deleted = ours
                .filter(|_| self.distance(from_at + 1, to_at) + 1 == self.distance(from_at, to_at));
            if let Some(word) = deleted {
                from_at += 1;
                return Some(Step::new(Op::Delete, word));
            }

            let word = theirs?;
            to_at += 1;
            Some(Step::new(Op::Insert, word))
        })
    }
}

// From one text's words to another's: the common ends stay, between them the least script, or all gives way past its bound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditScript<'a>(Vec<Step<'a>>);

impl<'a> EditScript<'a> {
    pub fn new(from: &[&'a str], to: &[&'a str]) -> Self {
        let beginning = from.iter().zip(to).take_while(|(ours, theirs)| ours == theirs).count();
        let (kept_first, from) = from.split_at(beginning);
        let to = &to[beginning..];

        let same_from_the_end = |(ours, theirs): &(&&str, &&str)| ours == theirs;
        let end = from.iter().rev().zip(to.iter().rev()).take_while(same_from_the_end).count();
        let (from, kept_last) = from.split_at(from.len() - end);
        let to = &to[..to.len() - end];

        let mut steps = Vec::with_capacity(beginning + from.len() + to.len() + end);
        steps.extend(kept_first.iter().map(|word| Step::new(Op::Keep, word)));
        match LeastScript::new(from, to) {
            Some(least) => steps.extend(least.steps()),
            None => {
                steps.extend(from.iter().map(|word| Step::new(Op::Delete, word)));
                steps.extend(to.iter().map(|word| Step::new(Op::Insert, word)));
            }
        }
        steps.extend(kept_last.iter().map(|word| Step::new(Op::Keep, word)));
        Self(steps)
    }

    pub fn steps(&self) -> &[Step<'a>] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_keeps_the_common_ends_and_between_them_the_earliest_match() {
        let from = ["Big", "task", "for", "John", "today"];
        let to = ["Big", "job", "for", "for", "Jane", "today"];

        let script = EditScript::new(&from, &to);

        let steps: Vec<(&str, &str)> =
            script.steps().iter().map(|step| (step.op().name(), step.word())).collect();
        assert_eq!(
            steps,
            [
                ("keep", "Big"),
                ("delete", "task"),
                ("insert", "job"),
                ("keep", "for"),
                ("delete", "John"),
                ("insert", "for"),
                ("insert", "Jane"),
                ("keep", "today"),
            ]
        );
    }

    #[test]
    fn a_least_script_is_none_one_word_past_its_bound() {
        let within = vec!["a"; 2_047];
        let past = vec!["a"; 2_048];

        assert!(LeastScript::new(&within, &within).is_some());
        assert!(LeastScript::new(&within, &past).is_none());
    }
}
