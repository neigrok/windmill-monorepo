use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::{AccountId, ProductName, ReplicaId, ScopeRef};
use sync_replica::call::{Query, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::commit::Commit;
use sync_replica::decisions::commit_act::CommitAct;
use sync_replica::decisions::dismiss::Dismiss;
use sync_replica::decisions::holds::release_all::ReleaseAll;
use sync_replica::decisions::holds::release_due::ReleaseDue;
use sync_replica::decisions::lifecycle::ask_sign_in::AskSignIn;
use sync_replica::decisions::lifecycle::begin_sign_in::BeginSignIn;
use sync_replica::decisions::lifecycle::cancel_sign_in::CancelSignIn;
use sync_replica::decisions::lifecycle::clear_cleanup::ClearCleanup;
use sync_replica::decisions::lifecycle::discard_unsent::DiscardUnsent;
use sync_replica::decisions::lifecycle::epoch_change::EpochChange;
use sync_replica::decisions::lifecycle::reidentify::Reidentify;
use sync_replica::decisions::lifecycle::sign_in::{SignIn, SignInAnswer};
use sync_replica::decisions::lifecycle::sign_out::{SignOut, SignOutChoice};
use sync_replica::decisions::puller::forget::Forget;
use sync_replica::decisions::puller::frame::Frame;
use sync_replica::decisions::puller::pull::Pull;
use sync_replica::decisions::puller::pull_response::PullResponse;
use sync_replica::decisions::puller::reconcile::Reconcile;
use sync_replica::decisions::sender::hello::Hello;
use sync_replica::decisions::sender::push::Push;
use sync_replica::decisions::sender::push_response::PushResponse;
use sync_replica::decisions::subscribe::Subscribe;
use sync_replica::gestures::act::Act;
use sync_replica::gestures::gesture::{Gesture, SaidChange};
use sync_replica::instance::open::OpenScope;
use sync_replica::instance::value::Instance;
use sync_replica::model::device_meta::CleanupToken;
use sync_replica::model::replica_meta::Binding;
use sync_replica::model::session::SignInAs;
use sync_replica::model::unread_scopes::UnreadScopes;
use sync_replica::puller::pull_answer::PullAnswer;
use sync_replica::queries::anon_count::AnonCountQuery;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::cleanup_owed::CleanupOwedQuery;
use sync_replica::queries::freshness::FreshnessQuery;
use sync_replica::queries::head::HeadQuery;
use sync_replica::queries::pulled::PulledQuery;
use sync_replica::queries::standing::StandingQuery;
use sync_replica::queries::subscriptions::SubscriptionsQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::sender::server_answer::ServerAnswer;

// What an engine is asked to decide, of a closed list: a request as its caller knows it, with the clocks' reading where its decision reads one. The instance is the engine's to give, so nobody hands it another.
#[derive(Debug)]
pub enum AskedRequest {
    // A product opens a tree, or the account's overlay of one.
    Subscribe(OpenScope),
    // It closes what it opened.
    Unsubscribe(OpenScope),
    // What is held of scopes that nobody follows any more goes, as where a process died that had one open.
    Reconcile,
    // A gesture, planned under the binding its product read.
    Commit {
        planned: Option<Binding>,
        gesture: Box<Gesture<SaidChange>>,
        moment: ClockReading,
    },
    // The gestures of one act in order, planned as one gesture is, with the random bytes its labels' ids were drawn from where its product read through it.
    CommitAct {
        planned: Option<Binding>,
        act: Box<Act>,
        moment: ClockReading,
        draws: Vec<u8>,
    },
    // A person signs in with a credential the caller just saved: the store remembers it before any service is asked. The account signed in already goes on where its credential had failed.
    BeginSignIn(AccountId),
    // What a sign-in would ask of the store, after a hello that said in which products the account holds records. Nothing binds.
    AskSignIn {
        holds_records: BTreeSet<ProductName>,
    },
    // A person signs in, after that hello. While it asks, the sign-in waits until every product that asks is answered, and it is asked again with the answers. Where it asks no more, work the answers do not cover joins the account whole.
    SignIn {
        account: AccountId,
        holds_records: BTreeSet<ProductName>,
        answers: BTreeMap<ProductName, SignInAnswer>,
        asks: bool,
    },
    // The person turns away from a sign-in that waits as an account, whose credential the caller then deletes.
    CancelSignIn(AccountId),
    // The account signed in leaves, once what could be sent was: with what the person chose of the rest, or without a choice to be told what the rest is.
    SignOut {
        choice: Option<SignOutChoice>,
        // The name of what the finish leaves the caller to clear, which `ClearCleanup` ends.
        cleanup: Option<CleanupToken>,
    },
    // The caller cleared what the sign-out it named so left it.
    ClearCleanup(CleanupToken),
    // The app is left, or its account is about to be: every hold ends, so what it held is sent with the rest.
    ReleaseAll,
    // A product lets go of notices by themselves, as where the person discards what one tells of.
    Dismiss(Dismiss),
    // The first hold may have ended: each whose deadline has come does, and what it held is sent.
    ReleaseDue(ClockReading),
    // A person gives up what an account that signed out left here.
    DiscardUnsent(ReplicaId),
    // The server says the replica's id is another device's too.
    Reidentify,
    // The server says it is in another epoch, by name: it was restored.
    EpochChange(Box<str>),
    // The body of what is to be sent now, if anything is. One is asked for at a time.
    Push {
        app_version: Box<str>,
        moment: ClockReading,
    },
    // The server answered the push that is out. It is asked again as it is while the turn's `next` says `again`.
    PushAnswered {
        app_version: Box<str>,
        answer: ServerAnswer,
        // Whether a live channel is open.
        live: bool,
        moment: ClockReading,
    },
    // The body of the next pull, if anything is to be pulled now. One is asked for at a time.
    Pull {
        app_version: Box<str>,
        moment: ClockReading,
    },
    // The server answered the pull that is out. It is asked again with the same answer while the turn's `next` says `again`, and what a person writes may go between two turns.
    PullAnswered {
        app_version: Box<str>,
        answer: PullAnswer,
        live: bool,
        moment: ClockReading,
    },
    // The live socket brought a message, whose bytes these are. The binding is the one its caller read before it opened the socket.
    Frame {
        app_version: Box<str>,
        bytes: Vec<u8>,
        opened_under: Binding,
        moment: ClockReading,
    },
    // A call before this one met scopes that do not decode, which its error named: they are let go of, and pulled anew.
    Forget {
        unread: UnreadScopes,
        moment: ClockReading,
    },
    // The server answered the hello that comes before everything else. The binding is the one its caller read before it asked.
    Greeted {
        app_version: Box<str>,
        answer: ServerAnswer,
        asked_under: Binding,
        live: bool,
    },
}

// What an engine is told that no turn decides: what wakes its sender and its puller, and what lets either sleep.
#[derive(Debug)]
pub enum SaidWord {
    // There may be something to send, or the server may be there again.
    Kick(ClockReading),
    // The push or the hello that was out has no answer, or none that could be read, and nobody waits for one any more.
    Unanswered {
        moment: ClockReading,
        live: bool,
    },
    // Anything may have changed on the server: the network or the credential is back, or another account is the active one. Every scope is pulled.
    Woken(ClockReading),
    // The same as `Unanswered`, of the pull that was out.
    PullUnanswered {
        moment: ClockReading,
        live: bool,
    },
    // The live socket is open, under the binding its caller read before it opened it. `missed` says that the one before it failed or ended.
    LiveOpened {
        binding: Binding,
        missed: bool,
        moment: ClockReading,
    },
    // The live socket did not open, or ended of itself.
    LiveEnded(ClockReading),
    // The caller closed the live socket, as it was told.
    LiveClosed(ClockReading),
    // A person came to the front, or left.
    Front(ClockReading),
    Behind,
}

impl AskedRequest {
    pub(crate) fn request(self, instance: Instance) -> Request {
        match self {
            Self::Subscribe(scope) => Request::Subscribe(Box::new(Subscribe::new(scope, instance))),
            Self::Forget { unread, moment } => {
                Request::Forget(Box::new(Forget::new(unread, instance, moment)))
            }
            Self::Unsubscribe(scope) => {
                Request::Reconcile(Box::new(Reconcile::unsubscribe(scope, instance)))
            }
            Self::Reconcile => Request::Reconcile(Box::new(Reconcile::new(instance))),
            Self::Commit {
                planned,
                gesture,
                moment,
            } => {
                let commit = Commit::new(planned, *gesture, instance, moment, None, Vec::new());
                Request::Commit(Box::new(commit))
            }
            Self::CommitAct {
                planned,
                act,
                moment,
                draws,
            } => {
                let commit_act = CommitAct::new(planned, *act, instance, moment, None, draws);
                Request::CommitAct(Box::new(commit_act))
            }
            Self::SignIn {
                account,
                holds_records,
                answers,
                asks,
            } => {
                let signing_in = SignInAs::Account(account);
                let sign_in = SignIn::new(signing_in, holds_records, answers, None);
                Request::SignIn(match asks {
                    true => sign_in,
                    false => sign_in.asking_nothing_more(),
                })
            }
            Self::BeginSignIn(account) => Request::BeginSignIn(BeginSignIn::new(account)),
            Self::AskSignIn { holds_records } => Request::AskSignIn(AskSignIn::new(holds_records)),
            Self::SignOut { choice, cleanup } => {
                let sign_out = SignOut::new(choice, None);
                Request::SignOut(match cleanup {
                    Some(token) => sign_out.owing_cleanup(token),
                    None => sign_out,
                })
            }
            Self::ClearCleanup(token) => Request::ClearCleanup(ClearCleanup::new(token)),
            Self::ReleaseAll => Request::ReleaseAll(ReleaseAll),
            Self::Dismiss(dismiss) => Request::Dismiss(dismiss),
            Self::ReleaseDue(moment) => Request::ReleaseDue(ReleaseDue::new(moment)),
            Self::CancelSignIn(account) => {
                Request::CancelSignIn(CancelSignIn::new(SignInAs::Account(account)))
            }
            Self::Reidentify => {
                Request::Reidentify(Box::new(Reidentify::new(instance, None, None)))
            }
            Self::EpochChange(epoch) => {
                let change = EpochChange::new(&epoch, instance, None, None);
                Request::EpochChange(Box::new(change))
            }
            Self::DiscardUnsent(replica) => Request::DiscardUnsent(DiscardUnsent::new(replica)),
            Self::Push {
                app_version,
                moment,
            } => Request::Push(Box::new(Push::new(&app_version, instance, moment))),
            Self::PushAnswered {
                app_version,
                answer,
                live,
                moment,
            } => {
                let answered = PushResponse::new(&app_version, answer, live, instance, moment);
                Request::PushResponse(Box::new(answered))
            }
            Self::Pull {
                app_version,
                moment,
            } => Request::Pull(Box::new(Pull::new(&app_version, instance, moment))),
            Self::PullAnswered {
                app_version,
                answer,
                live,
                moment,
            } => {
                let answered = PullResponse::new(&app_version, answer, live, instance, moment);
                Request::PullResponse(Box::new(answered))
            }
            Self::Frame {
                app_version,
                bytes,
                opened_under,
                moment,
            } => {
                let frame = Frame::new(&app_version, bytes, Some(opened_under), instance, moment);
                Request::Frame(Box::new(frame))
            }
            Self::Greeted {
                app_version,
                answer,
                asked_under,
                live,
            } => {
                let hello = Hello::new(&app_version, answer, Some(asked_under), live, instance);
                Request::Hello(Box::new(hello))
            }
        }
    }
}

// What an engine is asked to read, of a closed list, as its caller knows it.
#[derive(Debug)]
pub enum AskedQuery {
    View(ViewQuery),
    // The scopes the active replica is subscribed to, with those the engine holds open.
    Subscriptions,
    // How many records the work of a replica creates or changes in a product.
    AnonCount(AnonCountQuery),
    // What a write is planned under.
    Binding,
    // What a finished sign-out left the caller to clear, which it asks as it starts.
    CleanupOwed,
    // Where the store stands in an account change, which the caller asks of each of its stores before every step of one.
    Standing,
    // How much of a scope is here, and whether a pull asked for since the engine started brought all of it.
    Pulled(ScopeRef),
    // Whether the server tells of a scope as it changes, and what its clock reads.
    Freshness {
        scope: ScopeRef,
        moment: ClockReading,
    },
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
            Self::AnonCount(count) => Query::AnonCount(count),
            Self::Binding => Query::Binding(BindingQuery),
            Self::CleanupOwed => Query::CleanupOwed(CleanupOwedQuery),
            Self::Standing => Query::Standing(StandingQuery),
            Self::Pulled(scope) => Query::Pulled(PulledQuery::new(scope, instance)),
            Self::Freshness { scope, moment } => {
                Query::Freshness(FreshnessQuery::new(scope, instance, moment))
            }
            Self::Head { planned, moment } => {
                Query::Head(HeadQuery::new(planned, moment, instance))
            }
        }
    }
}
