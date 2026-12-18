use crate::account::Account;
use crate::errors::PlanError;
use crate::ids::{AccountId, TreeId};
use crate::records::{Meta, Visibility};
use crate::roadmap::Roadmap;

// Who reads a roadmap: nobody signed in, or an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reader {
    Anonymous,
    Account(AccountId),
}

impl Reader {
    pub fn account(&self) -> Option<&AccountId> {
        match self {
            Reader::Anonymous => None,
            Reader::Account(account) => Some(account),
        }
    }

    pub fn owns(&self, owner: &AccountId) -> bool {
        match self {
            Reader::Anonymous => false,
            Reader::Account(account) => account == owner,
        }
    }

    // A roadmap is its owner's to read, and anyone's once its meta reaches the public.
    pub fn may_read(&self, owner: &AccountId, meta: Option<&Meta>) -> bool {
        let public = meta.is_some_and(|meta| meta.reach() == Visibility::Public);

        public || self.owns(owner)
    }

    // The roadmap where it stands and the reader may read it; to him there is no such tree otherwise.
    pub fn readable_roadmap<'a>(
        &self,
        account: &'a Account,
        tree: TreeId,
    ) -> Result<&'a Roadmap, PlanError> {
        let stood = account.roadmap(tree).filter(|_| account.standing(tree).stands());
        let Some(roadmap) = stood else {
            return Err(PlanError::NoSuchTree { tree });
        };

        if !self.may_read(account.owner(), roadmap.meta()) {
            return Err(PlanError::NoSuchTree { tree });
        }

        Ok(roadmap)
    }
}
