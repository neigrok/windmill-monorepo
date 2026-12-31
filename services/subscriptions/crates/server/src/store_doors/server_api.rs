// The App Store door's work through the App Store Server API (spec §4, §5.2): a claim binds a subscription by the state
// the door pulls for it, a refresh applies that state, and the sweep writes back the hints a claim owes.

use std::time::{Duration, Instant};

use app_store::decoding::{self, Decoded};
use app_store::server_api::{
    ApiFailure, AppStoreApi, NotificationHistoryPage, NotificationHistoryRequest, SendAttemptResult,
};
use app_store::verification::{self, AccountToken};
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use domain::{Environment, Lineage, Observation, Store};
use serde::Deserialize;
use storage::{AccountClaim, HintRefusal, Observed, StorageError, StoreHint};
use uuid::Uuid;

use super::write::{PullScope, Recorded, SweepPull, Unanswered, Write};
use super::{AppStoreDoor, StoreDoors};
use crate::internal::{canonical_id, detached};
use crate::telemetry::{self, Throttle};

const HINT: &str = "store.hint";
const TEST_NOTIFICATION: &str = "store.test_notification";

// `POST /internal/v1/app-store/claims`, which the backend sends for a person whose phone bought or restored (§5.3).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppStoreClaimRequest {
    account_id: String,
    signed_transaction: String,
}

pub(super) async fn claim(State(doors): State<StoreDoors>, body: Bytes) -> Response {
    let door = doors.app_store;
    detached(async move {
        let started = Instant::now();
        let claim = door.claimed(&body).await;
        claim.log(started.elapsed(), &door.recurring_failures);
        claim.answer()
    })
    .await
}

impl AppStoreDoor {
    // §4 by claim, in order: the backend's request, the transaction the phone holds verified as Apple's and naming the
    // lineage, then the lineage's state pulled from Apple, never the transaction's own, applied with the claim. The
    // answer is the claimed subscription's newest seq and the caller's entitlement (§5.2); a claim retried after its
    // answer was lost changes nothing and answers the same seq.
    async fn claimed(&self, body: &[u8]) -> Write {
        let refused =
            |environment, unanswered| Write::claim(Store::AppStore, environment, Err(unanswered));
        let Ok(AppStoreClaimRequest {
            account_id,
            signed_transaction,
        }) = serde_json::from_slice(body)
        else {
            return refused(None, Unanswered::refused_as_asked("invalid_request"));
        };
        let Some(account_id) = canonical_id(&account_id) else {
            return refused(None, Unanswered::refused_as_asked("invalid_account_id"));
        };
        let verified = self
            .verified(move |verifier| verifier.verify_transaction(&signed_transaction))
            .await;
        let transaction = match verified {
            Ok(transaction) => transaction,
            Err(refusal) => {
                return refused(
                    None,
                    Unanswered::invalid_transaction(refusal.code(), refusal.after_signature()),
                );
            }
        };
        let environment = Some(Environment::from(transaction.environment));
        let statement = match decoding::decode_claim(&transaction) {
            Ok(statement) => statement,
            Err(unsupported) => {
                return refused(
                    environment,
                    Unanswered::invalid_transaction(unsupported.code(), true),
                );
            }
        };

        let claimed = AccountClaim {
            account_id,
            at: self.now(),
        };
        let outcome = match self.pull_and_apply(&statement.lineage, Some(claimed)).await {
            Ok(recorded) => recorded.claimed(&self.ledger, account_id).await,
            Err(unanswered) => Err(unanswered),
        };
        Write::claim(Store::AppStore, environment, outcome)
    }

    // §3.4 for a pulled state: the lineage's status read from the App Store Server API, verified as a notification's
    // payloads are, decoded, and applied with the claim when a claim door calls. It answers how many events the apply
    // recorded and the subscription's newest seq, or what the outcome is instead.
    pub(super) async fn pull_and_apply(
        &self,
        lineage: &Lineage,
        claim: Option<AccountClaim>,
    ) -> Result<Recorded, Unanswered> {
        let Some(api) = &self.api else {
            return Err(Unanswered::StoreApiUnavailable);
        };
        let (observation, account_token) =
            self.pull(api.as_ref(), lineage)
                .await
                .map_err(|failure| Unanswered::PullFailed {
                    code: failure.code(),
                    scope: failure.scope(),
                })?;
        let observed = Observed {
            observation,
            // §4: an appAccountToken that is not a UUID names no account.
            hint: account_token.and_then(|token| Uuid::parse_str(token.expose()).ok()),
            claim,
            pulled_at: Some(self.now()),
        };
        let _turn = self
            .applies
            .acquire()
            .await
            .expect("the door never closes its semaphores");
        Recorded::new(self.ledger.apply(observed).await)
    }

