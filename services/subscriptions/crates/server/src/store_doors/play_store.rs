// Google Play's way into the ledger (spec §8a). A message and a claim only name a purchase; how it stands is read from the
// Google Play Developer API each time, and that reading is the one statement the ledger takes, so messages that are lost,
// late, repeated or out of order come to the same.

use std::str;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::{
    Environment, Lineage, Observation, ObservedPeriod, Store, StoreSubscriptionId,
    StoreTransactionId,
};
use play_store::developer_api::{ApiFailure, PlayStoreApi};
use play_store::purchase::{
    LineageStart, Order, Payment, PurchaseToken, Statement, SubscriptionPurchase, Unreadable,
};
use play_store::push::{Message, PushVerifier, Refusal, Subject, Unproven};
use sentry::{Hub, SentryFutureExt};
use serde::Deserialize;
use serde_json::json;
use storage::{
    AccountClaim, Applied, EarlierPurchase, KeptNotification, Ledger, Observed,
    OwedAcknowledgement, PlayStorePurchase, Receipt, StorageError,
};
use tokio::sync::{Mutex, oneshot};
use tokio_util::task::TaskTracker;
use tracing::Instrument;
use uuid::Uuid;

use super::write::{PullScope, Recorded, SweepPull, Unanswered, Write};
use super::{
    Delivery, KeptOutcome, Outcome, POSTPONED_FOR, REFUSAL_RATE_THRESHOLD, REFUSAL_RATE_WINDOW,
    REPORTED_EVERY, RefusalRate, StoreDoors,
};
use crate::internal::{canonical_id, detached};
use crate::telemetry::Throttle;

const ACKNOWLEDGEMENT: &str = "store.acknowledgement";

// One reading with all its requests: the internal doors answer within 12 s, their write into the ledger included.
const READING_BOUND: Duration = Duration::from_secs(8);

// How many purchases back a reading follows a lineage the ledger does not know. Every one of them had messages of its own,
// so a lineage this long that none of them reached us for is no real one.
const PURCHASES_FOLLOWED: usize = 10;

// A Google that takes no question at all is asked again with the sweep's next pass.
const UNAVAILABLE_FOR: Duration = Duration::from_secs(60);

// How long a message waits, asked about once an hour, for what Google does not tell yet.
const WAITS_AT_MOST: Duration = Duration::from_secs(24 * 60 * 60);

// Google gives the money of a purchase back three days after it without an acknowledgement, so one owed for a day has to
// be looked at.
const OVERDUE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

// How many acknowledgements one pass sends.
const ACKNOWLEDGED_AT_ONCE: i64 = 100;

#[derive(Clone)]
pub struct PlayStoreDoor {
    ledger: Ledger,
    verifier: Arc<PushVerifier>,
    api: Arc<dyn PlayStoreApi>,
    clock: Arc<dyn Fn() -> SystemTime + Send + Sync>,
    // What goes on after its request is answered: messages being applied, and purchases acknowledged.
    under_way: TaskTracker,
    // Google is asked about one purchase at a time, and what it says is written down before it is asked again: no reading is
    // overtaken by a later one, nor by an acknowledgement it did not know of. This orders one process, and one alone
    // serves: compose stops a container before it starts the next. Were two ever to overlap, the ledger still keeps the
    // later purchase in force.
    turn: Arc<Mutex<()>>,
    refusal_rate: Arc<RefusalRate>,
    // What something outside the service can make happen as often as it likes: a refused delivery, a Google that is down.
    recurring_failures: Arc<Throttle>,
}

// `POST /internal/v1/play-store/claims`, which the backend sends for a person whose phone bought or restored (§5.3).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayStoreClaimRequest {
    account_id: String,
    purchase_token: String,
}

// The delivery runs as a task of its own, so neither a client that leaves nor a request past its bound cancels it
// between keeping the message and applying it.
pub(super) async fn notification(
    State(door): State<PlayStoreDoor>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (answer, answered) = oneshot::channel();
    let delivery = {
        let door = door.clone();
        async move {
            let started = Instant::now();
            let delivery = door.deliver(&headers, &body, answer).await;
            delivery.log(started.elapsed());
        }
    };
    door.under_way
        .spawn(delivery.bind_hub(Hub::current()).in_current_span());
    answered.await.unwrap_or_else(|_| {
        let body = Json(json!({ "error": "internal" }));
        (StatusCode::INTERNAL_SERVER_ERROR, body).into_response()
    })
}

