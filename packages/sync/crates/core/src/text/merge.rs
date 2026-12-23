use crate::delta::{TextBase, TextWrite};
use crate::errors::MergeError;
use crate::record::Text;
use crate::text::diff3::Diff3;

// A text write merged into the stored text: its base, the text and the merged flag to store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedText<'a> {
    diff3: Diff3,
    base_text: &'a str,
    merged: bool,
}

impl<'a> MergedText<'a> {
    // `base_revision`: the kept superseded head at the write's base rev, if the field keeps one.
    pub fn new(
        stored: &'a Text,
        write: &'a TextWrite,
        base_revision: Option<&'a str>,
    ) -> Result<Self, MergeError> {
        let base_text = match write.base() {
            TextBase::Rev(rev) if *rev == stored.rev() => stored.text(),
            TextBase::Rev(rev) => {
                let base_unknown = MergeError::BaseUnknown {
                    rev: rev.get(),
                    head_rev: stored.rev().get(),
                };
                base_revision.ok_or(base_unknown)?
            }
            TextBase::Text(text) => text,
        };

        let diff3 = Diff3::new(base_text, stored.text(), write.text());
        let merged = diff3.conflict() || (stored.merged() && base_text != stored.text());
        Ok(Self {
            diff3,
            base_text,
            merged,
        })
    }

    pub fn text(&self) -> &str {
        self.diff3.text()
    }

    pub fn base_text(&self) -> &str {
        self.base_text
    }

    pub fn conflict(&self) -> bool {
        self.diff3.conflict()
    }

    pub fn merged(&self) -> bool {
        self.merged
    }
}
