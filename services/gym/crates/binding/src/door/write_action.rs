use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use product_gym::errors::Refusal;
use product_gym::time::EpochMillis;
use sync_core::clock::EpochMs;
use sync_core::codes::RefusalCode;
use sync_core::id::{AccountId, ScopeRef};
use sync_core::json::Json;
use sync_server::admission::result::Admitted;
use sync_server::errors::RuleError;
use sync_server::ports::call::{Built, BuiltDeltas, CallAdmits, Initial, IntentBuilder};
use sync_server::ports::product::{CallNote, Locked, ServerDelta};

use crate::door::held_account::{DoorDesk, HeldAccount, LockedAccount};
use crate::door::writes::{DoorCommand, DoorWrite};
use crate::errors::AdmissionFault;
use crate::log_tables::{SetTable, WorkoutTable};
use crate::receipts::ReceiptTable;
use crate::share_tables::{LogShareTable, WorkoutShareTable};

// A write one of the service's doors asks for, decided under the account's lock from what it finds there.
pub trait WriteAction: Send + Sync {
    type Answer: Send;

    // What a log line calls it, and the engine's admission with it.
    const NAME: &'static str;

    // Run again from the start where the engine reads again, so it keeps nothing between two runs.
    fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> impl Future<Output = Result<Decided<Self::Answer>, Undecided>> + Send;
}

// What a door's write came to: its answer, and what the engine writes for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Decided<R> {
    answer: R,
    written: Written,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Written {
    Nothing,
    Records(Vec<DoorWrite>),
    Command(DoorCommand),
}

impl<R> Decided<R> {
    pub fn new(answer: R, written: Written) -> Self {
        Self { answer, written }
    }

    pub fn answer(&self) -> &R {
        &self.answer
    }

    pub fn written(&self) -> &Written {
        &self.written
    }
}

// Why a door's write was not decided: gym refuses it in its own words, or its rows could not be read.
#[derive(Debug)]
pub enum Undecided {
    Refused(Refusal),
    Rule(RuleError),
}

impl From<Refusal> for Undecided {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<RuleError> for Undecided {
    fn from(error: RuleError) -> Self {
        Self::Rule(error)
    }
}

// What a door's write is answered by. What gym let through the engine may still refuse, by a code alone.
#[derive(Clone, Debug, PartialEq)]
pub enum DoorAnswer<R> {
    Done(R),
    Refused(Refusal),
    Stopped { code: Box<str> },
}

type Decision<R> = Arc<Mutex<Option<Result<R, Refusal>>>>;

// The library's one admit of a write. Its last decision is the one the engine committed, or the one that refused.
pub struct DoorAdmits<'c, D: WriteAction, W, S, C, K, G> {
    action: &'c D,
    desk: &'c DoorDesk<W, S, C, K, G>,
    account: &'c AccountId,
    scope: ScopeRef,
    decision: Decision<D::Answer>,
}

impl<'c, D: WriteAction, W, S, C, K, G> DoorAdmits<'c, D, W, S, C, K, G> {
    pub fn new(action: &'c D, desk: &'c DoorDesk<W, S, C, K, G>, account: &'c AccountId) -> Self {
        Self {
            action,
            desk,
            account,
            scope: desk.gym().declarations().account_scope(account).place().reference(),
            decision: Arc::new(Mutex::new(None)),
        }
    }

    // The engine answers a fault of its own by the code `internal`, which refuses nothing: the write failed.
    pub fn answer(self, admitted: &Admitted) -> Result<DoorAnswer<D::Answer>, AdmissionFault> {
        if admitted.is_refused() {
            if admitted.code() == RefusalCode::Internal.name() {
                return Err(AdmissionFault::new(D::NAME));
            }
            return Ok(DoorAnswer::Stopped {
                code: admitted.code().into(),
            });
        }

        let decision = self.decision.lock().unwrap_or_else(PoisonError::into_inner).take();
        match decision {
            Some(Ok(answer)) => Ok(DoorAnswer::Done(answer)),
            Some(Err(refusal)) => Ok(DoorAnswer::Refused(refusal)),
            None => unreachable!("an admission answers ok only once its builder has decided"),
        }
    }
}

impl<'c, T, D, W, S, C, K, G> CallAdmits<T> for DoorAdmits<'c, D, W, S, C, K, G>
where
    T: Send,
    D: WriteAction,
    W: WorkoutTable<T>,
    S: SetTable<T>,
    C: ReceiptTable<T>,
    K: WorkoutShareTable<T>,
    G: LogShareTable<T>,
{
    type Builder = DoorAdmit<'c, D, W, S, C, K, G>;

    fn note(&self) -> Option<&CallNote> {
        None
    }

    fn first(&self) -> Self::Builder {
        DoorAdmit {
            action: self.action,
            desk: self.desk,
            account: self.account,
            scope: self.scope.clone(),
            decision: Arc::clone(&self.decision),
        }
    }

    fn next(&self, _results: &[Json]) -> Option<Self::Builder> {
        None
    }
}

pub struct DoorAdmit<'c, D: WriteAction, W, S, C, K, G> {
    action: &'c D,
    desk: &'c DoorDesk<W, S, C, K, G>,
    account: &'c AccountId,
    scope: ScopeRef,
    decision: Decision<D::Answer>,
}

impl<T, D, W, S, C, K, G> IntentBuilder<T> for DoorAdmit<'_, D, W, S, C, K, G>
where
    T: Send,
    D: WriteAction,
    W: WorkoutTable<T>,
    S: SetTable<T>,
    C: ReceiptTable<T>,
    K: WorkoutShareTable<T>,
    G: LogShareTable<T>,
{
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &[],
            own: &[],
        }
    }

    // A refusal writes nothing, so its words stay here and reach no table.
    async fn build<L: Locked<T>>(
        &self,
        server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        let now = EpochMillis::new(server_now.get());
        let mut account = LockedAccount::new(self.desk, self.account, now, locked);
        let decided = self.action.decide(&mut account).await;

        let (decision, built) = match decided {
            Ok(Decided { answer, written }) => {
                let built = match written {
                    Written::Nothing => Built::Nothing { detail: None },
                    Written::Command(command) => {
                        Built::Intent(command.intent(&self.scope.to_string()))
                    }
                    Written::Records(writes) => {
                        let deltas = writes.iter().flat_map(|write| {
                            write.deltas(self.desk.gym().deltas(), account.rows())
                        });
                        let deltas = deltas.map(|delta| ServerDelta::to_json(&delta)).collect();
                        Built::Deltas(BuiltDeltas::new(deltas))
                    }
                };
                (Ok(answer), built)
            }
            Err(Undecided::Refused(refusal)) => (Err(refusal), Built::Nothing { detail: None }),
            Err(Undecided::Rule(error)) => return Err(error),
        };

        *self.decision.lock().unwrap_or_else(PoisonError::into_inner) = Some(decision);
        Ok(built)
    }
}