    // Apple's entry for the lineage, believed only as the lineage it asked for: Apple picks the entry by an id it does
    // not sign, so the signed transaction must name the same one.
    async fn pull(
        &self,
        api: &dyn AppStoreApi,
        lineage: &Lineage,
    ) -> Result<(Observation, Option<AccountToken>), PullFailure> {
        let signed = api
            .subscription_status(lineage.environment, lineage.store_subscription_id.as_str())
            .await
            .map_err(PullFailure::Api)?;
        let environment = verification::Environment::from(lineage.environment);
        let status = self
            .verified(move |verifier| verifier.verify_status(environment, &signed))
            .await
            .map_err(PullFailure::Unverified)?;
        match decoding::decode_status(&status) {
            Decoded::Observation {
                observation,
                account_token,
            } if observation.lineage == *lineage => Ok((observation, account_token)),
            Decoded::Observation { .. } => Err(PullFailure::Unreadable("inconsistent")),
            Decoded::AwaitsStatus { awaiting, .. } => Err(PullFailure::Unreadable(awaiting.code())),
            Decoded::Silent(silence) => Err(PullFailure::Unreadable(silence.code())),
            Decoded::Unsupported(unsupported) => Err(PullFailure::Unreadable(unsupported.code())),
        }
    }

    // Whether the deployment holds an in-app purchase key for the App Store Server API.
    pub fn has_store_api(&self) -> bool {
        self.api.is_some()
    }

    // §7 steps 2 and 3: pulls a subscription's current state from Apple and applies it without a claim, advancing
    // `verifiedAt` even when nothing changed.
    pub async fn pull_for_sweep(&self, lineage: &Lineage) -> SweepPull {
        SweepPull::new(self.pull_and_apply(lineage, None).await)
    }

    // §7 step 4: reads one page of Apple's notification history for `environment`, returning `None` while no API key
    // is configured.
    pub async fn notification_history(
        &self,
        environment: Environment,
        request: &NotificationHistoryRequest,
        pagination_token: Option<&str>,
    ) -> Option<Result<NotificationHistoryPage, ApiFailure>> {
        let api = self.api.as_ref()?;
        Some(
            api.notification_history(environment, request, pagination_token)
                .await,
        )
    }

    // §4: the account a claim bound, written to the App Store as the lineage's app account token, then cleared from
    // what the ledger owes. A failure of the API as a whole leaves the hint as it was, owed for the next pass; a
    // refusal of this hint makes it wait, and its fifth abandons it. One `store.hint` line logs it.
    pub async fn write_store_hint(&self, hint: &StoreHint) -> HintWritten {
        let started = Instant::now();
        let written = match &self.api {
            None => HintWritten::StoreApiUnavailable,
            Some(api) => match api
                .set_app_account_token(
                    hint.lineage.environment,
                    hint.lineage.store_subscription_id.as_str(),
                    hint.account_id.as_str(),
                )
                .await
            {
                Err(failure) if failure.of_the_api() => HintWritten::WriteFailed(failure),
                Err(failure) => match self.ledger.count_store_hint_refusal(hint).await {
                    Ok(HintRefusal::WaitsToRetry) => HintWritten::Refused(failure),
                    Ok(HintRefusal::Abandoned) => HintWritten::Abandoned(failure),
                    Err(unrecorded) => HintWritten::Unrecorded(unrecorded),
                },
                Ok(()) => match self.ledger.clear_store_hint(hint).await {
                    Ok(()) => HintWritten::Written,
                    Err(unrecorded) => HintWritten::Unrecorded(unrecorded),
                },
            },
        };
        written.log(
            hint.lineage.environment,
            started.elapsed(),
            &self.recurring_failures,
        );
        written
    }

