use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::{AccountId, ProductName, ReplicaId};
use sync_replica::call::{Query, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::commit::Commit;
use sync_replica::decisions::lifecycle::discard_unsent::DiscardUnsent;
use sync_replica::decisions::lifecycle::sign_in::{SignIn, SignInAnswer};
use sync_replica::decisions::lifecycle::sign_out::{SignOut, SignOutChoice};
use sync_replica::decisions::subscribe::Subscribe;
use sync_replica::gestures::gesture::{Gesture, SaidChange};
use sync_replica::instance::open::OpenScope;
use sync_replica::instance::value::Instance;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::head::HeadQuery;
use sync_replica::queries::subscriptions::SubscriptionsQuery;
use sync_replica::queries::view::ViewQuery;

// What an engine is asked to decide, of a closed list: a request as its caller knows it, with the clocks' reading where its decision reads one. The instance is the engine's to give, so nobody hands it another.
#[derive(Debug)]
pub enum AskedRequest {
    // A product opens a tree, or the account's overlay of one.
    Subscribe(OpenScope),
    // A gesture, planned under the binding its product read.
    Commit {
        planned: Option<Binding>,
        gesture: Box<Gesture<SaidChange>>,
        moment: ClockReading,
    },
    // A person signs in, after a hello that said in which products the account holds records. Until every product that asks is answered the sign-in waits, and it is asked again with the answers.
    SignIn {
        account: AccountId,
        holds_records: BTreeSet<ProductName>,
        answers: BTreeMap<ProductName, SignInAnswer>,
    },
    // The account signed in leaves, once what could be sent was: with what the person chose of the rest, or without a choice to be told what the rest is.
    SignOut(Option<SignOutChoice>),
    // A person gives up what an account that signed out left here.
    DiscardUnsent(ReplicaId),
}

impl AskedRequest {
    pub(crate) fn request(self, instance: Instance) -> Request {
        match self {
            Self::Subscribe(scope) => Request::Subscribe(Subscribe::new(scope, instance)),
            Self::Commit {
                planned,
                gesture,
                moment,
            } => {
                let commit = Commit::new(planned, *gesture, instance, moment, None, Vec::new());
                Request::Commit(Box::new(commit))
            }
            Self::SignIn {
                account,
                holds_records,
                answers,
            } => Request::SignIn(SignIn::new(account, holds_records, answers, None)),
            Self::SignOut(choice) => Request::SignOut(SignOut::new(choice, None)),
            Self::DiscardUnsent(replica) => Request::DiscardUnsent(DiscardUnsent::new(replica)),
        }
    }
}

// What an engine is asked to read, of a closed list, as its caller knows it.
#[derive(Debug)]
pub enum AskedQuery {
    View(ViewQuery),
    // The scopes the active replica is subscribed to, with those the engine holds open.
    Subscriptions,
    // What a write is planned under.
    Binding,
    // The gate of a write planned under a binding.
    Head {
        planned: Option<Binding>,
        moment: ClockReading,
    },
}

impl AskedQuery {
    pub(crate) fn query(self, instance: Instance) -> Query {
        match self {
            Self::View(view) => Query::View(view),
            Self::Subscriptions => Query::Subscriptions(SubscriptionsQuery::new(instance)),
            Self::Binding => Query::Binding(BindingQuery),
            Self::Head { planned, moment } => {
                Query::Head(HeadQuery::new(planned, moment, instance))
            }
        }
    }
}
