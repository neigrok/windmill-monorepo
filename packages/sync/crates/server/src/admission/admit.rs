use std::collections::{BTreeMap, BTreeSet};

use sync_core::clock::EpochMs;
use sync_core::declarations::commands::EngineCommand;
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
use crate::admission::effects::Targets;
use crate::admission::gates::{Contention, Held};
use crate::admission::guards;
use crate::admission::identity;
use crate::admission::join::{JoinPass, Observed};
use crate::admission::lifecycle::Deaths;
use crate::admission::locked::LockedView;
use crate::admission::requests::Claim;
use crate::admission::result::{Admitted, Counted, IntentResult, Outcome, Receipt, ReplicaReceipt};
use crate::admission::sender::{Admission, Sender};
use crate::admission::serial;
use crate::admission::shape::{self, Intent};
use crate::admission::working::{ScopedEffects, Working};
use crate::engine::Engine;
use crate::errors::{AdmitError, FaultCause, FaultCount, RuleError, StoreFault, TransientCause};
use crate::ports::call::{Built, FixedIntent, IntentBuilder};
use crate::ports::product::{CommandCall, Commands, Elsewhere, Projection, Rules};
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

impl From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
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

impl<S, R, C, E, P, Rt> Engine<S, R, C, E, P, Rt>
where
    S: Store,
    R: Rules<S::Write>,
    C: Commands<S::Write>,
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

    // One admission from either sender: what its builder opens through steps 1 and 2, then its attempts.
    pub async fn admit_built<B: IntentBuilder<S::Write>>(
        &self,
        admission: &Admission<'_>,
        builder: &B,
    ) -> Result<Outcome, AdmitError> {
        let opened = shape::open(
            self.binding().registry(),
            admission.caller(),
            admission.origin(),
            &builder.initial(),
            admission.server_now(),
        );
        let intent = match opened {
            Ok(intent) => admission.signed(intent),
            Err(refusal) => return self.refuse(admission, refusal).await,
        };

        let mut owners = BTreeSet::from([admission.caller().clone()]);
        let mut contended = Vec::new();
        loop {
            let held = self.gates().hold(&owners, intent.scope()).await;
            let mut held = held.map_err(AdmitError::Transient)?;

            let attempted = self.attempt(admission, builder, intent.clone(), &mut held).await;
            let contention = match attempted {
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

    // One attempt under its gates: one transaction, committed at step 17 or rolled back at a stop.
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
        self.publisher().publish(&frames);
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

        let no_targets = BTreeSet::new();
        let built = {
            let mut locked = LockedView::new(transaction, &working, caller, &no_targets);
            builder.build(working.server_now(), &mut locked).await?
        };
        let (working, built_detail) = match built {
            Built::Initial if working.intent().is_empty() => {
                return Err(Stop::Refused(Refusal::new(RefusalCode::Invalid)));
            }
            Built::Initial => (working, None),
            Built::Intent { intent, detail } => {
                let built = shape::check(registry, caller, origin, &intent, working.server_now())?;
                access::refuse_built(working.intent(), &scope_locks, &built)?;

                let working = working.with_intent(admission.signed(built));
                access::refuse(registry, &working, caller, origin)?;
                (working, detail)
            }
            Built::Nothing { detail } => {
                let applied = Applied::nothing();
                return self
                    .settle(transaction, admission, receipt, &working, applied, detail)
                    .await;
            }
        };

        let addresses: Vec<RowAddress> = working
            .intent()
            .record_keys()
            .into_iter()
            .map(|key| RowAddress::new(working.intent().scope().clone(), key))
            .collect();
        let global_keys = identity::global_keys(registry, &addresses);
        let working = self.hold_global_ids(transaction, working, caller, &global_keys).await?;

        let rows = transaction.rows().lock(&addresses).await?;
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
        let working = working.with_rows(rows)?.with_trees(governed_trees);

        let identified = identity::apply(&working)?;
        let working = working.with_identified(identified);

        let epoch = transaction.meta().find_epoch().await?;
        let view = working.view(caller, origin, &epoch);

        let command = working.intent().command();
        let engine_command = command.and_then(|command| registry.command(command.id()).engine());
        let product_command = match (command, engine_command) {
            (Some(command), None) => Some(command),
            (Some(_), Some(_)) | (None, _) => None,
        };

        let replays = match product_command {
            Some(command) => {
                let call = CommandCall::new(view, command.id(), command.args());
                let mut locked = LockedView::new(transaction, &working, caller, &no_targets);
                self.binding().commands().replays(&call, &mut locked).await?
            }
            None => false,
        };
        if !replays {
            guards::hold(registry, &working)?;
        }

        let mut declared = Vec::new();
        {
            let mut locked = LockedView::new(transaction, &working, caller, &no_targets);
            declared.push(self.binding().rules().declare(&view, &mut locked).await?);
        }
        if let Some(command) = product_command {
            let call = CommandCall::new(view, command.id(), command.args());
            let mut locked = LockedView::new(transaction, &working, caller, &no_targets);
            declared.push(self.binding().commands().declare(&call, &mut locked).await?);
        }
        let targets = Targets::new(working.intent().scope(), &declared);

        let governing = targets.governing_ids(registry);
        if !governing.is_empty() {
            transaction.rows().lock_ids(&governing).await?;
        }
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
        targets.refuse(&working, caller)?;
        let declared = targets.scopes();

        let outcome = match (working.intent().command(), engine_command) {
            (Some(command), None) => {
                let view = working.view(caller, origin, &epoch);
                let call = CommandCall::new(view, command.id(), command.args());
                let mut locked = LockedView::new(transaction, &working, caller, declared);
                Some(self.binding().commands().run(&call, &mut locked).await?)
            }
            (Some(_), Some(EngineCommand::Capture | EngineCommand::Restore)) => {
                return Err(Stop::Refused(Refusal::new(RefusalCode::Internal)));
            }
            (None, _) => None,
        };
        let working = match outcome {
            Some(outcome) => {
                let effects = ScopedEffects::commanded(working.intent().scope(), outcome.effects());
                let working = working.with_command(outcome);
                self.append(transaction, working, caller, declared, effects).await?
            }
            None => working,
        };

        let working = self.join(transaction, working).await?;

        let changes = working.staged_changes();
        let checked = {
            let view = working.view(caller, origin, &epoch);
            let mut locked = LockedView::new(transaction, &working, caller, declared);
            self.binding().rules().check(&view, &changes, &mut locked).await?
        };
        let working = if checked.is_empty() {
            working
        } else {
            let effects = ScopedEffects::checked(working.intent().scope(), &checked);
            let working = self.append(transaction, working, caller, declared, effects).await?;
            self.join(transaction, working).await?
        };

        let parents = Parents::new(&working)?;
        let unloaded = parents.unloaded(&working);
        let working = if unloaded.is_empty() {
            working
        } else {
            let mut locked = LockedView::new(transaction, &working, caller, declared);
            let rows = locked.lock_rows(&unloaded).await?;
            working.with_rows(rows)?
        };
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

        self.settle(
            transaction,
            admission,
            receipt,
            &working,
            applied,
            built_detail,
        )
        .await
    }

    // Step 16, for an intent applied and for a builder that found nothing to write: the answer, kept
    // where its sender finds it again, and the product's tables.
    async fn settle(
        &self,
        transaction: &mut S::Write,
        admission: &Admission<'_>,
        receipt: Option<Receipt>,
        working: &Working,
        applied: Applied,
        built_detail: Option<Json>,
    ) -> Result<(Batch, Vec<Frame>, IntentResult), Stop> {
        let result = IntentResult::Ok {
            seq: applied.seq(working),
            write: working.write_map(),
            detail: built_detail.or_else(|| working.detail().cloned()),
        };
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
        if bound.account() != caller {
            return Err(Stop::Rejected(AdmitError::ReplicaForeign {
                replica: *replica,
                bound_to: bound.account().clone(),
            }));
        }

        let last_n = bound.last_n();
        if n.get() > last_n.get() + 1 {
            return Err(Stop::Rejected(AdmitError::Gap {
                replica: *replica,
                n: *n,
                last_n,
            }));
        }

        let receipt = ReplicaReceipt::new(bound.clone(), *n, digest);
        if n.get() == last_n.get() + 1 {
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
            let no_targets = BTreeSet::new();
            let mut locked = LockedView::new(transaction, &working, caller, &no_targets);
            self.binding().elsewhere().held(keys, &mut locked).await?
        };
        Ok(working.with_holders(holders).with_elsewhere(held_elsewhere))
    }

    // Generated deltas through steps 5 and 6: their global ids held, their rows and governed trees
    // locked, each identified.
    async fn append(
        &self,
        transaction: &mut S::Write,
        working: Working,
        caller: &AccountId,
        declared: &BTreeSet<ScopeKey>,
        effects: ScopedEffects,
    ) -> Result<Working, Stop> {
        let origin = working.intent().scope();
        let undeclared =
            effects.in_order().find(|(scope, _)| *scope != origin && !declared.contains(*scope));
        if let Some((undeclared, _)) = undeclared {
            let scope = Box::new(undeclared.clone());
            return Err(Stop::Store(StoreFault::Fault(
                FaultCause::UndeclaredEffect { scope },
            )));
        }

        let addresses: Vec<RowAddress> = effects
            .in_order()
            .flat_map(|(scope, effects)| {
                effects.iter().map(|effect| {
                    let delta = effect.delta();
                    let key = RecordKey::new(delta.type_decl().id(), delta.id().clone());
                    RowAddress::new(scope.clone(), key)
                })
            })
            .filter(|address| working.row(address).is_none())
            .collect();
        let global_keys = identity::global_keys(self.binding().registry(), &addresses);
        let working = self.hold_global_ids(transaction, working, caller, &global_keys).await?;

        let rows = if addresses.is_empty() {
            Vec::new()
        } else {
            transaction.rows().lock(&addresses).await?
        };
        let governed: Vec<ScopeKey> = addresses
            .iter()
            .filter(|address| {
                let type_id = address.key().type_id();
                self.binding().registry().governor() == Some(type_id)
            })
            .filter_map(|address| identity::governed_tree(address.key()))
            .collect();
        let governed_trees = if governed.is_empty() {
            Vec::new()
        } else {
            transaction.scopes().find(&governed).await?
        };
        let working = working.with_rows(rows)?.with_trees(governed_trees);

        let appended = identity::apply_effects(&working, &effects)?;
        Ok(working.with_appended(appended))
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

        let pass = JoinPass::new(working, stamp, self.record_bound());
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

        match stored.await {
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
            Sender::Replica { .. } => {}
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

        match counted.await {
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
