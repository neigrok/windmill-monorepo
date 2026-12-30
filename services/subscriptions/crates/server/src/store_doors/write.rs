// What a claim and a refresh come to, whichever store their state is pulled from (spec §5.2): what the ledger recorded,
// the answer, and the one line that logs it. The sweep's pulls (§7) come to the same.

use std::time::Duration;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::{Environment, Store};
use storage::{Applied, Ledger, StorageError};
use uuid::Uuid;

use crate::internal::responses::{
    ClaimResponse, EntitlementResponse, RefreshResponse, RefusalResponse,
};
use crate::telemetry::{self, Throttle};

// What a pulled state recorded: how many events, and the seq of the subscription's newest one.
pub(super) struct Recorded {
    pub events: usize,
    pub newest_seq: i64,
}

impl Recorded {
    pub fn new(applied: Result<Applied, StorageError>) -> Result<Recorded, Unanswered> {
        match applied {
            Ok(Applied::Recorded {
                seqs, newest_seq, ..
            }) => Ok(Recorded {
                events: seqs.len(),
                newest_seq,
            }),
            Ok(Applied::Refused(refusal)) => Err(Unanswered::Refused {
                status: StatusCode::CONFLICT,
                answer: refusal.name(),
                code: refusal.name(),
                warned: false,
            }),
            Ok(Applied::AlreadySettled) => unreachable!("only a kept notification is settled"),
            Err(failure) => Err(Unanswered::LedgerFailed {
                outcome: "apply_failed",
                failure,
            }),
        }
    }

    // §5.2: a claim answers the claimed subscription's newest seq and the caller's entitlement. A claim retried after
    // its answer was lost changes nothing and answers the same seq.
    pub async fn claimed(self, ledger: &Ledger, account_id: Uuid) -> Result<Answered, Unanswered> {
        let entitlement =
            ledger
                .entitlement(account_id)
                .await
                .map_err(|failure| Unanswered::LedgerFailed {
                    outcome: "entitlement_unread",
                    failure,
                })?;
        let answer = ClaimResponse {
            seq: self.newest_seq,
            entitlement: EntitlementResponse::from(&entitlement),
        };
        Ok(Answered {
            events: self.events,
            response: Json(answer).into_response(),
        })
    }

    pub fn refreshed(self) -> Answered {
        let answer = RefreshResponse {
            seq: self.newest_seq,
        };
        Answered {
            events: self.events,
            response: Json(answer).into_response(),
        }
    }
}

// 200, with the events the pulled state recorded.
pub(super) struct Answered {
    events: usize,
    response: Response,
}

// Why a write has no 200 to answer.
pub(super) enum Unanswered {
    // Refused for what was asked: the status and code it answers, the code its line carries, and whether the line is a
    // warning, as when the backend sent what the contract does not allow or Apple signed what is refused.
    Refused {
        status: StatusCode,
        answer: &'static str,
        code: &'static str,
        warned: bool,
    },
    // 503: the deployment holds no key for the store's API.
    StoreApiUnavailable,
    // 503: the store's API answered no state the door can apply.
    PullFailed {
        code: &'static str,
        scope: PullScope,
    },
    // 503: the ledger did not answer, before the state was applied or after.
    LedgerFailed {
        outcome: &'static str,
        failure: StorageError,
    },
}

impl Unanswered {
    pub fn refused_as_asked(code: &'static str) -> Unanswered {
        Unanswered::Refused {
            status: StatusCode::BAD_REQUEST,
            answer: code,
            code,
            warned: true,
        }
    }

    // §5.2: a purchase the service cannot take answers one code, whatever the reason its line carries.
    pub fn invalid_transaction(code: &'static str, signed: bool) -> Unanswered {
        Unanswered::Refused {
            status: StatusCode::BAD_REQUEST,
            answer: "invalid_transaction",
            code,
            warned: signed,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Unanswered::Refused { .. } => "refused",
            Unanswered::StoreApiUnavailable => "store_api_unavailable",
            Unanswered::PullFailed { .. } => "pull_failed",
            Unanswered::LedgerFailed { outcome, .. } => outcome,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Unanswered::StoreApiUnavailable => None,
            Unanswered::Refused { code, .. } | Unanswered::PullFailed { code, .. } => Some(code),
            Unanswered::LedgerFailed { failure, .. } => Some(failure.code()),
        }
    }

