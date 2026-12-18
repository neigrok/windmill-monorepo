use std::collections::BTreeMap;

use sync_core::clock::EpochMs;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, ReplicaId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::ADMISSION_READS;
use sync_core::seq::IntentNumber;

use crate::admission::access::{self, Clearance, ScopePasses};
use crate::admission::apply::Applied;
use crate::admission::caps::Counts;
use crate::admission::check::Parents;
use crate::admission::command::IntentCall;
use crate::admission::effects::{Declarations, Targets};
use crate::admission::gates::{Attempts, Contention, Held};
use crate::admission::generated::EffectShape;
use crate::admission::guards;
use crate::admission::identity;
use crate::admission::join::{JoinPass, Observed};
use crate::admission::lifecycle::Deaths;
use crate::admission::locked::LockedView;
use crate::admission::moment::Moment;
use crate::admission::requests::Claim;
use crate::admission::result::{Admitted, Counted, IntentResult, Outcome, Receipt, ReplicaReceipt};
use crate::admission::rows::KnownRows;
use crate::admission::scoped_receipt::ScopedReceipt;
use crate::admission::sender::{Admission, Sender};
use crate::admission::serial;
use crate::admission::shape::{self, Intent};
use crate::admission::widest_answer::WidestAnswer;
use crate::admission::working::{ScopedEffects, Working};
use crate::engine::Engine;
use crate::errors::{
    AdmitError, FaultCause, FaultCount, OpenError, Panic, RuleError, StoreFault, TransientCause,
};
use crate::ports::call::{Built, FixedIntent, IntentBuilder};
use crate::ports::inverse::{Evidence, Inverses};
use crate::ports::product::{Commands, Declared, Elsewhere, Origin, Projection, Rules};
use crate::ports::publisher::Frame;
use crate::ports::runtime::{Compute, Runtime};
use crate::ports::store::{
    Batch, ReplicaRepository, RequestRepository, ResultRepository, RevisionRepository, RowAddress,
    RowRepository, ScopeHead, ScopeRepository, Store, WriteTransaction,
};
use crate::refusal::{Refusal, RefusalCode};

// Why an admission's transaction stopped before its commit.
enum Stop {
    Refused(Refusal),
    Answered(Outcome),
    Rejected(AdmitError),
    Store(StoreFault),
    Contended(Contention),
    Moved(Vec<ScopeKey>),
}

impl Stop {
    // After its rollback: a decided stop keeps its answer; contention and a moved read take the rollback's fault.
    fn rolled_back(self, rollback: Result<(), StoreFault>) -> Self {
        let Err(fault) = rollback else {
            return self;
        };

        match self {
            Self::Contended(_) | Self::Moved(_) => Self::Store(fault),
            Self::Refused(_) | Self::Answered(_) | Self::Rejected(_) | Self::Store(_) => {
                tracing::warn!(%fault, "a stopped admission's rollback failed; its answer stands");
                self
            }
        }
    }
}

