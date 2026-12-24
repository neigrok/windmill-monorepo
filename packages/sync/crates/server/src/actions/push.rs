use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::codes::{ErrorCode, RefusalCode};
use sync_core::id::{AccountId, ReplicaId};
use sync_core::limits::{ByteCount, PUSH_MAX_BYTES, PUSH_MAX_INTENTS, PUSH_WORK};
use sync_core::seq::IntentNumber;

use crate::admission::widest_answer::NumberedResult;
use crate::engine::Engine;
use crate::envelope::{Answer, Received};
use crate::errors::{ActionFault, AdmitError, OpenError, Panic, StoreFault};
use crate::ports::inverse::Inverses;
use crate::ports::principal::{Credentials, Session, SessionReplicas};
use crate::ports::product::{Commands, Elsewhere, Projection, Rules};
use crate::ports::runtime::Runtime;
use crate::ports::store::{
    AccountState, Batch, Bound, Epoch, Replica, ReplicaRepository, ResultKey, ResultRepository,
    Store, WriteTransaction,
};
use crate::push::{PushAnswer, PushIntent, PushRequest, Retry};
use crate::refusal::Refusal;

// The bounds on a push, each its constant unless a corpus vector shrinks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PushLimits {
    max_bytes: ByteCount,
    max_intents: usize,
    work: Duration,
}

impl PushLimits {
    pub fn new() -> Self {
        Self {
            max_bytes: PUSH_MAX_BYTES,
            max_intents: PUSH_MAX_INTENTS,
            work: PUSH_WORK,
        }
    }

    pub fn with_max_bytes(self, max_bytes: ByteCount) -> Self {
        Self { max_bytes, ..self }
    }

    pub fn with_max_intents(self, max_intents: usize) -> Self {
        Self {
            max_intents,
            ..self
        }
    }

    pub fn max_bytes(&self) -> ByteCount {
        self.max_bytes
    }

    pub fn max_intents(&self) -> usize {
        self.max_intents
    }

    // Whether a push received at `server_now` has worked its whole bound by `now`.
    pub fn is_spent(&self, server_now: EpochMs, now: EpochMs) -> bool {
        now >= server_now.after(self.work)
    }
}

impl Default for PushLimits {
    fn default() -> Self {
        Self::new()
    }
}

// `POST /v1/sync/push`: a replica's intents, each admitted in a transaction of its own, in ascending `n`.
pub struct Push<'a, E, C, V> {
    engine: &'a E,
    credentials: &'a C,
    session_replicas: &'a V,
    limits: PushLimits,
}