// Without a door the deployment lets nobody claim: it holds no key for Google's API.
pub(super) async fn claim(State(doors): State<StoreDoors>, body: Bytes) -> Response {
    detached(async move {
        let started = Instant::now();
        let claim = match &doors.play_store {
            Some(door) => door.claimed(&body).await,
            None => Write::claim(Store::PlayStore, None, Err(Unanswered::StoreApiUnavailable)),
        };
        claim.log(started.elapsed(), &doors.app_store.recurring_failures);
        claim.answer()
    })
    .await
}

impl PlayStoreDoor {
    pub fn new(
        ledger: Ledger,
        verifier: PushVerifier,
        api: Arc<dyn PlayStoreApi>,
        clock: impl Fn() -> SystemTime + Send + Sync + 'static,
    ) -> PlayStoreDoor {
        PlayStoreDoor {
            ledger,
            verifier: Arc::new(verifier),
            api,
            clock: Arc::new(clock),
            under_way: TaskTracker::new(),
            turn: Arc::new(Mutex::new(())),
            refusal_rate: Arc::new(RefusalRate::new(
                REFUSAL_RATE_THRESHOLD,
                REFUSAL_RATE_WINDOW,
            )),
            recurring_failures: Arc::new(Throttle::every(REPORTED_EVERY)),
        }
    }

