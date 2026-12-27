use crate::errors::NothingNew;

// The rounds of one transaction, which its host counts: every selection it was asked for, in that host's form, whether it minted and how many bytes it drew, so that a round which asks for nothing new ends it.
pub struct Rounds<S> {
    call: &'static str,
    asked: Vec<S>,
    minted: bool,
    drawn: usize,
    count: usize,
}

impl<S: Clone + PartialEq> Rounds<S> {
    pub fn new(call: &'static str) -> Self {
        Self {
            call,
            asked: Vec::new(),
            minted: false,
            drawn: 0,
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

    // The round of a `Lacks` that names ids. A decision names all it lacks at once, when every row is in, so one that names ids again was handed them and did not take them.
    pub fn mint(&mut self) -> Result<(), NothingNew> {
        self.count += 1;

        if self.minted {
            return Err(NothingNew::new(self.call, self.count));
        }

        self.minted = true;
        Ok(())
    }

    // The round of a `Lacks` that wants so many random bytes in all, and how many of them its host has still to draw. One that wants no more than it was handed asks for nothing new.
    pub fn draw(&mut self, wanted: usize) -> Result<usize, NothingNew> {
        self.count += 1;

        if wanted <= self.drawn {
            return Err(NothingNew::new(self.call, self.count));
        }

        let more = wanted - self.drawn;
        self.drawn = wanted;
        Ok(more)
    }

    pub fn count(&self) -> usize {
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_that_asks_for_nothing_new_ends_its_transaction() {
        let mut rounds = Rounds::new("commit");

        assert_eq!(rounds.open(&["replicas"]), Ok(()));
        assert_eq!(rounds.open(&["replicas", "rows"]), Ok(()));
        assert_eq!(rounds.mint(), Ok(()));

        assert_eq!(rounds.open(&["rows"]), Err(NothingNew::new("commit", 4)));
        assert_eq!(rounds.mint(), Err(NothingNew::new("commit", 5)));
        assert_eq!(rounds.open(&["notices"]), Ok(()));
        assert_eq!(rounds.open(&[]), Err(NothingNew::new("commit", 7)));
        assert_eq!(rounds.draw(40), Ok(40));
        assert_eq!(rounds.draw(65), Ok(25));
        assert_eq!(rounds.draw(65), Err(NothingNew::new("commit", 10)));
        assert_eq!(rounds.count(), 10);
    }
}