    // The hints the sweep writes this pass: every hint no longer owed is dropped first, its subscription bound to
    // another account since (§4), then at most `limit` of each environment's rest are read, the longest owed first, so
    // hints one environment's API keeps failing never crowd out the other's. Each is logged as a `store.hint` line, and
    // a ledger that does not answer is reported once in a while.
    pub async fn store_hints_due(&self, limit: i64) -> Result<Vec<StoreHint>, StorageError> {
        let read = async {
            let forgotten = self.ledger.forget_stale_store_hints().await?;
            let mut due = self
                .ledger
                .store_hints(Environment::Production, limit)
                .await?;
            due.extend(self.ledger.store_hints(Environment::Sandbox, limit).await?);
            Ok::<_, StorageError>((forgotten, due))
        };
        match read.await {
            Ok((forgotten, due)) => {
                if forgotten > 0 {
                    tracing::info!(
                        operation = HINT,
                        outcome = "forgotten",
                        hints = forgotten,
                        "{HINT}"
                    );
                }
                Ok(due)
            }
            Err(failure) => {
                let sentry_event_id = self.recurring_failures.report(
                    sentry::Level::Error,
                    HINT,
                    failure.code(),
                    failure.sqlstate(),
                );
                tracing::error!(
                    operation = HINT,
                    outcome = "unread",
                    code = failure.code(),
                    sqlstate = failure.sqlstate(),
                    sentry_event_id,
                    "{HINT}"
                );
                Err(failure)
            }
        }
    }
}

// Why a pull gave no state to apply.
enum PullFailure {
    Api(ApiFailure),
    // Apple's payloads did not verify.
    Unverified(verification::Refusal),
    // They verified, and state nothing the decoder reads as the lineage's state.
    Unreadable(&'static str),
}

impl PullFailure {
    fn code(&self) -> &'static str {
        match self {
            PullFailure::Api(failure) => failure.code(),
            PullFailure::Unverified(refusal) => refusal.code(),
            PullFailure::Unreadable(code) => code,
        }
    }

    fn scope(&self) -> PullScope {
        match self {
            PullFailure::Api(failure) if failure.of_the_api() => PullScope::Environment,
            _ => PullScope::Subscription,
        }
    }
}

// What writing one owed hint came to.
#[derive(Debug, PartialEq)]
pub enum HintWritten {
    Written,
    // The deployment holds no key for the App Store Server API.
    StoreApiUnavailable,
    // The API failed as it would for any hint of its environment, as when Apple does not answer; the hint stays owed.
    WriteFailed(ApiFailure),
    // Apple refused this hint: it waits 1, 2, 4 or 8 hours before it is written again.
    Refused(ApiFailure),
    // Apple refused it a fifth time: it is never written again.
    Abandoned(ApiFailure),
    // The ledger did not record what Apple answered; the hint is owed as it was, and a hint Apple took is written
    // again, which sets the same token.
    Unrecorded(StorageError),
}

impl HintWritten {
    // A refusal that waits is a warning alone; an abandoned hint is an Issue of its own; a failing Apple or ledger
    // reports at most once in a while.
    fn log(&self, environment: Environment, elapsed: Duration, recurring_failures: &Throttle) {
        let store = Store::AppStore.name();
        let duration_ms = (elapsed.as_secs_f64() * 100_000.0).round() / 100.0;
        let (outcome, code, sqlstate) = match self {
            HintWritten::Written => ("written", None, None),
            HintWritten::StoreApiUnavailable => ("store_api_unavailable", None, None),
            HintWritten::WriteFailed(failure) => ("write_failed", Some(failure.code()), None),
            HintWritten::Refused(failure) => ("refused", Some(failure.code()), None),
            HintWritten::Abandoned(failure) => ("abandoned", Some(failure.code()), None),
            HintWritten::Unrecorded(failure) => {
                ("unrecorded", Some(failure.code()), failure.sqlstate())
            }
        };
        let sentry_event_id = match (self, code) {
            (HintWritten::Abandoned(_), Some(code)) => {
                telemetry::report_in(Some(environment), sentry::Level::Error, HINT, code, None)
            }
            (HintWritten::WriteFailed(_) | HintWritten::Unrecorded(_), Some(code)) => {
                recurring_failures.report_in(
                    Some(environment),
                    sentry::Level::Error,
                    HINT,
                    code,
                    sqlstate,
                )
            }
            _ => None,
        };
        // tracing fixes a line's level at the call, so the line is written once, placed below.
        macro_rules! hint_line {
            ($level:ident) => {
                tracing::$level!(
                    operation = HINT,
                    store,
                    store_environment = environment.name(),
                    outcome,
                    code,
                    sqlstate,
                    duration_ms,
                    sentry_event_id,
                    "{HINT}"
                )
            };
        }
        match self {
            HintWritten::Written => hint_line!(info),
            HintWritten::StoreApiUnavailable | HintWritten::Refused(_) => hint_line!(warn),
            HintWritten::WriteFailed(_)
            | HintWritten::Abandoned(_)
            | HintWritten::Unrecorded(_) => {
                hint_line!(error)
            }
        }
    }
}

