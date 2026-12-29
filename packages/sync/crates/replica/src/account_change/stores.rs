use sync_core::id::AccountId;

use crate::account_change::change::{AccountChange, Question, SignOutAnswer};
use crate::account_change::standing::StoreStanding;
use crate::account_change::step::{AccountStep, Leaving, Otherwise};
use crate::model::session::{Session, SessionId, SignInAs};

// A host's own name of one of its stores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreName(Box<str>);

impl StoreName {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// What of a host remembers a sign-in under way, which says how far a change over its stores got. The seat is the first store, and leaves first either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RememberedBy {
    // The browser's: every store holds the browser's session, and they bind in their order, the seat first.
    EveryStore,
    // A phone's: the seat alone holds the sign-in that is pending, and binds last. So a store beside it, bound to an account the seat does not hold, was on its way out.
    TheSeat,
}

// One store of a host, as it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandingStore {
    name: StoreName,
    standing: StoreStanding,
}

impl StandingStore {
    pub fn new(name: StoreName, standing: StoreStanding) -> Self {
        Self { name, standing }
    }
}

// The stores of a host in its one order, the seat before those beside it, each as it stands now, with the accounts whose credential the host keeps itself. From these alone it says which store takes which step next, and it keeps nothing between two steps: a change cut short after any store goes on from where the stores stand.
#[derive(Clone, Debug)]
pub struct AccountStores {
    remembered_by: RememberedBy,
    seat: StandingStore,
    beside: Vec<StandingStore>,
    // A browser keeps none: its credential is a cookie no engine sees.
    credentials: Vec<AccountId>,
}

impl AccountStores {
    pub fn new(
        remembered_by: RememberedBy,
        seat: StandingStore,
        beside: Vec<StandingStore>,
        credentials: Vec<AccountId>,
    ) -> Self {
        Self {
            remembered_by,
            seat,
            beside,
            credentials,
        }
    }

    // The step a change takes next. What was given up or cut short before goes first, whatever is asked; the end of a browser's session, which a service has to hear of, goes last.
    pub fn next_step(&self, change: &AccountChange) -> AccountStep {
        self.refused(change)
            .or_else(|| self.turned_away(change))
            .or_else(|| self.credential_forgotten(change))
            .or_else(|| self.left_behind(change))
            .or_else(|| self.cleared())
            .or_else(|| match change {
                AccountChange::Resume => self.resumed(),
                AccountChange::SignIn {
                    signing_in: SignInAs::Account(account),
                    question,
                } => self.signed_in(account, question.as_ref()),
                AccountChange::SignIn {
                    signing_in: SignInAs::Session(session),
                    question,
                } => self.signed_in_by_session(session, question.as_ref()),
                // The seat let go of it above, and what it had bound followed.
                AccountChange::CancelSignIn {
                    turned_away: SignInAs::Account(_),
                    ..
                } => None,
                AccountChange::CancelSignIn {
                    turned_away: SignInAs::Session(session),
                    asked,
                } => self.cancelled_by_session(session, asked),
                AccountChange::SignOut { account, answered } => {
                    self.signed_out(account, answered.as_ref())
                }
                AccountChange::Close(account) => self.closed(account),
            })
            .or_else(|| self.session_ended())
            .unwrap_or(AccountStep::Done)
    }

    fn stores(&self) -> impl Iterator<Item = &StandingStore> {
        [&self.seat].into_iter().chain(&self.beside)
    }

    // What a sign-in does not pass: a sign-out that is open in any store, and, of a sign-in as an account, another that the seat holds, which signs out first by the person's word.
    fn refused(&self, change: &AccountChange) -> Option<AccountStep> {
        let signing_in = match change {
            AccountChange::SignIn { signing_in, .. } => signing_in,
            AccountChange::Resume
            | AccountChange::CancelSignIn { .. }
            | AccountChange::SignOut { .. }
            | AccountChange::Close(_) => return None,
        };
        if let Some(open) = self.stores().find(|store| store.standing.sign_out().is_some()) {
            return Some(AccountStep::SignOutOpen(open.name.clone()));
        }

        match (signing_in, self.seat.standing.account()) {
            (SignInAs::Account(account), Some(signed_in)) if account != signed_in => {
                Some(AccountStep::SignedIn(signed_in.clone()))
            }
            (SignInAs::Account(_) | SignInAs::Session(_), Some(_) | None) => None,
        }
    }

