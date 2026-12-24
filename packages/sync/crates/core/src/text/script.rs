use std::iter;

use crate::limits::MERGE_CHANGES;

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

// The least shortest script under keep < delete < insert, traced from what the ends of both texts can keep.
pub struct LeastScript<'t, 'a> {
    from: &'t [&'a str],
    to: &'t [&'a str],
    // By a number of changes, then by the deletes among them: the most words the two ends keep.
    ends: Vec<Vec<usize>>,
    deletes: usize,
}

impl<'t, 'a> LeastScript<'t, 'a> {
    // None where it takes more than MERGE_CHANGES changes.
    pub fn new(from: &'t [&'a str], to: &'t [&'a str]) -> Option<Self> {
        let mut ends: Vec<Vec<usize>> = Vec::new();
        for changes in 0..=MERGE_CHANGES {
            let mut row = vec![0; changes + 1];
            if let Some(fewer) = ends.last() {
                row[..changes].copy_from_slice(fewer);
                for (kept, after_delete) in row[1..].iter_mut().zip(fewer) {
                    *kept = (*kept).max(*after_delete);
                }
            }

            for (deletes, kept) in row.iter_mut().enumerate() {
                let inserts = changes - deletes;
                let from_rest = &from[..from.len().saturating_sub(*kept + deletes)];
                let to_rest = &to[..to.len().saturating_sub(*kept + inserts)];
                let next_words = from_rest.iter().rev().zip(to_rest.iter().rev());
                *kept += next_words.take_while(|(ours, theirs)| ours == theirs).count();
            }

            let whole = row.iter().enumerate().position(|(deletes, kept)| {
                kept + deletes >= from.len() && kept + changes - deletes >= to.len()
            });
            ends.push(row);
            if let Some(deletes) = whole {
                return Some(Self {
                    from,
                    to,
                    ends,
                    deletes,
                });
            }
        }
        None
    }

    // Keep an equal word, else delete where a shortest script does, else insert.
    pub fn steps(&self) -> impl Iterator<Item = Step<'a>> + '_ {
        let mut from = self.from.iter().peekable();
        let mut to = self.to.iter().peekable();
        let mut changes = self.ends.len() - 1;
        let mut deletes = self.deletes;
        let mut kept = self.ends[changes][deletes];

        iter::from_fn(move || {
            if let Some(word) = from.next_if(|word| to.peek() == Some(word)) {
                to.next();
                kept -= 1;
                return Some(Step::new(Op::Keep, word));
            }

            changes = changes.checked_sub(1)?;
            let after_delete = deletes.checked_sub(1);
            if let Some(fewer) = after_delete.filter(|fewer| self.ends[changes][*fewer] >= kept) {
                deletes = fewer;
                return from.next().map(|word| Step::new(Op::Delete, word));
            }

            to.next().map(|word| Step::new(Op::Insert, word))
        })
    }
}

// From one text's words to another's: the common ends stay, between them runs the least script, or all gives way.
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
    fn a_least_script_is_none_one_change_past_its_bound() {
        let from = vec!["a"; 1_024];
        let within = vec!["b"; 1_024];
        let past = vec!["b"; 1_025];

        assert!(LeastScript::new(&from, &within).is_some());
        assert!(LeastScript::new(&from, &past).is_none());
    }
}
