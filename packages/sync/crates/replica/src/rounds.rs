use crate::errors::NothingNew;
use crate::hooks::questions::Question;

// The rounds of one transaction, which its host counts: every selection it was asked for, in that host's form, whether it minted, how many bytes it drew and what it asked its products, so that a round which asks for nothing new ends it.
pub struct Rounds<S> {
    call: &'static str,
    asked: Vec<S>,
    minted: bool,
    drawn: usize,
    questions: Vec<Question>,
    count: usize,
}

impl<S: Clone + PartialEq> Rounds<S> {
    pub fn new(call: &'static str) -> Self {
        Self {
            call,
            asked: Vec::new(),
            minted: false,
            drawn: 0,
            questions: Vec::new(),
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

    // The round of a `Lacks` that asks a product's hook. One that asks what was asked before was answered and did not take it.
    pub fn ask(&mut self, question: &Question) -> Result<(), NothingNew> {
        self.count += 1;

        if self.questions.contains(question) {
            return Err(NothingNew::new(self.call, self.count));
        }

        self.questions.push(question.clone());
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.count
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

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
        assert_eq!(rounds.ask(&Question::PendingRows(BTreeMap::new())), Ok(()));
        assert_eq!(rounds.ask(&Question::EndingRows(BTreeMap::new())), Ok(()));
        assert_eq!(
            rounds.ask(&Question::PendingRows(BTreeMap::new())),
            Err(NothingNew::new("commit", 13))
        );
        assert_eq!(rounds.count(), 13);
    }
}