// Requests a TEST notification from Apple and polls its delivery status until Apple records a send attempt or the
// poll budget runs out. Never exposes the token, signed payload, key, or raw Apple error body.
pub async fn run_test_notification(
    api: &dyn AppStoreApi,
    environment: Environment,
    max_polls: usize,
    poll_every: Duration,
) -> TestNotificationOutcome {
    let token = match api.request_test_notification(environment).await {
        Ok(token) => token,
        Err(failure) => return TestNotificationOutcome::RequestFailed(failure),
    };
    let polls = max_polls.max(1);
    let mut last_server_error = None;
    for poll in 0..polls {
        match api.test_notification_status(environment, &token).await {
            Ok(status) => {
                last_server_error = None;
                if let Some(last) = status.send_attempts.last() {
                    if last.result == Some(SendAttemptResult::Success) {
                        return TestNotificationOutcome::Delivered {
                            attempts: status.send_attempts.len(),
                        };
                    }
                    return TestNotificationOutcome::DeliveryFailed {
                        attempts: status.send_attempts.len(),
                        result: last.result,
                    };
                }
            }
            Err(ApiFailure::NotFound) => {
                last_server_error = None;
            }
            Err(ApiFailure::ServerError) => {
                last_server_error = Some(ApiFailure::ServerError);
            }
            Err(failure) => return TestNotificationOutcome::StatusFailed(failure),
        }
        if poll + 1 < polls {
            tokio::time::sleep(poll_every).await;
        }
    }
    match last_server_error {
        Some(failure) => TestNotificationOutcome::StatusFailed(failure),
        None => TestNotificationOutcome::Pending,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestNotificationOutcome {
    Delivered {
        attempts: usize,
    },
    DeliveryFailed {
        attempts: usize,
        result: Option<SendAttemptResult>,
    },
    Pending,
    RequestFailed(ApiFailure),
    StatusFailed(ApiFailure),
}

impl TestNotificationOutcome {
    pub fn succeeded(self) -> bool {
        matches!(self, TestNotificationOutcome::Delivered { .. })
    }

    pub fn log(self, environment: Environment, elapsed: Duration) {
        let store = Store::AppStore.name();
        let store_environment = environment.name();
        let duration_ms = (elapsed.as_secs_f64() * 100_000.0).round() / 100.0;
        let (outcome, code, send_attempt_result, attempts) = match self {
            TestNotificationOutcome::Delivered { attempts } => (
                "delivered",
                None,
                Some(SendAttemptResult::Success.code()),
                Some(attempts),
            ),
            TestNotificationOutcome::DeliveryFailed { attempts, result } => (
                "delivery_failed",
                None,
                result.map(SendAttemptResult::code),
                Some(attempts),
            ),
            TestNotificationOutcome::Pending => ("pending", None, None, Some(0)),
            TestNotificationOutcome::RequestFailed(failure) => {
                ("request_failed", Some(failure.code()), None, None)
            }
            TestNotificationOutcome::StatusFailed(failure) => {
                ("status_failed", Some(failure.code()), None, None)
            }
        };
        macro_rules! test_notification_line {
            ($level:ident) => {
                tracing::$level!(
                    operation = TEST_NOTIFICATION,
                    store,
                    store_environment,
                    outcome,
                    code,
                    send_attempt_result,
                    attempts,
                    duration_ms,
                    "{TEST_NOTIFICATION}"
                )
            };
        }
        match self {
            TestNotificationOutcome::Delivered { .. } => test_notification_line!(info),
            TestNotificationOutcome::Pending => test_notification_line!(warn),
            TestNotificationOutcome::DeliveryFailed { .. }
            | TestNotificationOutcome::RequestFailed(_)
            | TestNotificationOutcome::StatusFailed(_) => test_notification_line!(error),
        }
    }
}