    pub fn now(&self) -> domain::Instant {
        let millis = (self.clock)()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64);
        domain::Instant::from_epoch_millis(millis)
    }

    // Waits for every message being applied and every acknowledgement on its way, once the listener accepts no more.
    pub async fn drain(&self) {
        self.under_way.close();
        self.under_way.wait().await;
    }

    pub fn deliveries_under_way(&self) -> usize {
        self.under_way.len()
    }

    // §5.1 in order: the token that proves who brings the message, the message kept in the inbox under Google's id for it,
    // the answer, and then its purchase read and applied. Once the inbox holds it the answer is 200 whatever the apply
    // does, since the sweep applies what is left (§7).
    async fn deliver(
        &self,
        headers: &HeaderMap,
        body: &[u8],
        answer: oneshot::Sender<Response>,
    ) -> Delivery {
        let received = self.keep(headers, body).await;
        let (answered, error) = match &received {
            Ok(_) => (StatusCode::OK, None),
            Err(Outcome::Refused { .. }) => (StatusCode::BAD_REQUEST, Some("refused")),
            Err(_) => (StatusCode::SERVICE_UNAVAILABLE, Some("unavailable")),
        };
        let _ = answer.send(match error {
            Some(error) => (answered, Json(json!({ "error": error }))).into_response(),
            None => answered.into_response(),
        });

        let (redelivered, outcome) = match received {
            Ok(Receipt::Kept(kept)) => (Some(false), Outcome::Kept(self.apply_kept(&kept).await)),
            Ok(Receipt::Duplicate(Some(kept))) => {
                (Some(true), Outcome::Kept(self.apply_kept(&kept).await))
            }
            Ok(Receipt::Duplicate(None)) => (Some(true), Outcome::Duplicate),
            Err(outcome) => (None, outcome),
        };
        Delivery {
            store: Store::PlayStore,
            environment: None,
            redelivered,
            payload_differs: None,
            answered,
            outcome,
            delivered_at_ms: self.now().epoch_millis(),
            refused_statements: self.recurring_failures.clone(),
            refusal_rate: self.refusal_rate.clone(),
        }
    }

    async fn keep(&self, headers: &HeaderMap, body: &[u8]) -> Result<Receipt, Outcome> {
        let Ok(body) = str::from_utf8(body) else {
            return Err(Outcome::Refused {
                code: Refusal::Body.code(),
                signed: false,
            });
        };
        let bearer = headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
            .map(|(_, token)| token);
        let message = self
            .verifier
            .verify(bearer, body, (self.clock)())
            .await
            .map_err(|unproven| match unproven {
                Unproven::Refused(refusal) => Outcome::Refused {
                    code: refusal.code(),
                    signed: refusal.after_signature(),
                },
                Unproven::KeysUnreachable => Outcome::Unproven("play_keys_unreachable"),
            })?;

        self.ledger
            .receive(storage::Notification {
                store: Store::PlayStore,
                id: message.id,
                environment: None,
                signed_payload: body.to_owned(),
            })
            .await
            .map_err(Outcome::NotKept)
    }

    // Step 4 for a message the inbox holds, by the door or by the sweep: the purchase it names read and applied in the
    // transaction that settles the message, or the message settled with the code of why nothing applies, or left waiting.
    pub async fn apply_kept(&self, kept: &KeptNotification) -> KeptOutcome {
        let message = match Message::kept(&kept.notification().signed_payload) {
            Ok(message) => message,
            Err(refusal) => {
                return self
                    .settle(kept, refusal.code(), KeptOutcome::Unverifiable)
                    .await;
            }
        };
        let (token, given_back) = match &message.subject {
            Subject::Purchase { token } => (token, None),
            Subject::GivenBack { token, order } => (token, Some(order)),
            Subject::Test => return self.settle(kept, "play_test", KeptOutcome::Settled).await,
            Subject::Unsupported(subject) => {
                return self
                    .settle(kept, subject.code(), KeptOutcome::Unsupported)
                    .await;
            }
        };

        let _turn = self.turn.lock().await;
        let reading = match self.read(token, given_back).await {
            Ok(reading) => reading,
            Err(Unread::StoreUnavailable(failure)) => {
                return self.leave_unread(kept, failure.code()).await;
            }
            Err(Unread::Unreadable(code)) => {
                return match self.wait(kept).await {
                    Ok(true) => KeptOutcome::AwaitsReading(code),
                    Ok(false) => self.settle(kept, code, KeptOutcome::Unsupported).await,
                    Err(failure) => KeptOutcome::Failed(failure),
                };
            }
            Err(Unread::NoPurchase(code)) => {
                return self.settle(kept, code, KeptOutcome::Settled).await;
            }
            Err(Unread::Unpaid) => {
                return self
                    .settle(kept, Unread::UNPAID, KeptOutcome::Settled)
                    .await;
            }
            Err(Unread::Ledger(failure)) => return KeptOutcome::Failed(failure),
        };
        // Google ended the purchase for another one and does not say which: that one's own message does.
        if reading.awaits_successor {
            match self.wait(kept).await {
                Ok(true) => return KeptOutcome::AwaitsSuccessor,
                Ok(false) => {}
                Err(failure) => return KeptOutcome::Failed(failure),
            }
        }

        let (observed, purchase) = reading.observed(None);
        let applied = self
            .ledger
            .apply_purchase_notification(kept, observed, &purchase)
            .await;
        self.acknowledge_after(&applied, &purchase);
        match applied {
            Ok(Applied::Recorded { seqs, .. }) => KeptOutcome::Applied { events: seqs.len() },
            Ok(Applied::Refused(refusal)) => KeptOutcome::Settled(refusal.name()),
            Ok(Applied::AlreadySettled) => KeptOutcome::AlreadySettled,
            Err(failure) => KeptOutcome::Failed(failure),
        }
    }

    // Leaves a message as it is until the sweep's next pass, since Google takes no question now, whatever it is about.
    pub async fn leave_unread(&self, kept: &KeptNotification, code: &'static str) -> KeptOutcome {
        let by_millis = UNAVAILABLE_FOR.as_millis() as i64;
        match self.ledger.postpone(kept, by_millis).await {
            Ok(()) => KeptOutcome::StoreUnavailable(code),
            Err(failure) => KeptOutcome::Failed(failure),
        }
    }

    async fn wait(&self, kept: &KeptNotification) -> Result<bool, StorageError> {
        let by_millis = POSTPONED_FOR.as_millis() as i64;
        let at_most_millis = WAITS_AT_MOST.as_millis() as i64;
        self.ledger
            .postpone_while_young(kept, by_millis, at_most_millis)
            .await
    }

    async fn settle(
        &self,
        kept: &KeptNotification,
        code: &'static str,
        outcome: fn(&'static str) -> KeptOutcome,
    ) -> KeptOutcome {
        match self.ledger.settle(kept, code).await {
            Ok(()) => outcome(code),
            Err(failure) => KeptOutcome::Failed(failure),
        }
    }

    // §4 by claim, in order: the backend's request, the purchase the phone holds read at Google, and the reading applied
    // with the claim. A token nobody but its buyer's phone and Google know proves the purchase is the caller's.
    async fn claimed(&self, body: &[u8]) -> Write {
        let refused =
            |environment, unanswered| Write::claim(Store::PlayStore, environment, Err(unanswered));
        let Ok(PlayStoreClaimRequest {
            account_id,
            purchase_token,
        }) = serde_json::from_slice(body)
        else {
            return refused(None, Unanswered::refused_as_asked("invalid_request"));
        };
        let Some(account_id) = canonical_id(&account_id) else {
            return refused(None, Unanswered::refused_as_asked("invalid_account_id"));
        };
        let Some(token) = PurchaseToken::new(&purchase_token) else {
            let code = Refusal::Token.code();
            return refused(None, Unanswered::invalid_transaction(code, false));
        };

        let claimed = AccountClaim {
            account_id,
            at: self.now(),
        };
        let _turn = self.turn.lock().await;
        let reading = match self.read(&token, None).await {
            Ok(reading) => reading,
            Err(Unread::NoPurchase(code)) => {
                return refused(None, Unanswered::invalid_transaction(code, false));
            }
            Err(Unread::Unpaid) => {
                return refused(
                    None,
                    Unanswered::Refused {
                        status: StatusCode::CONFLICT,
                        answer: "purchase_pending",
                        code: Unread::UNPAID,
                        warned: false,
                    },
                );
            }
            Err(unread) => return refused(None, unread.unanswered()),
        };
        let environment = Some(reading.observation.lineage.environment);
        let outcome = match self.record(reading, Some(claimed)).await {
            Ok(recorded) => recorded.claimed(&self.ledger, account_id).await,
            Err(unanswered) => Err(unanswered),
        };
        Write::claim(Store::PlayStore, environment, outcome)
    }

    // §3.4 for a pulled state: the lineage's purchase in force, read and applied without a claim.
    pub(super) async fn pull_and_apply(&self, lineage: &Lineage) -> Result<Recorded, Unanswered> {
        let _turn = self.turn.lock().await;
        let reading = match PurchaseToken::new(lineage.store_subscription_id.as_str()) {
            Some(first) => self.read(&first, None).await,
            None => Err(Unread::NoPurchase(Refusal::Token.code())),
        };
        self.record(reading.map_err(Unread::unanswered)?, None)
            .await
    }

    // §7 steps 2 and 3, advancing `verifiedAt` even when nothing changed.
    pub async fn pull_for_sweep(&self, lineage: &Lineage) -> SweepPull {
        SweepPull::new(self.pull_and_apply(lineage).await)
    }

    async fn record(
        &self,
        reading: Reading,
        claim: Option<AccountClaim>,
    ) -> Result<Recorded, Unanswered> {
        let (observed, purchase) = reading.observed(claim);
        let applied = self.ledger.apply_purchase(observed, &purchase).await;
        self.acknowledge_after(&applied, &purchase);
        Recorded::new(applied)
    }

    // A purchase that came to be somebody's is acknowledged at once. Whatever keeps it from that, the ledger still owes the
    // acknowledgement and the sweep sends it.
    fn acknowledge_after(
        &self,
        applied: &Result<Applied, StorageError>,
        purchase: &PlayStorePurchase,
    ) {
        let bound = match applied {
            Ok(Applied::Recorded { change, .. }) => change.subscription.account_id().is_some(),
            Ok(Applied::Refused(_) | Applied::AlreadySettled) | Err(_) => false,
        };
        if !bound || !purchase.unacknowledged {
            return;
        }
        let door = self.clone();
        let acknowledging = async move { door.acknowledge_owed().await };
        self.under_way
            .spawn(acknowledging.bind_hub(Hub::current()).in_current_span());
    }

    // §8a: says a word to Google for each purchase that is somebody's and that it waits for one on, the longest waiting
    // first. One Google refuses waits an hour; a Google that takes no question ends the pass, and all stay owed.
    pub async fn acknowledge_owed(&self) -> Acknowledged {
        let mut acknowledged = Acknowledged::default();
        let purchases = match self
            .ledger
            .owed_acknowledgements(ACKNOWLEDGED_AT_ONCE)
            .await
        {
            Ok(purchases) => purchases,
            Err(failure) => {
                AcknowledgementOutcome::Unrecorded(failure).log(None, &self.recurring_failures);
                return acknowledged;
            }
        };
        for owed in purchases {
            let outcome = self.acknowledge(&owed).await;
            outcome.log(Some(&owed), &self.recurring_failures);
            match outcome {
                AcknowledgementOutcome::Acknowledged => acknowledged.taken += 1,
                AcknowledgementOutcome::Refused(_) => acknowledged.refused += 1,
                AcknowledgementOutcome::StoreUnavailable(_)
                | AcknowledgementOutcome::Unrecorded(_) => {
                    acknowledged.cut_short = true;
                    break;
                }
            }
        }
        acknowledged
    }

    async fn acknowledge(&self, owed: &OwedAcknowledgement) -> AcknowledgementOutcome {
        let _turn = self.turn.lock().await;
        let answered = match PurchaseToken::new(owed.token.as_str()) {
            Some(token) => {
                let bought_again_by = owed.bought_again.then_some(&owed.account_id);
                self.api.acknowledge(&token, bought_again_by).await
            }
            None => Err(ApiFailure::NotFound),
        };
        let (outcome, recorded) = match answered {
            Ok(()) => (
                AcknowledgementOutcome::Acknowledged,
                self.ledger.record_acknowledgement(owed).await,
            ),
            Err(failure) if failure.of_the_api() => {
                return AcknowledgementOutcome::StoreUnavailable(failure);
            }
            Err(failure) => (
                AcknowledgementOutcome::Refused(failure),
                self.ledger
                    .postpone_acknowledgement(owed, POSTPONED_FOR.as_millis() as i64)
                    .await,
            ),
        };
        match recorded {
            Ok(()) => outcome,
            Err(failure) => AcknowledgementOutcome::Unrecorded(failure),
        }
    }

    // One reading (§8a): how the purchase in force of the token's lineage stands now, with the order that pays for its
    // period and, for a message that money went back, the order it names. The caller holds the turn until it is written.
    async fn read(
        &self,
        token: &PurchaseToken,
        given_back: Option<&StoreTransactionId>,
    ) -> Result<Reading, Unread> {
        let reading = async {
            let held = self.ledger.play_store_purchase(token.expose()).await?;
            let token = held
                .as_ref()
                .and_then(|held| PurchaseToken::new(held.newest.as_str()))
                .unwrap_or_else(|| token.clone());

            // Google stamps no answer, so a reading is as old as its question.
            let read_at = self.now();
            let purchase = self.purchase(&token).await?;
            match purchase.payment() {
                Payment::Made => {}
                Payment::Awaited => return Err(Unread::Unpaid),
                Payment::GivenUp => return Err(Unread::NoPurchase("play_given_up")),
            }
            let order = self.order(purchase.latest_order_id()?).await?;
            let statement = Statement::new(&purchase, &order, read_at)?;

            let mut beside = Vec::new();
            if let Some(given_back) = given_back {
                beside.push(self.order(given_back.as_str()).await?.period()?);
            }
            let behind = match held {
                Some(held) => Behind {
                    start: LineageStart {
                        first_purchase: held.first,
                        started_at: held.started_at,
                    },
                    earlier: Vec::new(),
                    periods: Vec::new(),
                },
                None => self.behind(&token, &statement, read_at).await?,
            };
            beside.extend(behind.periods);

            // A plan bought again in Google Play itself is its buyer's, whom only the ended one names: whoever has that one
            // now, or else whom the app named at it.
            let holder = match &statement.bought_again_after {
                Some(ended) => self
                    .ledger
                    .play_store_purchase(ended.expose())
                    .await?
                    .and_then(|held| held.account_id),
                None => None,
            };
            let named = statement
                .account
                .as_deref()
                .and_then(|account| Uuid::parse_str(account).ok());
            Ok(Reading {
                read_at,
                hint: holder.or(named),
                awaits_successor: statement.replaced,
                purchase: PlayStorePurchase {
                    token: StoreSubscriptionId::new(token.expose()),
                    started_at: statement.started_at,
                    bought_again_after: statement
                        .bought_again_after
                        .as_ref()
                        .map(|ended| StoreSubscriptionId::new(ended.expose())),
                    unacknowledged: statement.unacknowledged,
                    earlier: behind.earlier,
                },
                observation: statement.observation(behind.start, beside),
            })
        };
        tokio::time::timeout(READING_BOUND, reading)
            .await
            .unwrap_or(Err(Unread::StoreUnavailable(ApiFailure::Unreachable)))
    }

    // Where the lineage of a purchase new to the ledger begins: with the purchase itself, or with the first of those it
    // took the place of, one after another, until one the ledger knows or one Google tells no more of.
    async fn behind(
        &self,
        token: &PurchaseToken,
        statement: &Statement,
        read_at: domain::Instant,
    ) -> Result<Behind, Unread> {
        let mut behind = Behind {
            start: LineageStart {
                first_purchase: StoreSubscriptionId::new(token.expose()),
                started_at: statement.started_at,
            },
            earlier: Vec::new(),
            periods: Vec::new(),
        };
        let mut linked = statement.linked.clone();
        for _ in 0..PURCHASES_FOLLOWED {
            let Some(token) = linked.take() else {
                break;
            };
            if let Some(held) = self.ledger.play_store_purchase(token.expose()).await? {
                behind.start = LineageStart {
                    first_purchase: held.first,
                    started_at: held.started_at,
                };
                break;
            }
            let told = async {
                let purchase = self.purchase(&token).await?;
                let order = self.order(purchase.latest_order_id()?).await?;
                let period = order.period()?;
                Ok((Statement::new(&purchase, &order, read_at)?, period))
            };
            match told.await {
                Ok((earlier, period)) => {
                    behind.start.started_at = earlier.started_at;
                    behind.periods.push(period);
                    linked = earlier.linked;
                }
                Err(Unread::NoPurchase(_) | Unread::Unpaid | Unread::Unreadable(_)) => {}
                Err(unread @ (Unread::StoreUnavailable(_) | Unread::Ledger(_))) => {
                    return Err(unread);
                }
            }
            behind.start.first_purchase = StoreSubscriptionId::new(token.expose());
            behind.earlier.insert(
                0,
                EarlierPurchase {
                    token: behind.start.first_purchase.clone(),
                    started_at: behind.start.started_at,
                },
            );
        }
        Ok(behind)
    }

    async fn purchase(&self, token: &PurchaseToken) -> Result<SubscriptionPurchase, Unread> {
        self.api
            .subscription(token)
            .await
            .map_err(|failure| match failure {
                _ if failure.of_the_api() => Unread::StoreUnavailable(failure),
                ApiFailure::Malformed => Unread::Unreadable(failure.code()),
                _ => Unread::NoPurchase(failure.code()),
            })
    }

    // Google has every order its purchases name: one it does not tell of is not there yet.
    async fn order(&self, order_id: &str) -> Result<Order, Unread> {
        self.api
            .order(order_id)
            .await
            .map_err(|failure| match failure {
                _ if failure.of_the_api() => Unread::StoreUnavailable(failure),
                _ => Unread::Unreadable("play_order_untold"),
            })
    }
}