impl From<StoreFault> for Stop {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

// An erased account's write opens no more: whatever it was, the admission is answered as erased.
impl From<OpenError> for Stop {
    fn from(error: OpenError) -> Self {
        match error {
            OpenError::Erased => Self::Rejected(AdmitError::Erased),
            OpenError::Store(fault) => Self::Store(fault),
        }
    }
}

impl From<Panic> for Stop {
    fn from(panic: Panic) -> Self {
        Self::Store(StoreFault::from(panic))
    }
}

impl From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<AdmitError> for Stop {
    fn from(error: AdmitError) -> Self {
        Self::Rejected(error)
    }
}

impl From<RuleError> for Stop {
    fn from(error: RuleError) -> Self {
        match error {
            RuleError::Refused(refusal) => Self::Refused(refusal),
            RuleError::Store(fault) => Self::Store(fault),
        }
    }
}

impl<S, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt>
where
    S: Store,
    R: Rules<S::ProductStorage>,
    C: Commands<S::ProductStorage>,
    I: Inverses<S::ProductStorage>,
    E: Elsewhere<S::ProductStorage>,
    P: Projection<S::ProductStorage>,
    Rt: Runtime,
{
    // engine.md §6.1: a replica's numbered intent at the one `serverNow` its push read, admitted whole,
    // refused, or stopped by a fault. `Engine::call` admits the server's own.
    pub async fn admit(
        &self,
        caller: &AccountId,
        replica: &ReplicaId,
        n: IntentNumber,
        intent: &Json,
        server_now: EpochMs,
    ) -> Result<Admitted, AdmitError> {
        let sender = Sender::Replica {
            replica: *replica,
            n,
            digest: PayloadDigest::new(&Canonical::new(intent)),
        };
        let admission = Admission::new(caller, sender, server_now);

        match self.admit_built(&admission, &FixedIntent::new(intent)).await? {
            Outcome::Intent(admitted) => Ok(admitted),
            Outcome::Request(_) | Outcome::Fault(_) => {
                unreachable!("a replica's intent is part of no call")
            }
        }
    }

    // One admission from either sender: the intent its builder opens, through steps 1 and 2, then its
    // attempts. A panic is caught around the opening and around each transaction, where it is a fault
    // (§6.6) like any other: an attempt's is counted under the gates the attempt held.
    pub async fn admit_built<B: IntentBuilder<S::ProductStorage>>(
        &self,
        admission: &Admission<'_>,
        builder: &B,
    ) -> Result<Outcome, AdmitError> {
        let opened = Panic::catch(async {
            let opened = shape::open(
                self.binding().registry(),
                admission.caller(),
                admission.origin(),
                &builder.initial(),
                admission.server_now(),
            );
            Ok::<_, StoreFault>(opened)
        });
        let intent = match opened.await {
            Ok(Ok(intent)) => admission.signed(intent),
            Ok(Err(refusal)) => return self.refuse(admission, refusal).await,
            Err(fault) => return self.count_fault(admission, fault).await,
        };

        let mut attempts = Attempts::new(admission.caller());
        loop {
            let held = self.gates().hold(attempts.owners()).await;
            let mut held = held.map_err(AdmitError::Transient)?;

            let attempted = self.attempt(admission, builder, &intent, &mut held);
            let contention = match Panic::catch(attempted).await {
                Ok(result) => return Ok(Outcome::Intent(Admitted::Answered(result))),
                Err(Stop::Refused(refusal)) => return self.refuse(admission, refusal).await,
                Err(Stop::Store(fault)) => return self.count_fault(admission, fault).await,
                Err(Stop::Answered(outcome)) => return Ok(outcome),
                Err(Stop::Rejected(error)) => return Err(error),
                Err(Stop::Contended(contention)) => contention,
                Err(Stop::Moved(_)) => unreachable!("an attempt reads again what moved"),
            };
            drop(held);

            attempts = attempts.rerun_after(&contention).map_err(AdmitError::Transient)?;
            let waited = self.gates().wait_out(contention.contended()).await;
            waited.map_err(AdmitError::Transient)?;
        }
    }

    // One attempt under its gates, made again while a head it read beside rows moved, `ADMISSION_READS` times at most.
    async fn attempt<B: IntentBuilder<S::ProductStorage>>(
        &self,
        admission: &Admission<'_>,
        builder: &B,
        intent: &Intent,
        held: &mut Held<'_>,
    ) -> Result<IntentResult, Stop> {
        let mut moved = Vec::new();
        for _ in 0..ADMISSION_READS {
            match self.transact(admission, builder, intent.clone(), held).await {
                Err(Stop::Moved(scopes)) => moved = scopes,
                decided => return decided,
            }
        }

        let cause = TransientCause::Moved { scopes: moved };
        Err(Stop::Store(StoreFault::Transient(cause)))
    }

    // One transaction, rolled back at a stop or committed at step 17; a publisher's panic after it changes no answer.
    async fn transact<B: IntentBuilder<S::ProductStorage>>(
        &self,
        admission: &Admission<'_>,
        builder: &B,
        intent: Intent,
        held: &mut Held<'_>,
    ) -> Result<IntentResult, Stop> {
        let working = Working::new(admission.caller(), intent, admission.server_now());
        let mut transaction = self.write(admission.caller()).await?;
        let mut moment = Moment::new();
        let decided = self
            .decide(
                &mut transaction,
                admission,
                builder,
                working,
                held,
                &mut moment,
            )
            .await;
        let decided = self.as_of_one_moment(&mut transaction, &moment, decided).await;
        let (batch, frames, result) = match decided {
            Ok(decided) => decided,
            Err(stop) => {
                let rolled_back = transaction.rollback().await;
                return Err(stop.rolled_back(rolled_back));
            }
        };

        transaction.commit(batch).await?;

        let published = Panic::catch(async {
            self.publisher().publish(&frames);
            Ok::<(), Panic>(())
        });
        if let Err(panic) = published.await {
            tracing::error!(%panic, "an admission stands, its frames not all published");
        }
        Ok(result)
    }

    // An answer stands while the closing read finds each head it read beside unmoved; a stop of nothing read stands.
    async fn as_of_one_moment(
        &self,
        transaction: &mut S::Write,
        moment: &Moment,
        decided: Result<(Batch, Vec<Frame>, IntentResult), Stop>,
    ) -> Result<(Batch, Vec<Frame>, IntentResult), Stop> {
        match &decided {
            Ok(_) | Err(Stop::Refused(_)) => {}
            Err(
                Stop::Answered(_)
                | Stop::Rejected(_)
                | Stop::Store(_)
                | Stop::Contended(_)
                | Stop::Moved(_),
            ) => return decided,
        }
        let scopes = moment.scopes();
        if scopes.is_empty() {
            return decided;
        }

        let closing = transaction.scopes().find(&scopes).await?;
        let moved = moment.moved(&closing);
        if !moved.is_empty() {
            return Err(Stop::Moved(moved));
        }
        decided
    }

    // Steps 3.3 to 16 in the attempt's transaction: the batch step 17 commits, frames and answer.
    async fn decide<B: IntentBuilder<S::ProductStorage>>(
        &self,
        transaction: &mut S::Write,
        admission: &Admission<'_>,
        builder: &B,
        working: Working,
        held: &mut Held<'_>,
        moment: &mut Moment,
    ) -> Result<(Batch, Vec<Frame>, IntentResult), Stop> {
        let registry = self.binding().registry();
        let origin = admission.origin();

        let receipt = self.bind(transaction, admission).await?;
        let working = self.hold_scope(transaction, working, origin).await?;

        let no_targets = Targets::default();
        let elsewhere = self.binding().elsewhere();
        let commands = self.binding().commands();
        let inverses = self.binding().inverses();

        let built = {
            let mut locked = LockedView::new(
                transaction,
                registry,
                elsewhere,
                &working,
                &no_targets,
                moment,
            );
            builder.build(working.server_now(), &mut locked).await?
        };
        let (built_intent, built_detail) = match built {
            Built::Initial if working.intent().is_empty() => {
                return Err(Stop::Refused(Refusal::new(RefusalCode::Invalid)));
            }
            Built::Initial => (None, None),
            Built::Intent(intent) => (Some(intent), None),
            Built::Deltas(deltas) => {
                let scope = working.intent().scope().place().reference();
                (Some(deltas.to_intent(&scope)), deltas.detail().cloned())
            }
            Built::Nothing { detail } => {
                let working = working.with_built_detail(detail);
                let applied = Applied::nothing();
                return self.settle(transaction, admission, receipt, &working, applied, None).await;
            }
        };
        let working = match built_intent {
            Some(intent) => {
                let now = working.server_now();
                let built = shape::check(registry, admission.caller(), origin, &intent, now)?;
                access::refuse_built(working.intent(), &built)?;

                let working = working.with_intent(admission.signed(built));
                Clearance::new(registry, &working, origin)?;
                working
            }
            None => working,
        };
        let working = working.with_built_detail(built_detail);

        let addresses: Vec<RowAddress> = working
            .intent()
            .record_keys()
            .into_iter()
            .map(|key| RowAddress::new(working.intent().scope().clone(), key))
            .collect();
        let working = self.hold_rows(transaction, moment, working, &addresses).await?;
        let working = self.claim_ids(transaction, moment, working, &addresses).await?;

        let identified = identity::apply(&working)?;
        let working = working.with_identified(identified);

        let epoch = self.epoch();
        let (replay, declared) = {
            let view = working.view(origin, epoch);
            let call = IntentCall::new(&working, view);
            let mut locked = LockedView::new(
                transaction,
                registry,
                elsewhere,
                &working,
                &no_targets,
                moment,
            );

            let replay = match &call {
                Some(call) => call.find_replay(commands, &mut locked).await?,
                None => None,
            };
            if replay.is_none() {
                guards::hold(registry, &working)?;
            }

            let by_rules = self.binding().rules().declare(&view, &mut locked).await?;
            let by_command = match (&replay, &call) {
                (Some(replay), _) => replay.declared().clone(),
                (None, Some(call)) => call.declare(commands, inverses, &mut locked).await?,
                (None, None) => Declared::default(),
            };
            (replay, [by_rules, by_command])
        };
        let intent = working.intent();
        let declarations = Declarations::new(intent.scope(), &declared, intent.evidence());
        let working = self.hold_targets(transaction, working, &declarations).await?;
        let targets = declarations.settled(working.scopes());

        let evidence = working.intent().evidence().map(Evidence::addresses).unwrap_or_default();
        let working = self.hold_rows(transaction, moment, working, &evidence).await?;

        let call = IntentCall::new(&working, working.view(origin, epoch));
        let outcome = match (replay, call) {
            (Some(replay), _) => Some(replay.into_outcome()),
            (None, Some(call)) => {
                let mut locked =
                    LockedView::new(transaction, registry, elsewhere, &working, &targets, moment);
                let ran = call.run(commands, inverses, &working, epoch, &mut locked);
                Some(ran.await?)
            }
            (None, None) => None,
        };
        let working = match outcome {
            Some(outcome) => {
                let effects = ScopedEffects::commanded(working.intent().scope(), outcome.effects());
                let working = working.with_command(outcome);
                self.append(transaction, moment, working, &targets, effects).await?
            }
            None => working,
        };

        let working = self.join(transaction, working).await?;

        let changes = working.staged_changes();
        let checked = {
            let view = working.view(origin, epoch);
            let mut locked =
                LockedView::new(transaction, registry, elsewhere, &working, &targets, moment);
            self.binding().rules().check(&view, &changes, &mut locked).await?
        };
        let working = if checked.is_empty() {
            working
        } else {
            let effects = ScopedEffects::checked(working.intent().scope(), &checked);
            let working = self.append(transaction, moment, working, &targets, effects).await?;
            self.join(transaction, working).await?
        };

        let parents = Parents::new(&working)?;
        let unloaded = parents.unloaded(&working);
        let working = self.hold_rows(transaction, moment, working, &unloaded).await?;
        parents.refuse_dead(&working)?;

        let groups = serial::groups(working.records());
        let greatest = if groups.is_empty() {
            BTreeMap::new()
        } else {
            transaction.rows().find_max_serials(&groups).await?
        };
        let numbered = serial::assign(working.records(), &greatest);
        let working = working.with_numbered(&numbered);

        let counts = Counts::new(&working)?;
        counts.refuse_growth(&working)?;

        let created_trees = identity::created_trees(&working)?;
        let working = created_trees.into_iter().fold(working, Working::with_created_tree);
        targets.refuse_absent(&working)?;

        let revisions_kept = self.binding().revisions_kept();
        let applied = Applied::new(&working, &counts, registry, revisions_kept, epoch);

        let deaths = Deaths::new(&working)?;
        let applied = if deaths.is_empty() {
            applied
        } else {
            let trees = deaths.trees();
            let locked_trees = transaction.scopes().lock(&deaths.tree_locks()).await?;
            let locked_overlays = transaction.scopes().lock_governed(&trees).await?;
            let locked: Vec<ScopeHead> = locked_trees
                .iter()
                .map(|held| held.head().clone())
                .chain(locked_overlays)
                .collect();
            held.try_owners(&locked).map_err(Stop::Contended)?;

            let killed = deaths.kill(applied.batch(), &locked, working.server_now())?;
            applied.with_deaths(killed)
        };

        let scoped = working
            .intent()
            .scoped_effects()
            .then(|| ScopedReceipt::new(&working, &applied, targets.scopes()));
        self.settle(transaction, admission, receipt, &working, applied, scoped).await
    }

    // Step 16: the one `ok`, refused past its bound alone, kept for its sender, and the projection.
    async fn settle(
        &self,
        transaction: &mut S::Write,
        admission: &Admission<'_>,
        receipt: Option<Receipt>,
        working: &Working,
        applied: Applied,
        scoped: Option<ScopedReceipt>,
    ) -> Result<(Batch, Vec<Frame>, IntentResult), Stop> {
        let detail = match &scoped {
            Some(scoped) => Some(scoped.detail(working.detail(), self.bounds())?),
            None => working.detail().cloned(),
        };
        let result = IntentResult::Ok {
            seq: applied.seq(working),
            write: working.write_map(),
            detail,
        };

        let bound = match scoped {
            Some(_) => self.bounds().scoped_response(),
            None => self.bounds().push_response(),
        };
        // A builder's answer that admitted no intent is no push's result.
        if let Some(epoch) = applied.epoch() {
            let alone = WidestAnswer::alone(epoch, working.caller(), &result.to_json());
            if alone.bytes() > bound {
                return Err(Stop::Refused(Refusal::new(RefusalCode::TooLarge)));
            }
        }

        let (mut batch, committed, frames) = applied.into_parts(admission.origin(), working);
        if let Some(receipt) = &receipt {
            receipt.store(&result, &mut batch);
        }

        let writes = self.binding().projection().project(&committed);
        self.binding().projection().write(writes, transaction.product_storage()).await?;
        Ok((batch, frames, result))
    }

    // Steps 3.3 and 4: the caller's replica locked with its next `n`, where a stale `n` answers its stored
    // result; or a call's request locked, where a part stored before or the call's answer stands.
    async fn bind(
        &self,
        transaction: &mut S::Write,
        admission: &Admission<'_>,
    ) -> Result<Option<Receipt>, Stop> {
        let caller = admission.caller();
        let (replica, n, digest) = match admission.sender() {
            Sender::Replica { replica, n, digest } => (replica, n, *digest),
            Sender::Call { part: None, .. } => return Ok(None),
            Sender::Call {
                part: Some(part), ..
            } => {
                let stored = transaction.requests().lock(part.key()).await?;
                return match part.claim(stored, admission.server_now()) {
                    Claim::Run(receipt) => Ok(Some(Receipt::Part(receipt))),
                    Claim::Replayed(part) => Err(Stop::Answered(Outcome::Intent(part))),
                    Claim::Answered(answer) => Err(Stop::Answered(Outcome::Request(answer))),
                };
            }
        };

        let server_now = admission.server_now();
        let bound = transaction.replicas().bind(replica, caller, server_now).await?;
        let bound = bound.replica();
        bound.check_account(caller)?;
        bound.check_turn(*n)?;

        let receipt = ReplicaReceipt::new(bound.clone(), *n, digest);
        if *n > bound.last_n() {
            return Ok(Some(Receipt::Replica(receipt)));
        }

        let stored = transaction.results().find(&[receipt.key()]).await?;
        let answered = stored.iter().find(|stored| stored.digest() == digest);
        match answered.and_then(|stored| stored.result()) {
            Some(result) => {
                let stored = Admitted::Stored(result.clone());
                Err(Stop::Answered(Outcome::Intent(stored)))
            }
            None => Err(Stop::Rejected(AdmitError::Forked {
                replica: *replica,
                n: *n,
            })),
        }
    }

    // The rows the working set lacks, locked or read as their scope is known, and judged by the heads read beside them.
    async fn hold_rows(
        &self,
        transaction: &mut S::Write,
        moment: &mut Moment,
        working: Working,
        addresses: &[RowAddress],
    ) -> Result<Working, Stop> {
        let unheld = addresses.iter().filter(|address| working.row(address).is_none());
        let unheld: Vec<RowAddress> = unheld.cloned().collect();

        let rows = KnownRows::new(transaction, working.scopes());
        let (locked, found) = rows.find(&unheld).await?;
        moment.keep_beside(&found, working.scopes());

        let working = working.with_found(&found);
        let read = found.read_by(working.scopes().reader());
        Ok(working.with_rows(locked)?.with_rows(read)?)
    }

    // Global ids, locked where no held row has them and only then looked up: in another scope, outside every
    // scope and as the tree one would govern. A held row's scope is locked, which keeps its writers out.
    async fn claim_ids(
        &self,
        transaction: &mut S::Write,
        moment: &mut Moment,
        working: Working,
        addresses: &[RowAddress],
    ) -> Result<Working, Stop> {
        let registry = self.binding().registry();
        let fresh = identity::fresh_global_keys(registry, addresses, &working);
        if fresh.is_empty() {
            return Ok(working);
        }

        transaction.rows().lock_ids(&fresh).await?;

        let holders = transaction.rows().find_holders(&fresh).await?;
        let held_elsewhere = {
            let no_targets = Targets::default();
            let elsewhere = self.binding().elsewhere();
            let mut locked = LockedView::new(
                transaction,
                registry,
                elsewhere,
                &working,
                &no_targets,
                moment,
            );
            elsewhere.held(&fresh, &mut locked).await?
        };

        let governing = fresh.iter().filter(|key| registry.governor() == Some(key.type_id()));
        let governed: Vec<ScopeKey> = governing.filter_map(|key| key.governed_tree()).collect();
        let governed_trees = if governed.is_empty() {
            Vec::new()
        } else {
            transaction.scopes().find(&governed).await?
        };

        Ok(working.with_holders(holders).with_elsewhere(held_elsewhere).with_trees(governed_trees))
    }

    // Steps 3.4 to 3.7: judged on an unlocked read before any lock is asked for, then on what the locks hold.
    async fn hold_scope(
        &self,
        transaction: &mut S::Write,
        working: Working,
        origin: &Origin,
    ) -> Result<Working, Stop> {
        let registry = self.binding().registry();

        let trees = working.intent().named_trees();
        let working = self.see(transaction, working, &trees).await?;
        let cleared = Clearance::new(registry, &working, origin)?;

        let working = self.hold(transaction, working, &cleared.passes()).await?;
        Clearance::new(registry, &working, origin)?;

        Ok(working)
    }

    // Step 8's targets and an inverse's evidence, judged and judged again as step 3 judges the intent's scope. A
    // declared tree no scope has is read once more under its governing id, so it is seen or stays absent.
    async fn hold_targets(
        &self,
        transaction: &mut S::Write,
        working: Working,
        declarations: &Declarations,
    ) -> Result<Working, Stop> {
        let trees = declarations.trees_to_read(working.scopes());
        let working = self.see(transaction, working, &trees).await?;

        let governing = declarations.governing_ids(self.binding().registry(), working.scopes());
        let working = if governing.is_empty() {
            working
        } else {
            let absent = declarations.absent_trees(working.scopes());
            transaction.rows().lock_ids(&governing).await?;
            self.see(transaction, working, &absent).await?
        };

        let cleared = declarations.clear(&working)?;
        let working = self.hold(transaction, working, &cleared).await?;
        declarations.clear(&working)?;

        Ok(working)
    }

    async fn see(
        &self,
        transaction: &mut S::Write,
        working: Working,
        scopes: &[ScopeKey],
    ) -> Result<Working, StoreFault> {
        if scopes.is_empty() {
            return Ok(working);
        }

        let seen = transaction.scopes().find(scopes).await?;
        Ok(working.with_seen(scopes, seen))
    }

    async fn hold(
        &self,
        transaction: &mut S::Write,
        working: Working,
        passes: &ScopePasses,
    ) -> Result<Working, StoreFault> {
        let mut working = working;
        for locks in passes.in_order() {
            if locks.is_empty() {
                continue;
            }
            let held = transaction.scopes().lock(locks).await?;
            working = working.with_asked(locks).with_locked(held);
        }
        Ok(working)
    }

    // Generated deltas shaped as an intent's own, then through steps 5 and 6: their rows locked, the ids
    // without one claimed, each identified. A scope's refusal is the first in order.
    async fn append(
        &self,
        transaction: &mut S::Write,
        moment: &mut Moment,
        working: Working,
        targets: &Targets,
        effects: ScopedEffects,
    ) -> Result<Working, Stop> {
        let registry = self.binding().registry();
        let origin = working.intent().scope();
        let shape = EffectShape::new(registry, origin, targets, self.bounds().effects());
        let shaped = shape.shape(effects, working.generated_bytes());

        let addresses: Vec<RowAddress> =
            shaped.effects().addresses().filter(|address| working.row(address).is_none()).collect();
        let working = self.hold_rows(transaction, moment, working, &addresses).await?;
        let working = self.claim_ids(transaction, moment, working, &addresses).await?;

        let appended = identity::apply_effects(&working, shaped.effects())?;
        let working = working.with_appended(appended).with_generated_bytes(shaped.bytes());
        match shaped.into_stop() {
            Some(stop) => Err(Stop::from(stop)),
            None => Ok(working),
        }
    }

    // One step 9 pass: its `{rev}` bases by key, its minted stamp, then the joins, off the loop when
    // text merges.
    async fn join(&self, transaction: &mut S::Write, working: Working) -> Result<Working, Stop> {
        let bases = working.pending_revision_bases();
        let working = if bases.is_empty() {
            working
        } else {
            let revisions = transaction.revisions().find(&bases).await?;
            working.with_revisions(revisions)
        };

        let stamp = match Observed::new(&working) {
            Some(observed) => {
                let minted = self.clock().mint(&observed, working.server_now());
                let minted = minted.map_err(|error| StoreFault::Fault(FaultCause::Clock(error)))?;
                Some(minted)
            }
            None => None,
        };

        let pass = JoinPass::new(working, stamp, self.bounds().record());
        let joined = if pass.merges_text() {
            self.runtime().compute(pass).await?
        } else {
            pass.compute()
        };
        Ok(joined?)
    }

    // Step R: the refusal answered and, for a replica or a call's part, stored in a transaction of its own.
    async fn refuse(
        &self,
        admission: &Admission<'_>,
        refusal: Refusal,
    ) -> Result<Outcome, AdmitError> {
        let result = IntentResult::Refused(refusal);
        match admission.sender() {
            Sender::Replica { .. } | Sender::Call { part: Some(_), .. } => {}
            Sender::Call { part: None, .. } => {
                return Ok(Outcome::Intent(Admitted::Answered(result)));
            }
        }

        let stored = async {
            let mut transaction = self.write(admission.caller()).await?;
            let bound = self.bind(&mut transaction, admission).await;
            let receipt = match bound {
                Ok(Some(receipt)) => receipt,
                Ok(None) => unreachable!("a sender whose answer is kept binds where"),
                Err(stop) => {
                    let rolled_back = transaction.rollback().await;
                    return Err(stop.rolled_back(rolled_back));
                }
            };

            let mut batch = Batch::new();
            receipt.store(&result, &mut batch);
            transaction.commit(batch).await?;
            Ok::<(), Stop>(())
        };

        match Panic::catch(stored).await {
            Ok(()) => Ok(Outcome::Intent(Admitted::Answered(result))),
            Err(Stop::Answered(outcome)) => Ok(outcome),
            Err(Stop::Rejected(error)) => Err(error),
            Err(Stop::Store(fault)) => self.count_fault(admission, fault).await,
            Err(Stop::Refused(_)) => unreachable!("step R refuses nothing of its own"),
            Err(Stop::Contended(_)) => unreachable!("step R takes no other owner's gate"),
            Err(Stop::Moved(_)) => unreachable!("step R reads no scope beside its head"),
        }
    }

    // §6.6: transient records nothing; a replica's fault counts toward `K_POISON`; a call's is final at
    // once, `refused internal`, its part and its request stored together.
    async fn count_fault(
        &self,
        admission: &Admission<'_>,
        fault: StoreFault,
    ) -> Result<Outcome, AdmitError> {
        if let StoreFault::Transient(_) = fault {
            return Err(AdmitError::Transient(fault));
        }
        match admission.sender() {
            Sender::Replica { .. } => {
                tracing::error!(%fault, "an admission of a replica's intent faulted");
            }
            Sender::Call { part, .. } => {
                tracing::error!(%fault, "an admit of a server-origin call faulted");
                if part.is_none() {
                    let result = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
                    return Ok(Outcome::Fault(result));
                }
            }
        }

        let counted = async {
            let mut transaction = self.write(admission.caller()).await?;
            let prior = async {
                let Some(receipt) = self.bind(&mut transaction, admission).await? else {
                    unreachable!("a sender whose answer is kept binds where");
                };
                let prior_faults = match &receipt {
                    Receipt::Replica(receipt) => {
                        let stored = transaction.results().find(&[receipt.key()]).await?;
                        let prior =
                            stored.iter().find(|stored| stored.digest() == receipt.digest());
                        prior.map_or(0, |stored| stored.faults())
                    }
                    Receipt::Part(_) => 0,
                };
                Ok::<_, Stop>((receipt, prior_faults))
            };
            let (receipt, prior_faults) = match prior.await {
                Ok(prior) => prior,
                Err(stop) => {
                    let rolled_back = transaction.rollback().await;
                    return Err(stop.rolled_back(rolled_back));
                }
            };

            let mut batch = Batch::new();
            let counted = receipt.count_fault(prior_faults, &mut batch);
            transaction.commit(batch).await?;
            Ok::<Counted, Stop>(counted)
        };

        match Panic::catch(counted).await {
            Ok(Counted::Poisoned(result)) => Ok(Outcome::Intent(Admitted::Answered(result))),
            Ok(Counted::Ended(result)) => Ok(Outcome::Fault(result)),
            Ok(Counted::Faulted(faults)) => Err(AdmitError::Faulted {
                fault,
                count: FaultCount::Counted(faults),
            }),
            Err(Stop::Answered(outcome)) => Ok(outcome),
            Err(Stop::Rejected(error)) => Err(error),
            Err(Stop::Store(counting)) => Err(AdmitError::Faulted {
                fault,
                count: FaultCount::Uncounted(Box::new(counting)),
            }),
            Err(Stop::Refused(_)) => unreachable!("counting a fault refuses nothing of its own"),
            Err(Stop::Contended(_)) => unreachable!("counting a fault takes no other owner's gate"),
            Err(Stop::Moved(_)) => unreachable!("counting a fault reads no scope beside its head"),
        }
    }
}
