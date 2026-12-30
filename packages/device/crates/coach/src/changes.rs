use std::mem;

// What is to be read again once an act of a turn was done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changes {
    // The words of an answer, which its conversation alone shows.
    AnswerText,
    // Anything else the product holds.
    Product,
}

// What a turn has written, or may have, for those who show it.
#[derive(Default)]
pub struct TurnChanges {
    is_product_changed: bool,
    text_writes: u32,
}

impl TurnChanges {
    pub fn note(&mut self, changes: Changes) {
        match changes {
            Changes::AnswerText => self.text_writes += 1,
            Changes::Product => self.is_product_changed = true,
        }
    }

    // Whether anything but the words of the answer was written since this was asked last.
    pub fn take_product_change(&mut self) -> bool {
        mem::take(&mut self.is_product_changed)
    }

    // How often the words of the answer were.
    pub fn text_writes(&self) -> u32 {
        self.text_writes
    }
}
