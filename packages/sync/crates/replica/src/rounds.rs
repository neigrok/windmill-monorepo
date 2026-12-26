use crate::errors::NothingNew;

// The rounds of one transaction, which its host counts: every selection it was asked for, in that host's form, so that a round which asks for nothing new ends it.
pub struct Rounds<S> {
    call: &'static str,
    asked: Vec<S>,
    count: usize,
}

impl<S: Clone + PartialEq> Rounds<S> {
    pub fn new(call: &'static str) -> Self {
        Self {
            call,
            asked: Vec::new(),
            count: 0,
        }
    }

    // The round a `Lacks` opens. One that names nothing no earlier round was asked for would be loaded and asked again for ever.
    pub fn open(&mut self, lacked: &[S]) -> Result<(), NothingNew> {
        self.count += 1;

        let new: Vec<&S> =
            lacked.iter().filter(|selection| !self.asked.contains(selection)).collect();
        if new.is_empty() {
            return Err(NothingNew::new(self.call, self.count));
        }

        self.asked.extend(new.into_iter().cloned());
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.count
    }
}