    // The seat lets go of a pending sign-in: one that is cancelled, one that another account's replaces, or that of a deleted account. So no start goes on with it, whatever it had bound.
    fn turned_away(&self, change: &AccountChange) -> Option<AccountStep> {
        let pending = self.seat.standing.pending_sign_in()?;
        let is_given_up = match change {
            AccountChange::SignIn {
                signing_in: SignInAs::Account(account),
                ..
            } => account != pending,
            AccountChange::CancelSignIn {
                turned_away: SignInAs::Account(account),
                ..
            }
            | AccountChange::Close(account) => account == pending,
            AccountChange::SignIn {
                signing_in: SignInAs::Session(_),
                ..
            }
            | AccountChange::CancelSignIn {
                turned_away: SignInAs::Session(_),
                ..
            }
            | AccountChange::Resume
            | AccountChange::SignOut { .. } => false,
        };

        is_given_up.then(|| AccountStep::CancelSignIn {
            store: self.seat.name.clone(),
            turned_away: SignInAs::Account(pending.clone()),
        })
    }

    // A credential is kept while the seat holds its account, bound or pending, and while that account signs in: it is saved before the seat remembers the sign-in.
    fn credential_forgotten(&self, change: &AccountChange) -> Option<AccountStep> {
        let seat = &self.seat.standing;
        let held = seat.account().or(seat.pending_sign_in());
        let signing_in = match change {
            AccountChange::SignIn {
                signing_in: SignInAs::Account(account),
                ..
            } => Some(account),
            AccountChange::SignIn {
                signing_in: SignInAs::Session(_),
                ..
            }
            | AccountChange::Resume
            | AccountChange::CancelSignIn { .. }
            | AccountChange::SignOut { .. }
            | AccountChange::Close(_) => None,
        };

        let mut credentials = self.credentials.iter();
        let stray = credentials.find(|kept| held != Some(*kept) && signing_in != Some(*kept))?;
        Some(AccountStep::ForgetCredential(stray.clone()))
    }

    // A store beside the seat, bound to an account the seat does not hold, follows the seat out.
    fn left_behind(&self, change: &AccountChange) -> Option<AccountStep> {
        let seat = &self.seat.standing;
        let says_nothing = match self.remembered_by {
            // A seat that never heard of a session says nothing of the others, and a Cancel leaves a store bound before the sign-in as it stood.
            RememberedBy::EveryStore => {
                seat.session().is_none() || matches!(change, AccountChange::CancelSignIn { .. })
            }
            RememberedBy::TheSeat => false,
        };
        if says_nothing {
            return None;
        }

        let in_session = seat.held_session().map(Session::account);
        let held = seat.account().or(seat.pending_sign_in()).or(in_session);
        self.beside.iter().find_map(|store| match store.standing.account() {
            Some(bound) if Some(bound) != held => Some(self.leaving(store, bound, change)),
            Some(_) | None => None,
        })
    }

    // The sign-out of one store, which `bound` is signed in to: as the person answered, where their question stands and was put for it; whole, of a deleted account; and with Keep otherwise, which asks nobody.
    fn leaving(
        &self,
        store: &StandingStore,
        bound: &AccountId,
        change: &AccountChange,
    ) -> AccountStep {
        let leaving = match change {
            AccountChange::Close(account) if account == bound => Leaving::DiscardAll,
            AccountChange::SignOut {
                account,
                answered: Some((question, SignOutAnswer::Discard)),
            } if account == bound && question.stands() && question.covers(&store.name) => {
                self.discarding(bound)
            }
            AccountChange::Close(_)
            | AccountChange::SignOut { .. }
            | AccountChange::Resume
            | AccountChange::SignIn { .. }
            | AccountChange::CancelSignIn { .. } => Leaving::Keep,
        };

        AccountStep::SignOut {
            store: store.name.clone(),
            leaving,
        }
    }

