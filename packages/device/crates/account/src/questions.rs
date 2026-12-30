use std::collections::BTreeMap;

use sync_core::id::ProductName;
use sync_replica::lineage::signed_out_work::SignedOutWork;
use sync_replica::lineage::unsent_work::UnsentWork;

// What one store holds of a person's that a change of account may cost them, or that joins the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountedWork {
    product: ProductName,
    // How many records it makes or changes, by their type.
    records: BTreeMap<Box<str>, u64>,
    // How many texts were typed and are in no record.
    drafts: usize,
}

impl CountedWork {
    pub fn new(work: &SignedOutWork, drafts: usize) -> CountedWork {
        CountedWork {
            product: work.product().clone(),
            records: work.count().by_type().clone(),
            drafts,
        }
    }

    pub fn product(&self) -> &ProductName {
        &self.product
    }

    pub fn records(&self) -> &BTreeMap<Box<str>, u64> {
        &self.records
    }

    pub fn drafts(&self) -> usize {
        self.drafts
    }
}

// The one question of a sign-in, whatever the phone holds: the work of every store whose service knows records of the account, and that which joins either way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinQuestion {
    asked: Vec<CountedWork>,
    joining: Vec<CountedWork>,
}

impl JoinQuestion {
    pub fn new(asked: Vec<CountedWork>, joining: Vec<CountedWork>) -> JoinQuestion {
        JoinQuestion { asked, joining }
    }

    pub fn asked(&self) -> &[CountedWork] {
        &self.asked
    }

    pub fn joining(&self) -> &[CountedWork] {
        &self.joining
    }
}

// What one store holds that its service may not have, as its account leaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsentCount {
    product: ProductName,
    changes: u64,
    refused: u64,
    // How many texts were typed and are in no record.
    drafts: usize,
}

impl UnsentCount {
    pub fn new(product: &ProductName, work: &UnsentWork, drafts: usize) -> UnsentCount {
        UnsentCount {
            product: product.clone(),
            changes: work.queued(),
            refused: work.refused(),
            drafts,
        }
    }

    pub fn product(&self) -> &ProductName {
        &self.product
    }

    // How many changes wait for the service, those among them that it was sent and did not answer.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    // How many changes it refused, whose words stand nowhere else.
    pub fn refused(&self) -> u64 {
        self.refused
    }

    pub fn drafts(&self) -> usize {
        self.drafts
    }
}

// The one question of a sign-out: whether the account leaves, and what becomes of the work of every store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignOutQuestion {
    unsent: Vec<UnsentCount>,
}

impl SignOutQuestion {
    pub fn new(unsent: Vec<UnsentCount>) -> SignOutQuestion {
        SignOutQuestion { unsent }
    }

    pub fn unsent(&self) -> &[UnsentCount] {
        &self.unsent
    }
}

// What a person reads before they delete the account: what goes from this phone with it, and no sign-in brings back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletionQuestion {
    unsent: Vec<UnsentCount>,
    // A store that did not open was set aside, and it may hold what somebody else here has not sent.
    has_set_aside: bool,
}

impl DeletionQuestion {
    pub fn new(unsent: Vec<UnsentCount>, has_set_aside: bool) -> DeletionQuestion {
        DeletionQuestion {
            unsent,
            has_set_aside,
        }
    }

    pub fn unsent(&self) -> &[UnsentCount] {
        &self.unsent
    }

    pub fn has_set_aside(&self) -> bool {
        self.has_set_aside
    }

    // Whether what was typed is the address of the account, however it is written.
    pub fn is_confirmed(typed: &str, email: &str) -> bool {
        !email.is_empty() && typed.trim().to_lowercase() == email.to_lowercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deletion_is_confirmed_by_the_whole_address_of_the_account_however_it_is_written() {
        let email = "John.Doe@example.com";
        for typed in ["John.Doe@example.com", " john.doe@EXAMPLE.com\n"] {
            assert!(DeletionQuestion::is_confirmed(typed, email), "{typed}");
        }
        for typed in [
            "",
            "john.doe@example",
            "jane.doe@example.com",
            "john. doe@example.com",
        ] {
            assert!(!DeletionQuestion::is_confirmed(typed, email), "{typed}");
        }

        // Nobody confirms the deletion of an account whose address is not known.
        assert!(!DeletionQuestion::is_confirmed("", ""));
        assert!(!DeletionQuestion::is_confirmed(" ", ""));
    }
}
