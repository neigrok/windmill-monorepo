use sync_core::id::AccountId;

use crate::account_change::stores::StoreName;
use crate::model::session::SignInAs;

// How far the one question a change puts for all its stores has come, which its host keeps while its process lives: the stores it was put for, and whether each was read again since the person answered and held no work the question did not count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    asked: Vec<StoreName>,
    stands: bool,
}

impl Question {
    // The question as the person answered it, put for these stores. Work may have come to any of them since.
    pub fn answered(asked: Vec<StoreName>) -> Self {
        Self {
            asked,
            stands: false,
        }
    }

    // The same question once every store it was put for was read again and holds what it counted.
    pub fn standing(self) -> Self {
        Self {
            stands: true,
            ..self
        }
    }

    pub fn asked(&self) -> &[StoreName] {
        &self.asked
    }

    pub fn stands(&self) -> bool {
        self.stands
    }

    // Whether it was put for a store.
    pub fn covers(&self, store: &StoreName) -> bool {
        self.asked.contains(store)
    }
}

// What a person chose of the work every store holds as their account leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignOutAnswer {
    Keep,
    Discard,
}

// What a host asks of all its stores together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountChange {
    // Nothing new: what an earlier change left undone goes on. A host asks it as it starts and before every other change.
    Resume,
    // The question is none until it was put.
    SignIn {
        signing_in: SignInAs,
        question: Option<Question>,
    },
    // The person turns away from a sign-in, whose question was put for these stores.
    CancelSignIn {
        turned_away: SignInAs,
        asked: Vec<StoreName>,
    },
    // The question comes with what the person chose; none until both are there.
    SignOut {
        account: AccountId,
        answered: Option<(Question, SignOutAnswer)>,
    },
    // The account is deleted, and the device keeps nothing of it.
    Close(AccountId),
}