    fn status(&self) -> StatusCode {
        match self {
            Unanswered::Refused { status, .. } => *status,
            Unanswered::StoreApiUnavailable
            | Unanswered::PullFailed { .. }
            | Unanswered::LedgerFailed { .. } => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    fn answer(&self) -> Response {
        let code = match self {
            Unanswered::Refused { answer, .. } => answer,
            Unanswered::StoreApiUnavailable => "store_api_unavailable",
            Unanswered::PullFailed { .. } => "store_unavailable",
            Unanswered::LedgerFailed { .. } => "unavailable",
        };
        (self.status(), Json(RefusalResponse { code })).into_response()
    }
}

// One claim or refresh: the one line that logs it, and its answer. The line names no account, transaction, purchase or
// subscription (§10).
pub(super) struct Write {
    operation: &'static str,
    // Unknown for a refresh that names no subscription the ledger holds.
    store: Option<Store>,
    environment: Option<Environment>,
    outcome: Result<Answered, Unanswered>,
}

impl Write {
    pub fn claim(
        store: Store,
        environment: Option<Environment>,
        outcome: Result<Answered, Unanswered>,
    ) -> Write {
        Write {
            operation: "store.claim",
            store: Some(store),
            environment,
            outcome,
        }
    }

    pub fn refresh(
        store: Option<Store>,
        environment: Option<Environment>,
        outcome: Result<Answered, Unanswered>,
    ) -> Write {
        Write {
            operation: "store.refresh",
            store,
            environment,
            outcome,
        }
    }

    pub fn answer(self) -> Response {
        match self.outcome {
            Ok(answered) => answered.response,
            Err(unanswered) => unanswered.answer(),
        }
    }

    // A pull or a ledger that failed is an Issue under the operation and its code, a failing store at most once in a
    // while; a refusal is the line alone.
    pub fn log(&self, elapsed: Duration, recurring_failures: &Throttle) {
        let Write {
            operation,
            store,
            environment,
            ref outcome,
        } = *self;
        let store = store.map(Store::name);
        let store_environment = environment.map(Environment::name);
        let duration_ms = (elapsed.as_secs_f64() * 100_000.0).round() / 100.0;
        let (label, answered, events) = match outcome {
            Ok(answered) => ("applied", StatusCode::OK, Some(answered.events)),
            Err(unanswered) => (unanswered.label(), unanswered.status(), None),
        };
        let answered = answered.as_u16();
        let code = outcome.as_ref().err().and_then(Unanswered::code);
        let sqlstate = match outcome {
            Err(Unanswered::LedgerFailed { failure, .. }) => failure.sqlstate(),
            _ => None,
        };
        let sentry_event_id = match (outcome, code) {
            (Err(Unanswered::PullFailed { .. }), Some(code)) => {
                recurring_failures.report(sentry::Level::Error, operation, code, None)
            }
            (Err(Unanswered::LedgerFailed { .. }), Some(code)) => {
                telemetry::report(sentry::Level::Error, operation, code, sqlstate)
            }
            _ => None,
        };
        // tracing fixes a line's level at the call, so the line is written once, placed below.
        macro_rules! write_line {
            ($level:ident) => {
                tracing::$level!(
                    operation,
                    store,
                    store_environment,
                    outcome = label,
                    code,
                    sqlstate,
                    answered,
                    events,
                    duration_ms,
                    sentry_event_id,
                    "{operation}"
                )
            };
        }
        match outcome {
            Err(Unanswered::PullFailed { .. } | Unanswered::LedgerFailed { .. }) => {
                write_line!(error)
            }
            Err(Unanswered::Refused { warned: true, .. } | Unanswered::StoreApiUnavailable) => {
                write_line!(warn)
            }
            Err(Unanswered::Refused { warned: false, .. }) | Ok(_) => write_line!(info),
        }
    }
}

// How wide an impact a pull failure has on the rest of a sweep pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullScope {
    // Only this subscription failed: keep pulling other subscriptions.
    Subscription,
    // This environment's API failed as a whole, a 401 among them: skip its remaining rows, keep pulling the other's.
    Environment,
    // The store has one API for both environments, and it failed as a whole.
    Store,
}

// What one status pull during the hourly sweep (§7 steps 2 and 3) came to.
#[derive(Debug, PartialEq)]
pub enum SweepPull {
    Applied {
        events: usize,
    },
    StoreApiUnavailable,
    PullFailed {
        code: &'static str,
        scope: PullScope,
    },
    LedgerFailed(StorageError),
    Refused(&'static str),
}

impl SweepPull {
    pub(super) fn new(pulled: Result<Recorded, Unanswered>) -> SweepPull {
        match pulled {
            Ok(recorded) => SweepPull::Applied {
                events: recorded.events,
            },
            Err(Unanswered::StoreApiUnavailable) => SweepPull::StoreApiUnavailable,
            Err(Unanswered::PullFailed { code, scope }) => SweepPull::PullFailed { code, scope },
            Err(Unanswered::LedgerFailed { failure, .. }) => SweepPull::LedgerFailed(failure),
            Err(Unanswered::Refused { code, .. }) => SweepPull::Refused(code),
        }
    }
}