// What one reading states, with what the ledger keeps of the purchase beside it.
struct Reading {
    read_at: domain::Instant,
    observation: Observation,
    hint: Option<Uuid>,
    purchase: PlayStorePurchase,
    // The purchase in force was replaced by one the ledger has not heard of.
    awaits_successor: bool,
}

impl Reading {
    fn observed(self, claim: Option<AccountClaim>) -> (Observed, PlayStorePurchase) {
        let observed = Observed {
            observation: self.observation,
            hint: self.hint,
            claim,
            pulled_at: Some(self.read_at),
        };
        (observed, self.purchase)
    }
}

// A lineage from before the purchase that was read: its beginning, and the purchases and paid periods the ledger may not
// know, from the first on.
struct Behind {
    start: LineageStart,
    earlier: Vec<EarlierPurchase>,
    periods: Vec<ObservedPeriod>,
}

// Why a reading states nothing.
enum Unread {
    // Google takes no question from us now, whatever it is about.
    StoreUnavailable(ApiFailure),
    // Google has no such purchase, tells no more of it, or its buyer gave it up before paying.
    NoPurchase(&'static str),
    // It waits for its payment, so it is no subscription yet.
    Unpaid,
    // It is there, and what Google says of it is not whole yet or nothing this build reads.
    Unreadable(&'static str),
    Ledger(StorageError),
}

impl Unread {
    const UNPAID: &str = "play_unpaid";

    // What a pull answers with it: a claim refuses what the person holds no purchase for itself.
    fn unanswered(self) -> Unanswered {
        let scope = PullScope::Subscription;
        match self {
            Unread::StoreUnavailable(failure) => Unanswered::PullFailed {
                code: failure.code(),
                scope: PullScope::Store,
            },
            Unread::NoPurchase(code) | Unread::Unreadable(code) => {
                Unanswered::PullFailed { code, scope }
            }
            Unread::Unpaid => Unanswered::PullFailed {
                code: Unread::UNPAID,
                scope,
            },
            Unread::Ledger(failure) => Unanswered::LedgerFailed {
                outcome: "read_failed",
                failure,
            },
        }
    }
}

impl From<StorageError> for Unread {
    fn from(failure: StorageError) -> Unread {
        Unread::Ledger(failure)
    }
}

impl From<Unreadable> for Unread {
    fn from(unreadable: Unreadable) -> Unread {
        Unread::Unreadable(unreadable.code())
    }
}

// What one pass of acknowledgements came to.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Acknowledged {
    pub taken: usize,
    pub refused: usize,
    // Google took no question, or the ledger did not answer.
    pub cut_short: bool,
}

enum AcknowledgementOutcome {
    Acknowledged,
    Refused(ApiFailure),
    StoreUnavailable(ApiFailure),
    // The ledger did not say what is owed or did not take what came of it, and it stays owed as it was: a purchase
    // acknowledged twice is acknowledged.
    Unrecorded(StorageError),
}

impl AcknowledgementOutcome {
    // Its one `store.acknowledgement` line, which names no purchase and no account (§10). One owed for a day is an Issue of
    // its own whatever kept it, since two days more give the money back.
    fn log(&self, owed: Option<&OwedAcknowledgement>, recurring_failures: &Throttle) {
        let store = Store::PlayStore.name();
        let environment = owed.map(|owed| owed.environment);
        let store_environment = environment.map(Environment::name);
        let owed_for_s = owed.map(|owed| owed.owed_for_ms / 1000);
        let overdue = owed_for_s.is_some_and(|owed_for| owed_for >= OVERDUE_AFTER.as_secs() as i64);
        let (outcome, code, sqlstate) = match self {
            AcknowledgementOutcome::Acknowledged => ("acknowledged", None, None),
            AcknowledgementOutcome::Refused(failure) => ("refused", Some(failure.code()), None),
            AcknowledgementOutcome::StoreUnavailable(failure) => {
                ("store_unavailable", Some(failure.code()), None)
            }
            AcknowledgementOutcome::Unrecorded(failure) => {
                ("unrecorded", Some(failure.code()), failure.sqlstate())
            }
        };
        let report = |code| {
            recurring_failures.report_in(
                environment,
                sentry::Level::Error,
                ACKNOWLEDGEMENT,
                code,
                sqlstate,
            )
        };
        let sentry_event_id = match (self, code) {
            (_, Some(_)) if overdue => report("play_acknowledgement_overdue"),
            (
                AcknowledgementOutcome::StoreUnavailable(_) | AcknowledgementOutcome::Unrecorded(_),
                Some(code),
            ) => report(code),
            _ => None,
        };
        // tracing fixes a line's level at the call, so the line is written once, placed below.
        macro_rules! acknowledgement_line {
            ($level:ident) => {
                tracing::$level!(
                    operation = ACKNOWLEDGEMENT,
                    store,
                    store_environment,
                    outcome,
                    code,
                    sqlstate,
                    owed_for_s,
                    overdue = overdue.then_some(true),
                    sentry_event_id,
                    "{ACKNOWLEDGEMENT}"
                )
            };
        }
        match self {
            AcknowledgementOutcome::Acknowledged => acknowledgement_line!(info),
            AcknowledgementOutcome::Refused(_) if !overdue => acknowledgement_line!(warn),
            AcknowledgementOutcome::Refused(_)
            | AcknowledgementOutcome::StoreUnavailable(_)
            | AcknowledgementOutcome::Unrecorded(_) => acknowledgement_line!(error),
        }
    }
}
