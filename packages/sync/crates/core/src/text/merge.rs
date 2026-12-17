use std::borrow::Cow;

use crate::delta::{TextBase, TextWrite};
use crate::errors::MergeError;
use crate::record::Text;
use crate::text::diff3::Diff3;
use crate::text::tokens::Tokens;

// A text write merged into the stored text: its base, the text and the merged flag to store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedText<'a> {
    text: Cow<'a, str>,
    base_text: &'a str,
    conflict: bool,
    merged: bool,
}

impl<'a> MergedText<'a> {
    // `base_revision`: the kept superseded head at the write's base rev, if the field keeps one.
    pub fn new(
        stored: &'a Text,
        write: &'a TextWrite,
        base_revision: Option<&'a str>,
    ) -> Result<Self, MergeError> {
        let head = Tokens::new(stored.text());
        let mine = Tokens::new(write.text());
        let base_text = match write.base() {
            TextBase::Rev(rev) if *rev == stored.rev() => head.text(),
            TextBase::Rev(rev) => {
                let base_unknown = MergeError::BaseUnknown {
                    rev: rev.get(),
                    head_rev: stored.rev().get(),
                };
                base_revision.ok_or(base_unknown)?
            }
            TextBase::Text(text) if text.is_empty() && mine.extends(&head) => head.text(),
            TextBase::Text(text) if text.is_empty() && head.extends(&mine) => mine.text(),
            TextBase::Text(text) => text,
        };

        let outcome = |text: Cow<'a, str>, conflict: bool| Self {
            text,
            base_text,
            conflict,
            merged: conflict || (stored.merged() && base_text != stored.text()),
        };

        if mine.text() == head.text() {
            return Ok(outcome(Cow::Borrowed(head.text()), false));
        }

        if base_text == head.text() {
            return Ok(outcome(Cow::Borrowed(mine.text()), false));
        }

        if base_text == mine.text() {
            return Ok(outcome(Cow::Borrowed(head.text()), false));
        }

        let base = Tokens::new(base_text);
        let diff3 = Diff3::new(&base, &head, &mine);
        let conflict = diff3.conflict();
        Ok(outcome(Cow::Owned(diff3.into_text()), conflict))
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn base_text(&self) -> &str {
        self.base_text
    }

    pub fn conflict(&self) -> bool {
        self.conflict
    }

    pub fn merged(&self) -> bool {
        self.merged
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seq::Seq;

    #[test]
    fn a_write_that_keeps_its_base_takes_the_head_however_long_the_texts() {
        let past = "a ".repeat(1_024);
        let head = format!("{past}head");
        let stored = Text::new(&head, Seq::new(7).unwrap(), false);
        let write = TextWrite::new(&past, TextBase::Rev(Seq::new(6).unwrap()));

        let merged = MergedText::new(&stored, &write, Some(&past)).unwrap();

        assert_eq!((merged.text(), merged.conflict()), (head.as_str(), false));
    }

    #[test]
    fn a_write_from_an_empty_base_keeps_whichever_text_extends_the_other() {
        let stored = Text::new("Big task", Seq::new(7).unwrap(), false);
        let longer = TextWrite::new("Big task list", TextBase::Text("".into()));
        let shorter = TextWrite::new("Big", TextBase::Text("".into()));

        let merged = [&longer, &shorter].map(|write| {
            let merged = MergedText::new(&stored, write, None).unwrap();
            (merged.text().to_string(), merged.conflict())
        });

        assert_eq!(
            merged,
            [
                ("Big task list".to_string(), false),
                ("Big task".to_string(), false),
            ]
        );
    }
}
