use sync_core::id::{AccountId, ReplicaId};

use crate::account_change::stores::StoreName;
use crate::model::device_meta::CleanupOwed;
use crate::model::session::{SessionId, SignInAs};

// What follows where the work a Discard counted in a store has changed as that store is to leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Otherwise {
    // The person is asked again.
    Ask,
    // The store leaves with Keep: what no question counted is not discarded.
    Keep,
}

// How a store's account leaves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaving {
    Keep,
    // The work the question counted there goes.
    Discard(Otherwise),
    // The work goes as it stands, whatever it is.
    DiscardAll,
}

// What a host does next in an account change: a request of one store or of several at once, a deed of its own, or nothing. It takes the step and asks again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountStep {
    CancelSignIn {
        store: StoreName,
        turned_away: SignInAs,
    },
    // The host deletes the credential it keeps of the account.
    ForgetCredential(AccountId),
    SignOut {
        store: StoreName,
        leaving: Leaving,
    },
    // The host clears what the account left outside the store's rows, and then `clearCleanup` says it did.
    Clear {
        store: StoreName,
        owed: CleanupOwed,
    },
    BeginSignIn {
        store: StoreName,
        account: AccountId,
    },
    // A hello of each store as the account, side by side, and `askSignIn` of each: one question for all of them.
    AskSignIn {
        account: AccountId,
        stores: Vec<StoreName>,
    },
    // `askSignIn` of each store again. Work the question did not count is asked about, or the question stands.
    CheckSignIn {
        account: AccountId,
        stores: Vec<StoreName>,
    },
    // One store binds. Where it asks nothing, work the answers do not cover joins the account whole.
    SignIn {
        store: StoreName,
        account: AccountId,
        asks: bool,
    },
    // Every hold of each store ends and what it can still send goes, side by side, and `signOut` without a choice counts the rest: one question for all of them.
    BeginSignOut(Vec<StoreName>),
    // `signOut` without a choice of each store again, as a sign-in is checked.
    CheckSignOut(Vec<StoreName>),
    DiscardUnsent {
        store: StoreName,
        replica: ReplicaId,
    },
    // The server is asked to end the browser's session, and once it answered, `endSession` says so to the store.
    EndSession {
        store: StoreName,
        session: SessionId,
    },
    // Nothing is done: another account is signed in, which signs out first by the person's word.
    SignedIn(AccountId),
    // Nothing is done: a sign-out is open in a store, and ends first.
    SignOutOpen(StoreName),
    // Nothing is done: another tab, or a later session of the browser, went first, and the page reads the account again.
    Overtaken,
    Done,
}