impl<'a, S, R, C, I, E, P, Rt, Cr, V> Push<'a, Engine<S, R, C, I, E, P, Rt>, Cr, V>
where
    S: Store,
    R: Rules<S::ProductStorage>,
    C: Commands<S::ProductStorage>,
    I: Inverses<S::ProductStorage>,
    E: Elsewhere<S::ProductStorage>,
    P: Projection<S::ProductStorage>,
    Rt: Runtime,
    Cr: Credentials,
    V: SessionReplicas,
{
    pub fn new(
        engine: &'a Engine<S, R, C, I, E, P, Rt>,
        credentials: &'a Cr,
        session_replicas: &'a V,
        limits: PushLimits,
    ) -> Self {
        Self {
            engine,
            credentials,
            session_replicas,
            limits,
        }
    }

    // Envelope checks, the replica bound, its intents taken, then acknowledged results pruned and the replica kept.
    pub async fn run(
        &self,
        received: &Received<'_>,
        server_now: EpochMs,
    ) -> Result<Answer, ActionFault> {
        let registry = self.engine.store().registry();
        let envelope = received.envelope(registry, self.credentials).await?;
        let epoch = self.engine.epoch();

        let sessions = match envelope.sessions() {
            Ok(sessions) => sessions,
            Err(code) => return Ok(Answer::refused(code, epoch, server_now)),
        };
        let served = sessions.account();
        let refused = |code| Ok(Answer::error(code, Some(served), epoch, server_now));

        if received.body().len() > self.limits.max_bytes().get() {
            return refused(ErrorCode::RequestTooLarge);
        }
        let request = match PushRequest::new(received.body(), self.limits.max_intents()) {
            Ok(request) => request,
            Err(error) => {
                tracing::info!(%error, "a push body is refused");
                return refused(ErrorCode::from(error));
            }
        };
        if request.account() != served.as_str() {
            tracing::warn!("a push is refused: it names another account than it is served as");
            return refused(ErrorCode::AccountMismatch);
        }

        let closed = |state: AccountState| {
            tracing::info!(
                state = state.name(),
                "a push is refused: its account is closed"
            );
            Ok(Answer::refused(
                ErrorCode::Unauthenticated,
                epoch,
                server_now,
            ))
        };
        let bound = match self.bind(served, request.replica(), server_now).await {
            Ok(bound) => bound,
            Err(OpenError::Fenced) => return closed(AccountState::Fenced),
            Err(OpenError::Erased) => return closed(AccountState::Erased),
            Err(OpenError::Store(fault @ StoreFault::Transient(_))) => {
                tracing::warn!(%fault, "a push took no intent: binding its replica failed");
                return refused(ErrorCode::Unavailable);
            }
            Err(OpenError::Store(fault @ StoreFault::Fault(_))) => {
                tracing::error!(%fault, "a push took no intent: binding its replica failed");
                return refused(ErrorCode::Unavailable);
            }
        };
        if let Err(error) = bound.replica().check_account(served) {
            tracing::warn!(%error, "a push is refused");
            return refused(ErrorCode::ReplicaForeign);
        }

        let answer = match self.take(&request, bound.replica(), epoch, server_now).await {
            Ok(answer) => answer,
            Err(ErrorCode::Unauthenticated) => {
                return Ok(Answer::refused(
                    ErrorCode::Unauthenticated,
                    epoch,
                    server_now,
                ));
            }
            Err(conflict) => {
                if bound.inserted() {
                    self.unbind(bound.replica()).await;
                }
                return refused(conflict);
            }
        };

        self.prune(answer.replica(), request.ack_through()).await;
        self.record(sessions.served(), request.replica()).await;
        Ok(Answer::ok(answer.body(server_now)))
    }

    // Steps 4 and 5: the turns in ascending `n` until one stops the push, then the intent left.
    async fn take(
        &self,
        request: &PushRequest,
        bound: &Replica,
        epoch: &Epoch,
        server_now: EpochMs,
    ) -> Result<PushAnswer, ErrorCode> {
        let (batch, left) = request.split_batch(self.engine.store().registry());
        let mut left = left.map(PushIntent::n);

        let push_response = self.engine.bounds().push_response();
        let mut answer = PushAnswer::new(bound.clone(), epoch.clone(), push_response);
        let mut has_admitted = false;
        let mut texts_sent_again = BTreeSet::new();
        for turn in batch.turns() {
            if has_admitted && self.limits.is_spent(server_now, self.engine.clock().server_now()) {
                left = Some(turn.n());
                break;
            }

            // A write of a text its replica sends again comes after that one, so it is sent again too.
            let texts = turn.texts();
            let admitted = if texts.is_disjoint(&texts_sent_again) {
                let admitted = self.engine.admit(
                    bound.account(),
                    bound.id(),
                    turn.n(),
                    turn.intent(),
                    server_now,
                );
                admitted.await
            } else {
                let refused = self.engine.refuse_numbered(
                    bound.account(),
                    bound.id(),
                    turn.n(),
                    turn.intent(),
                    Refusal::new(RefusalCode::OutOfTurn),
                    server_now,
                );
                refused.await
            };
            let admitted = match admitted {
                Ok(admitted) => admitted,
                Err(error) => return answer.stopped(turn.n(), &error),
            };
            has_admitted |= !admitted.is_stored();
            if admitted.is_recovered() {
                texts_sent_again.extend(texts);
            }

            let result = NumberedResult::new(turn.n(), &admitted.into_json());
            answer = match answer.answered(turn, result)? {
                ControlFlow::Continue(answer) => answer,
                ControlFlow::Break(stopped) => return Ok(stopped),
            };
        }

        let Some(n) = left else {
            return Ok(answer);
        };
        let locked = match self.lock(bound).await {
            Ok(locked) => locked,
            Err(OpenError::Fenced) => return answer.stopped(n, &AdmitError::Fenced),
            Err(OpenError::Erased) => return answer.stopped(n, &AdmitError::Erased),
            Err(OpenError::Store(fault)) => {
                tracing::warn!(n = n.get(), %fault, "a push did not read whether an intent it left is next");
                return Ok(answer.with_retry(Retry::later(n)));
            }
        };
        match locked.check_account(bound.account()).and_then(|()| locked.check_turn(n)) {
            Ok(()) => Ok(answer.left(n, locked.last_n())),
            Err(error) => answer.stopped(n, &error),
        }
    }

    // Step 3 in a transaction of its own: the replica as its lock reads it, inserted when it is absent.
    async fn bind(
        &self,
        account: &AccountId,
        replica: &ReplicaId,
        server_now: EpochMs,
    ) -> Result<Bound, OpenError> {
        let mut transaction = self.engine.write(account).await?;
        let bound = transaction.replicas().bind(replica, account, server_now).await?;
        transaction.commit(Batch::new()).await?;
        Ok(bound)
    }

    // The replica as its lock reads it now; one unbound since stands as before, and the next admission rebinds it.
    async fn lock(&self, bound: &Replica) -> Result<Replica, OpenError> {
        let mut transaction = self.engine.write(bound.account()).await?;
        let locked = transaction.replicas().lock(bound.id()).await?;
        transaction.rollback().await?;

        Ok(locked.unwrap_or_else(|| bound.clone().with_last_n(IntentNumber::ZERO)))
    }

    // Drops this push's new binding with its `409`, nothing admitted under it; one a failure keeps serves the next.
    async fn unbind(&self, bound: &Replica) {
        let unbound = async {
            let mut transaction = match self.engine.write(bound.account()).await {
                Ok(transaction) => transaction,
                Err(OpenError::Fenced | OpenError::Erased) => return Ok(()),
                Err(OpenError::Store(fault)) => return Err(fault),
            };
            let locked = transaction.replicas().lock(bound.id()).await?;
            let stands = locked.is_some_and(|locked| {
                locked.account() == bound.account() && locked.last_n() == bound.last_n()
            });
            if !stands {
                return transaction.rollback().await;
            }
            let first = ResultKey::new(*bound.id(), IntentNumber::FIRST);
            let counted = transaction.results().find(&[first]).await?;
            if !counted.is_empty() {
                return transaction.rollback().await;
            }

            let mut batch = Batch::new();
            batch.drop_replica(*bound.id());
            transaction.commit(batch).await
        };

        if let Err(fault) = Panic::catch(unbound).await {
            tracing::warn!(%fault, "a refused push's binding stays: taking it back failed");
        }
    }

    // Step 6: the results the replica holds by now, in one statement however many there are.
    async fn prune(&self, replica: &Replica, ack_through: IntentNumber) {
        let acknowledged = ack_through.min(replica.last_n());
        if acknowledged == IntentNumber::ZERO {
            return;
        }

        let pruned = async {
            let transaction = match self.engine.write(replica.account()).await {
                Ok(transaction) => transaction,
                Err(OpenError::Fenced | OpenError::Erased) => return Ok(()),
                Err(OpenError::Store(fault)) => return Err(fault),
            };
            let mut batch = Batch::new();
            batch.prune_results(*replica.id(), acknowledged);
            transaction.commit(batch).await
        };
        if let Err(fault) = Panic::catch(pruned).await {
            tracing::warn!(%fault, "a push's acknowledged results stay: pruning them failed");
        }
    }

    // Step 7.
    async fn record(&self, session: &Session, replica: &ReplicaId) {
        let recorded = async { self.session_replicas.record(session.id(), replica).await };
        if let Err(fault) = Panic::catch(recorded).await {
            tracing::warn!(%fault, "a push's session does not name its replica");
        }
    }
}
