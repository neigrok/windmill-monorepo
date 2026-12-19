use sync_core::id::AccountId;

use crate::ports::store::{AccountState, Batch};

// What an account holds as a link asks before dropping it, and so whether the link may fence it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Footprint {
    Holds,
    Empty,
}

impl Footprint {
    // A scope it owns, alive or dead, a replica or a request is data a link would erase with the account.
    pub fn new(holds_scopes: bool, holds_replicas: bool, holds_requests: bool) -> Self {
        if holds_scopes || holds_replicas || holds_requests {
            return Self::Holds;
        }

        Self::Empty
    }

    pub fn holds(self) -> bool {
        match self {
            Self::Holds => true,
            Self::Empty => false,
        }
    }

    // The fence over an open account found empty; a fenced or erased one opens no write already, one holding data stays.
    pub fn fence(self, account: &AccountId, state: AccountState) -> Batch {
        let mut batch = Batch::new();
        match (self, state) {
            (Self::Empty, AccountState::Open) => batch.fence_account(account.clone()),
            (Self::Holds, AccountState::Open | AccountState::Fenced | AccountState::Erased)
            | (Self::Empty, AccountState::Fenced | AccountState::Erased) => {}
        }
        batch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::store::FenceWrite;

    #[test]
    fn only_an_open_account_holding_no_scope_replica_or_request_is_fenced() {
        let john = AccountId::new("John Doe").unwrap();

        let asked = [
            (Footprint::new(false, false, false), AccountState::Open),
            (Footprint::new(true, false, false), AccountState::Open),
            (Footprint::new(false, true, false), AccountState::Open),
            (Footprint::new(false, false, true), AccountState::Open),
            (Footprint::new(false, false, false), AccountState::Fenced),
            (Footprint::new(false, false, false), AccountState::Erased),
        ];

        let answered: Vec<(bool, Vec<FenceWrite>)> = asked
            .iter()
            .map(|(footprint, state)| {
                let batch = footprint.fence(&john, *state);
                (
                    footprint.holds(),
                    batch.fences().values().copied().collect(),
                )
            })
            .collect();
        assert_eq!(
            answered,
            [
                (false, vec![FenceWrite::Raise]),
                (true, vec![]),
                (true, vec![]),
                (true, vec![]),
                (false, vec![]),
                (false, vec![]),
            ]
        );
    }
}
