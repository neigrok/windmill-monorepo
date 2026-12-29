use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::debt::Debt;
use crate::version::Version;

// An account that was erased here and is still to be unbound from every subscription in the ledger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwedUnbind {
    account: AccountId,
    debt: Debt,
    version: Version,
}

impl OwedUnbind {
    pub fn stored(account: AccountId, debt: Debt, version: Version) -> Self {
        Self {
            account,
            debt,
            version,
        }
    }

    pub fn account(&self) -> AccountId {
        self.account
    }

    pub fn debt(&self) -> &Debt {
        &self.debt
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn refused(self, now: EpochMillis) -> Self {
        Self {
            debt: self.debt.after_attempt(now),
            ..self
        }
    }
}
