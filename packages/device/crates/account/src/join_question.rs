use std::collections::BTreeMap;

use sync_core::id::ProductName;
use sync_replica::lineage::signed_out_work::SignedOutWork;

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
