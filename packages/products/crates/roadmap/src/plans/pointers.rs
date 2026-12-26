use crate::account::Account;
use crate::errors::PlanError;
use crate::ids::{StepId, TreeId};
use crate::intent::{PointerRegister, Write};
use crate::records::{Life, Pointer};
use crate::rules::step_writes::StepWrites;
use crate::time::RecordStamp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    Tree(TreeId),
    Nothing,
}

impl Opens {
    pub fn tree(self) -> Option<TreeId> {
        match self {
            Opens::Tree(tree) => Some(tree),
            Opens::Nothing => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentPointer {
    row: Option<usize>,
    step: StepId,
    opens: Opens,
}

impl SentPointer {
    pub fn new(row: Option<usize>, step: StepId, opens: Opens) -> SentPointer {
        SentPointer { row, step, opens }
    }

    pub fn row(&self) -> Option<usize> {
        self.row
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn opens(&self) -> Opens {
        self.opens
    }

    pub fn pointer_write(&self, held: Option<&Pointer>) -> Option<Write<Pointer>> {
        let present = held.filter(|pointer| pointer.present());

        match (self.opens, present) {
            (Opens::Nothing, None) => None,
            (Opens::Nothing, Some(pointer)) => {
                let cleared = pointer.clone().with_present(false);
                Some(Write::new(cleared, &[PointerRegister::Life]))
            }
            (Opens::Tree(target), Some(pointer)) if pointer.opens() == target => None,
            (Opens::Tree(target), Some(_) | None) => {
                let opened = Pointer::new(self.step.clone(), target, RecordStamp::Unstamped);
                Some(Write::new(
                    opened,
                    &[PointerRegister::Life, PointerRegister::Opens],
                ))
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SentPointers {
    sent: Vec<SentPointer>,
}

impl SentPointers {
    pub fn add(&mut self, sent: SentPointer) {
        self.sent.push(sent);
    }

    pub fn refuse_foreign(&self, account: &Account, tree: TreeId) -> Result<(), PlanError> {
        for sent in &self.sent {
            let Some(target) = sent.opens().tree() else {
                continue;
            };
            if account.owned_subtree(tree, sent.step()).is_some() {
                continue;
            }

            if !account.standing(target).stands() {
                return Err(PlanError::OpensNotYours {
                    row: sent.row(),
                    opens: target,
                });
            }
        }

        Ok(())
    }

    pub fn refused(&self, account: &Account, tree: TreeId) -> Vec<StepId> {
        let step_writes = StepWrites::new(account, tree);

        self.sent
            .iter()
            .filter(|sent| step_writes.refuse_pointer(sent.step(), sent.opens().tree()).is_err())
            .map(|sent| sent.step().clone())
            .collect()
    }

    pub fn pointer_writes(&self, account: &Account, tree: TreeId) -> Vec<Write<Pointer>> {
        let roadmap = account.roadmap(tree);

        self.sent
            .iter()
            .filter(|sent| account.owned_subtree(tree, sent.step()).is_none())
            .filter_map(|sent| {
                let held = roadmap.and_then(|roadmap| roadmap.pointer(sent.step()));
                sent.pointer_write(held)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sent_pointer_writes_only_what_differs_from_the_pointer_held() {
        let big_task = StepId::new("Big task").unwrap();
        let opened = TreeId::new("t_0000000000000002").unwrap();
        let other = TreeId::new("t_0000000000000003").unwrap();
        let held = Pointer::new(big_task.clone(), opened, RecordStamp::Unstamped);
        let cleared = held.clone().with_present(false);
        let sent = |opens: Opens| SentPointer::new(Some(0), big_task.clone(), opens);

        let written = [
            sent(Opens::Nothing).pointer_write(None),
            sent(Opens::Nothing).pointer_write(Some(&cleared)),
            sent(Opens::Tree(opened)).pointer_write(Some(&held)),
            sent(Opens::Nothing).pointer_write(Some(&held)),
            sent(Opens::Tree(other)).pointer_write(Some(&held)),
            sent(Opens::Tree(opened)).pointer_write(Some(&cleared)),
        ]
        .map(|write| {
            write.map(|write| {
                let registers: Vec<PointerRegister> = write.registers().iter().copied().collect();
                (write.record().opens(), write.record().present(), registers)
            })
        });

        assert_eq!(
            written,
            [
                None,
                None,
                None,
                Some((opened, false, vec![PointerRegister::Life])),
                Some((
                    other,
                    true,
                    vec![PointerRegister::Life, PointerRegister::Opens]
                )),
                Some((
                    opened,
                    true,
                    vec![PointerRegister::Life, PointerRegister::Opens]
                )),
            ]
        );
    }
}
