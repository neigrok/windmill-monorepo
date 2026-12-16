use std::collections::{BTreeMap, BTreeSet};

use sync_core::clock::EpochMs;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, RecordKey, ReplicaId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::ADMISSION_ATTEMPTS;
use sync_core::seq::IntentNumber;

use crate::admission::access;
use crate::admission::apply::Applied;
use crate::admission::caps::Counts;
use crate::admission::check::Parents;
use crate::admission::command::IntentCall;
use crate::admission::effects::Targets;
use crate::admission::gates::{Contention, Held};
use crate::admission::generated::EffectShape;
use crate::admission::guards;
use crate::admission::identity;
use crate::admission::join::{JoinPass, Observed};
use crate::admission::lifecycle::Deaths;
use crate::admission::locked::LockedView;
use crate::admission::requests::Claim;
use crate::admission::result::{Admitted, Counted, IntentResult, Outcome, Receipt, ReplicaReceipt};
use crate::admission::scoped_receipt::ScopedReceipt;
use crate::admission::sender::{Admission, Sender};
use crate::admission::serial;
use crate::admission::shape::{self, Intent};
use crate::admission::working::{ScopedEffects, Working};
use crate::engine::Engine;
use crate::errors::{
    AdmitError, FaultCause, FaultCount, Panic, RuleError, StoreFault, TransientCause,
};
use crate::ports::call::{Built, FixedIntent, IntentBuilder};
use crate::ports::inverse::Inverses;
use crate::ports::product::{Commands, Declared, Elsewhere, Projection, Rules};
use crate::ports::publisher::Frame;
use crate::ports::runtime::{Compute, Runtime};
use crate::ports::store::{
    Batch, MetaRepository, ReplicaRepository, RequestRepository, ResultRepository,
    RevisionRepository, RowAddress, RowRepository, ScopeHead, ScopeRepository, Store,
    WriteTransaction,
};
use crate::refusal::{Refusal, RefusalCode};

// Why an admission's transaction stopped before its commit.
enum Stop {
    Refused(Refusal),
    Answered(Outcome),
    Rejected(AdmitError),
    Store(StoreFault),
    Contended(Contention),
}

