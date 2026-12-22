use sync_core::id::AccountId;
use sync_core::seq::FenceOrder;

use crate::errors::FenceError;
use crate::ports::store::{AccountFence, AccountState, Footprint};

// A link's fence or its release, at the order the link drew: a later link draws a greater one.
pub struct FenceAsk {
    account: AccountId,
    order: FenceOrder,
}

// What a release came to: the fence lifted, its order kept as the mark where none stood, or nothing written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Released {
    Lifted(AccountFence),
    Recorded(AccountFence),
    Older { standing: FenceOrder },
    Already { kept: FenceOrder },
    Erased,
}

impl FenceAsk {
    pub fn new(account: AccountId, order: FenceOrder) -> Self {
        Self { account, order }
    }

    pub fn order(&self) -> FenceOrder {
        self.order
    }

    // Refused at or below the order kept; else kept at this order, standing over an empty open account or a fenced one.
    pub fn raise(
        &self,
        kept: Option<&AccountFence>,
        state: AccountState,
        footprint: Footprint,
    ) -> Result<Option<AccountFence>, FenceError> {
        match kept {
            Some(kept) if kept.order() >= self.order => {
                return Err(FenceError::Superseded {
                    sent: self.order,
                    kept: kept.order(),
                });
            }
            Some(_) | None => {}
        }

        let standing = match (state, footprint) {
            (AccountState::Open, Footprint::Empty)
            | (AccountState::Fenced, Footprint::Empty | Footprint::Holds) => true,
            (AccountState::Open, Footprint::Holds) => false,
            (AccountState::Erased, Footprint::Empty | Footprint::Holds) => return Ok(None),
        };

        let fence = AccountFence::new(self.account.clone(), self.order, standing);
        Ok(Some(fence))
    }

    // Lifts a standing fence of this order or an earlier one, and keeps this order as the mark a late fence meets.
    pub fn release(&self, kept: Option<&AccountFence>, state: AccountState) -> Released {
        let lifts = match (state, kept) {
            (AccountState::Erased, Some(_) | None) => return Released::Erased,
            (AccountState::Open | AccountState::Fenced, None) => false,
            (AccountState::Open | AccountState::Fenced, Some(kept)) if kept.is_standing() => {
                if self.order < kept.order() {
                    return Released::Older {
                        standing: kept.order(),
                    };
                }

                true
            }
            (AccountState::Open | AccountState::Fenced, Some(kept)) => {
                if self.order <= kept.order() {
                    return Released::Already { kept: kept.order() };
                }

                false
            }
        };

        let released = AccountFence::new(self.account.clone(), self.order, false);
        if lifts {
            return Released::Lifted(released);
        }

        Released::Recorded(released)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fence(order: u64, standing: bool) -> AccountFence {
        let john = AccountId::new("John Doe").unwrap();
        AccountFence::new(john, FenceOrder::new(order).unwrap(), standing)
    }

    fn ask(order: u64) -> FenceAsk {
        let john = AccountId::new("John Doe").unwrap();
        FenceAsk::new(john, FenceOrder::new(order).unwrap())
    }

    // `<order> standing|released`, nothing written, or the refusal's two orders.
    fn raised(raised: Result<Option<AccountFence>, FenceError>) -> String {
        match raised {
            Ok(Some(fence)) if fence.is_standing() => format!("{} standing", fence.order().get()),
            Ok(Some(fence)) => format!("{} released", fence.order().get()),
            Ok(None) => "nothing".to_string(),
            Err(FenceError::Superseded { sent, kept }) => {
                format!("superseded {} by {}", sent.get(), kept.get())
            }
            Err(FenceError::Store(fault)) => fault.to_string(),
        }
    }

    #[test]
    fn a_fence_stands_over_an_empty_or_fenced_account_under_its_order_and_none_at_or_below_the_kept_one_is_raised()
     {
        let asked = [
            ask(2).raise(None, AccountState::Open, Footprint::Empty),
            ask(2).raise(None, AccountState::Open, Footprint::Holds),
            ask(2).raise(Some(&fence(1, false)), AccountState::Open, Footprint::Empty),
            ask(2).raise(
                Some(&fence(1, true)),
                AccountState::Fenced,
                Footprint::Empty,
            ),
            ask(2).raise(None, AccountState::Erased, Footprint::Empty),
            ask(2).raise(Some(&fence(2, false)), AccountState::Open, Footprint::Empty),
            ask(2).raise(
                Some(&fence(3, true)),
                AccountState::Fenced,
                Footprint::Empty,
            ),
        ];

        let told: Vec<String> = asked.into_iter().map(raised).collect();
        assert_eq!(
            told,
            [
                "2 standing",
                "2 released",
                "2 standing",
                "2 standing",
                "nothing",
                "superseded 2 by 2",
                "superseded 2 by 3",
            ]
        );
    }

    #[test]
    fn a_release_lifts_a_fence_of_its_order_or_an_earlier_one_and_leaves_a_later_one_standing() {
        let released = [
            ask(2).release(Some(&fence(2, true)), AccountState::Fenced),
            ask(3).release(Some(&fence(2, true)), AccountState::Fenced),
            ask(1).release(Some(&fence(2, true)), AccountState::Fenced),
            ask(2).release(None, AccountState::Open),
            ask(3).release(Some(&fence(2, false)), AccountState::Open),
            ask(2).release(Some(&fence(2, false)), AccountState::Open),
            ask(1).release(Some(&fence(2, false)), AccountState::Open),
            ask(2).release(None, AccountState::Erased),
        ];

        assert_eq!(
            released,
            [
                Released::Lifted(fence(2, false)),
                Released::Lifted(fence(3, false)),
                Released::Older {
                    standing: FenceOrder::new(2).unwrap()
                },
                Released::Recorded(fence(2, false)),
                Released::Recorded(fence(3, false)),
                Released::Already {
                    kept: FenceOrder::new(2).unwrap()
                },
                Released::Already {
                    kept: FenceOrder::new(2).unwrap()
                },
                Released::Erased,
            ]
        );
    }
}