    // A Discard of a store of `bound`, whose work may have changed since it was counted. Once a phone's seat has left, the account is gone from it and nobody is asked again.
    fn discarding(&self, bound: &AccountId) -> Leaving {
        Leaving::Discard(match self.remembered_by {
            RememberedBy::TheSeat if !self.seat.standing.is_bound_to(bound) => Otherwise::Keep,
            RememberedBy::TheSeat | RememberedBy::EveryStore => Otherwise::Ask,
        })
    }

    // What finished sign-outs left the host to clear goes before anybody is asked anything.
    fn cleared(&self) -> Option<AccountStep> {
        self.stores().find_map(|store| {
            let owed = store.standing.cleanup_owed()?;
            Some(AccountStep::Clear {
                store: store.name.clone(),
                owed: owed.clone(),
            })
        })
    }

    // The sign-in the seat remembers goes on with the stores left. A store that never joined the seat's account joins it the same way, once that account needs no re-authentication. A browser goes on by its next read of the account.
    fn resumed(&self) -> Option<AccountStep> {
        match self.remembered_by {
            RememberedBy::EveryStore => return None,
            RememberedBy::TheSeat => {}
        }

        let seat = &self.seat.standing;
        let signing_in = match seat.account() {
            Some(account) => (!seat.is_paused()).then_some(account),
            None => seat.pending_sign_in(),
        };
        self.asked(signing_in?)
    }

    fn unbound(&self) -> Vec<StoreName> {
        let unbound = self.stores().filter(|store| store.standing.account().is_none());
        unbound.map(|store| store.name.clone()).collect()
    }

    // Every store left to bind is asked what the sign-in asks of it; none where every store is bound.
    fn asked(&self, account: &AccountId) -> Option<AccountStep> {
        let stores = self.unbound();
        (!stores.is_empty()).then(|| AccountStep::AskSignIn {
            account: account.clone(),
            stores,
        })
    }

    // A browser's sign-in is of the one session every store of it holds. A cookie replaced elsewhere moves no work to its successor, so each store of another account leaves first, with Keep.
    fn signed_in_by_session(
        &self,
        session: &SessionId,
        question: Option<&Question>,
    ) -> Option<AccountStep> {
        let held = self.stores().map(|store| store.standing.held_session());
        let held = held.map(|held| held.filter(|held| held.id() == session));
        let Some(held) = held.collect::<Option<Vec<&Session>>>() else {
            return Some(AccountStep::Overtaken);
        };
        let account = held.first()?.account();

        let mut stores = self.stores();
        let of_another = stores.find(|store| {
            let bound = store.standing.account();
            bound.is_some_and(|bound| bound != account)
        });
        if let Some(store) = of_another {
            return Some(AccountStep::SignOut {
                store: store.name.clone(),
                leaving: Leaving::Keep,
            });
        }

        self.bound_next(account, question)
    }

    // A phone's seat remembers a sign-in before any service is asked, and an account that signs in again is resumed in each store that paused.
    fn signed_in(&self, account: &AccountId, question: Option<&Question>) -> Option<AccountStep> {
        let seat = &self.seat.standing;
        let is_remembered = seat.account().or(seat.pending_sign_in()) == Some(account);
        let mut paused = self
            .stores()
            .filter(|store| store.standing.is_bound_to(account) && store.standing.is_paused());
        let begins = match is_remembered {
            false => Some(&self.seat),
            true => paused.next(),
        };
        if let Some(store) = begins {
            return Some(AccountStep::BeginSignIn {
                store: store.name.clone(),
                account: account.clone(),
            });
        }

        self.bound_next(account, question)
    }