impl Stop {
    // After its rollback: a decided stop keeps its answer; contention takes the rollback's fault.
    fn rolled_back(self, rollback: Result<(), StoreFault>) -> Self {
        let Err(fault) = rollback else {
            return self;
        };

        match self {
            Self::Contended(_) => Self::Store(fault),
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
    R: Rules<S::Write>,
    C: Commands<S::Write>,
    I: Inverses<S::Write>,
    E: Elsewhere<S::Write>,
    P: Projection<S::Write>,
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
    pub async fn admit_built<B: IntentBuilder<S::Write>>(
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

        let mut owners = BTreeSet::from([admission.caller().clone()]);
        let mut contended = Vec::new();
        loop {
            let held = self.gates().hold(&owners, intent.scope()).await;
            let mut held = held.map_err(AdmitError::Transient)?;

            let attempted = self.attempt(admission, builder, intent.clone(), &mut held);
            let contention = match Panic::catch(attempted).await {
                Ok(result) => return Ok(Outcome::Intent(Admitted::Answered(result))),
                Err(Stop::Refused(refusal)) => return self.refuse(admission, refusal).await,
                Err(Stop::Store(fault)) => return self.count_fault(admission, fault).await,
                Err(Stop::Answered(outcome)) => return Ok(outcome),
                Err(Stop::Rejected(error)) => return Err(error),
                Err(Stop::Contended(contention)) => contention,
            };
            drop(held);

            contended.push(contention.contended().clone());
            if contended.len() == ADMISSION_ATTEMPTS {
                let cause = TransientCause::Contended { contended };
                return Err(AdmitError::Transient(StoreFault::Transient(cause)));
            }
            let waited = self.gates().wait_out(contention.contended()).await;
            waited.map_err(AdmitError::Transient)?;
            owners.extend(contention.learned().iter().cloned());
        }
    }

    // One attempt under its gates: one transaction, rolled back at a stop, or committed at step 17 and its
    // frames published. The commit admits the intent, so a publisher that panics changes no answer.
    async fn attempt<B: IntentBuilder<S::Write>>(
        &self,
        admission: &Admission<'_>,
        builder: &B,
        intent: Intent,
        held: &mut Held<'_>,
    ) -> Result<IntentResult, Stop> {
        let working = Working::new(intent, admission.server_now());
        let mut transaction = self.store().write().await?;
        let decided = self.decide(&mut transaction, admission, builder, working, held).await;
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

    // Steps 3.3 to 16 in the attempt's transaction: the batch step 17 commits, frames and answer.
    async fn decide<B: IntentBuilder<S::Write>>(
        &self,
        transaction: &mut S::Write,
        admission: &Admission<'_>,
        builder: &B,
        working: Working,
        held: &mut Held<'_>,
    ) -> Result<(Batch, Vec<Frame>, IntentResult), Stop> {
        let registry = self.binding().registry();
        let caller = admission.caller();
        let origin = admission.origin();

        let receipt = self.bind(transaction, admission).await?;

        let held_tree = match access::tree_locks(working.intent()) {
            Some(locks) => transaction.scopes().lock(&locks).await?,
            None => Vec::new(),
        };
        let working = working.with_locked(held_tree);

        let tree = working.intent().tree().map(ScopeKey::tree);
        let tree = tree.as_ref().and_then(|tree| working.head(tree));
        let scope_locks = access::scope_locks(working.intent(), caller, tree);
        let held_scopes = transaction.scopes().lock(&scope_locks).await?;
        let working = working.with_locked(held_scopes);
        access::refuse(registry, &working, caller, origin)?;

        let no_targets = Targets::default();
        let elsewhere = self.binding().elsewhere();
        let commands = self.binding().commands();
        let inverses = self.binding().inverses();

        let built = {
            let mut locked = LockedView::new(transaction, elsewhere, &working, caller, &no_targets);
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
                let built = shape::check(registry, caller, origin, &intent, working.server_now())?;
                access::refuse_built(working.intent(), &scope_locks, &built)?;

                let working = working.with_intent(admission.signed(built));
                access::refuse(registry, &working, caller, origin)?;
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
        let global_keys = identity::global_keys(registry, &addresses);
        let working = self.hold_global_ids(transaction, working, caller, &global_keys).await?;

        let working = self.hold_rows(transaction, working, &addresses).await?;
        let governed: Vec<ScopeKey> = working
            .intent()
            .deltas()
            .iter()
            .filter(|delta| delta.type_decl().governs())
            .filter_map(|delta| {
                let key = RecordKey::new(delta.type_decl().id(), delta.id().clone());
                identity::governed_tree(&key)
            })
            .collect();
        let governed_trees = if governed.is_empty() {
            Vec::new()
        } else {
            transaction.scopes().find(&governed).await?
        };
        let working = working.with_trees(governed_trees);

        let identified = identity::apply(&working)?;
        let working = working.with_identified(identified);

        let epoch = transaction.meta().find_epoch().await?;
        let (replay, declared) = {
            let view = working.view(caller, origin, &epoch);
            let call = IntentCall::new(&working, view);
            let mut locked = LockedView::new(transaction, elsewhere, &working, caller, &no_targets);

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
        let targets = Targets::new(working.intent().scope(), &declared);

        let governing = targets.governing_ids(registry);
        if !governing.is_empty() {
            transaction.rows().lock_ids(&governing).await?;
        }
        let working = self.see_evidence(transaction, working, caller, &targets).await?;
        let targets = match working.intent().evidence() {
            Some(evidence) => targets.with_seen(&working, evidence, caller),
            None => targets,
        };
        let tree_locks = targets.tree_locks();
        let held_trees = if tree_locks.locks().is_empty() {
            Vec::new()
        } else {
            transaction.scopes().lock(&tree_locks).await?
        };
        let target_locks = targets.locks();
        let held_targets = if target_locks.locks().is_empty() {
            Vec::new()
        } else {
            transaction.scopes().lock(&target_locks).await?
        };
        let working = working.with_locked(held_trees).with_locked(held_targets);
        let working = match working.intent().evidence() {
            Some(_) => working.without_unreadable_trees(caller),
            None => working,
        };
        targets.refuse(&working, caller)?;
        let working = self.read_evidence(transaction, working, caller).await?;

        let call = IntentCall::new(&working, working.view(caller, origin, &epoch));
        let outcome = match (replay, call) {
            (Some(replay), _) => Some(replay.into_outcome()),
            (None, Some(call)) => {
                let mut locked =
                    LockedView::new(transaction, elsewhere, &working, caller, &targets);
                let ran = call.run(commands, inverses, &working, caller, &epoch, &mut locked);
                Some(ran.await?)
            }
            (None, None) => None,
        };
        let working = match outcome {
            Some(outcome) => {
                let effects = ScopedEffects::commanded(working.intent().scope(), outcome.effects());
                let working = working.with_command(outcome);
                self.append(transaction, working, caller, &targets, effects).await?
            }
            None => working,
        };

        let working = self.join(transaction, working).await?;

        let changes = working.staged_changes();
        let checked = {
            let view = working.view(caller, origin, &epoch);
            let mut locked = LockedView::new(transaction, elsewhere, &working, caller, &targets);
            self.binding().rules().check(&view, &changes, &mut locked).await?
        };
        let working = if checked.is_empty() {
            working
        } else {
            let effects = ScopedEffects::checked(working.intent().scope(), &checked);
            let working = self.append(transaction, working, caller, &targets, effects).await?;
            self.join(transaction, working).await?
        };

        let parents = Parents::new(&working)?;
        let unloaded = parents.unloaded(&working);
        let working = self.hold_rows(transaction, working, &unloaded).await?;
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

        let created_trees = identity::created_trees(&working, caller)?;
        let working = created_trees.into_iter().fold(working, Working::with_created_tree);
        targets.refuse_absent(&working)?;

        let revisions_kept = self.binding().revisions_kept();
        let applied = Applied::new(&working, &counts, registry, revisions_kept, &epoch);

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
            .then(|| ScopedReceipt::new(&working, &applied, targets.scopes(), caller, &epoch));
        self.settle(transaction, admission, receipt, &working, applied, scoped).await
    }

    // Step 16, for an intent applied and for a builder that found nothing to write: the one `ok`, kept
    // where its sender finds it again, and the product's tables.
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
        if let Some(scoped) = &scoped {
            scoped.refuse_wide(&result, self.bounds())?;
        }

        let (mut batch, committed, frames) = applied.into_parts(admission.origin(), working);
        if let Some(receipt) = &receipt {
            receipt.store(&result, &mut batch);
        }

        let writes = self.binding().projection().project(&committed);
        self.binding().projection().write(writes, transaction).await?;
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

        let bound = transaction.replicas().bind(replica, caller).await?;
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

    // Step 3.6: every touched global id locked in one ascending statement, then its holders in a
    // scope and outside every scope.
    async fn hold_global_ids(
        &self,
        transaction: &mut S::Write,
        working: Working,
        caller: &AccountId,
        keys: &[RecordKey],
    ) -> Result<Working, Stop> {
        if keys.is_empty() {
            return Ok(working);
        }

        transaction.rows().lock_ids(keys).await?;
        let holders = transaction.rows().find_holders(keys).await?;
        let held_elsewhere = {
            let no_targets = Targets::default();
            let elsewhere = self.binding().elsewhere();
            let mut locked = LockedView::new(transaction, elsewhere, &working, caller, &no_targets);
            elsewhere.held(keys, &mut locked).await?
        };
        Ok(working.with_holders(holders).with_elsewhere(held_elsewhere))
    }

    // Rows locked in one statement, less those the working set holds. A scope no lock found holds none,
    // so nothing under it is asked for: the store answers for an unreadable tree as for an absent one.
    async fn hold_rows(
        &self,
        transaction: &mut S::Write,
        working: Working,
        addresses: &[RowAddress],
    ) -> Result<Working, Stop> {
        let unheld = addresses.iter().filter(|address| {
            working.row(address).is_none() && working.head(address.scope()).is_some()
        });
        let unheld: Vec<RowAddress> = unheld.cloned().collect();
        if unheld.is_empty() {
            return Ok(working);
        }

        let rows = transaction.rows().lock(&unheld).await?;
        Ok(working.with_rows(rows)?)
    }

    // §6.4: what an inverse's evidence and targets name, read before any of it is locked: whose each scope
    // is decides whether a lock may ask for it. An overlay's tree is read too, as step 3 holds it against its
    // death alone; the intent's own scope is held for its writes.
    async fn see_evidence(
        &self,
        transaction: &mut S::Write,
        working: Working,
        caller: &AccountId,
        targets: &Targets,
    ) -> Result<Working, Stop> {
        let Some(evidence) = working.intent().evidence() else {
            return Ok(working);
        };

        let scopes = targets.scopes_to_see(evidence).into_iter();
        let scopes: Vec<ScopeKey> =
            scopes.filter(|scope| scope != working.intent().scope()).collect();
        if scopes.is_empty() {
            return Ok(working);
        }

        let seen = transaction.scopes().find(&scopes).await?;
        Ok(working.with_seen(seen).without_unreadable_trees(caller))
    }

    // §6.4: the rows an inverse's evidence names, locked under a scope a lock holds still, and read without one
    // under a scope that was only seen. Each statement sees what committed before it, so those scopes are seen
    // again after their rows: what an owner writes into a tree once it is closed is never told.
    async fn read_evidence(
        &self,
        transaction: &mut S::Write,
        working: Working,
        caller: &AccountId,
    ) -> Result<Working, Stop> {
        let Some(evidence) = working.intent().evidence() else {
            return Ok(working);
        };

        let (seen, held): (Vec<RowAddress>, Vec<RowAddress>) = evidence
            .addresses()
            .into_iter()
            .partition(|row| working.seen().contains_key(row.scope()));
        let working = self.hold_rows(transaction, working, &held).await?;
        if seen.is_empty() {
            return Ok(working);
        }

        let rows = transaction.rows().find(&seen).await?;
        let scopes: Vec<ScopeKey> = working.seen().keys().cloned().collect();
        let heads = transaction.scopes().find(&scopes).await?;
        let working = working.with_rows(rows)?.with_seen(heads);
        Ok(working.without_unreadable_trees(caller))
    }

    // Generated deltas shaped as an intent's own, then through steps 5 and 6: their global ids held,
    // their rows and governed trees locked, each identified. A scope's refusal is the first in order.
    async fn append(
        &self,
        transaction: &mut S::Write,
        working: Working,
        caller: &AccountId,
        targets: &Targets,
        effects: ScopedEffects,
    ) -> Result<Working, Stop> {
        let registry = self.binding().registry();
        let origin = working.intent().scope();
        let shape = EffectShape::new(registry, origin, targets, self.bounds().effects());
        let shaped = shape.shape(effects, working.generated_bytes());

        let addresses: Vec<RowAddress> =
            shaped.effects().addresses().filter(|address| working.row(address).is_none()).collect();
        let global_keys = identity::global_keys(registry, &addresses);
        let working = self.hold_global_ids(transaction, working, caller, &global_keys).await?;

        let working = self.hold_rows(transaction, working, &addresses).await?;
        let governed: Vec<ScopeKey> = addresses
            .iter()
            .filter(|address| registry.governor() == Some(address.key().type_id()))
            .filter_map(|address| identity::governed_tree(address.key()))
            .collect();
        let governed_trees = if governed.is_empty() {
            Vec::new()
        } else {
            transaction.scopes().find(&governed).await?
        };
        let working = working.with_trees(governed_trees);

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
            let mut transaction = self.store().write().await?;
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
            let mut transaction = self.store().write().await?;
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
        }
    }
}