    // The stores left are asked, read again once the person answered, and then bound one after another. From the first bind on nothing is asked.
    fn bound_next(&self, account: &AccountId, question: Option<&Question>) -> Option<AccountStep> {
        let left = self.unbound();
        let question = question.filter(|question| left.iter().all(|store| question.covers(store)));
        let Some(question) = question else {
            return self.asked(account);
        };
        if left.is_empty() {
            return None;
        }
        if !question.stands() {
            return Some(AccountStep::CheckSignIn {
                account: account.clone(),
                stores: left,
            });
        }

        let beside_the_seat = left.iter().find(|store| **store != self.seat.name);
        let next = match self.remembered_by {
            RememberedBy::EveryStore => left.first(),
            RememberedBy::TheSeat => beside_the_seat.or(left.first()),
        };
        Some(AccountStep::SignIn {
            store: next?.clone(),
            account: account.clone(),
            asks: question.asked().iter().all(|store| left.contains(store)),
        })
    }

    // Every store a browser's sign-in would bind owes its session the end. The first of them settles an answer in one tab against a Cancel in another: where that store is bound, the answer went first.
    fn cancelled_by_session(
        &self,
        session: &SessionId,
        asked: &[StoreName],
    ) -> Option<AccountStep> {
        let joins = |store: &&&StandingStore| {
            let known = store.standing.session();
            store.standing.account().is_none() && known.is_some_and(|known| known.id() == session)
        };
        let joining = self.stores().filter(|store| asked.contains(&store.name));
        let joining: Vec<&StandingStore> = joining.collect();
        if joining.first().filter(joins).is_none() {
            return Some(AccountStep::Overtaken);
        }

        let mut held = joining.iter().filter(joins);
        let held = held.find(|store| store.standing.held_session().is_some())?;
        Some(AccountStep::CancelSignIn {
            store: held.name.clone(),
            turned_away: SignInAs::Session(session.clone()),
        })
    }

    // Every store the account is signed in to is asked of before the first leaves, one bound since the question among them.
    fn signed_out(
        &self,
        account: &AccountId,
        answered: Option<&(Question, SignOutAnswer)>,
    ) -> Option<AccountStep> {
        let bound = self.stores().filter(|store| store.standing.is_bound_to(account));
        let bound: Vec<&StandingStore> = bound.collect();
        let first = *bound.first()?;

        let names = |stores: Vec<&StandingStore>| -> Vec<StoreName> {
            stores.into_iter().map(|store| store.name.clone()).collect()
        };
        let Some((question, answer)) = answered else {
            return Some(AccountStep::BeginSignOut(names(bound)));
        };
        let unasked = bound.iter().copied().filter(|store| !question.covers(&store.name));
        let unasked: Vec<&StandingStore> = unasked.collect();
        if !unasked.is_empty() {
            return Some(AccountStep::BeginSignOut(names(unasked)));
        }
        if !question.stands() {
            return Some(AccountStep::CheckSignOut(names(bound)));
        }

        Some(AccountStep::SignOut {
            store: first.name.clone(),
            leaving: match answer {
                SignOutAnswer::Keep => Leaving::Keep,
                SignOutAnswer::Discard => self.discarding(account),
            },
        })
    }

    // Nothing of a deleted account stays, not even what a sign-out cut short left with Keep.
    fn closed(&self, account: &AccountId) -> Option<AccountStep> {
        let bound = self.stores().find(|store| store.standing.is_bound_to(account));
        if let Some(store) = bound {
            return Some(AccountStep::SignOut {
                store: store.name.clone(),
                leaving: Leaving::DiscardAll,
            });
        }

        self.stores().find_map(|store| {
            let left = store.standing.left().iter().find(|left| left.account() == account)?;
            Some(AccountStep::DiscardUnsent {
                store: store.name.clone(),
                replica: *left.replica(),
            })
        })
    }

    fn session_ended(&self) -> Option<AccountStep> {
        self.stores().find_map(|store| {
            let owed = store.standing.owed_session()?;
            Some(AccountStep::EndSession {
                store: store.name.clone(),
                session: owed.id().clone(),
            })
        })
    }
}
