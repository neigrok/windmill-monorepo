use std::collections::{BTreeMap, BTreeSet};

use sync_core::clock::EpochMs;
use sync_core::declarations::commands::EngineCommand;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, RecordId, RecordKey, ScopeKey, ScopePlace};
use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::admission::access;
use crate::admission::apply::Applied;
use crate::admission::caps::Counts;
use crate::admission::guards;
use crate::admission::identity;
use crate::admission::join::{JoinPass, Observed};
use crate::admission::locked::LockedView;
use crate::admission::result::{Admitted, Counted, IntentResult, Receipt};
use crate::admission::serial;
use crate::admission::shape;
use crate::admission::working::{Effect, Working};
use crate::engine::Engine;
use crate::errors::{AdmitError, FaultCause, FaultCount, RuleError, StoreFault};
use crate::ports::product::{
    CommandCall, Commands, Committed, Elsewhere, Origin, Projection, Rules,
};
use crate::ports::runtime::{Compute, Runtime};
use crate::ports::store::{
    Batch, LockMode, MetaRepository, ReplicaRepository, ResultRepository, RevisionRepository,
    RowAddress, RowRepository, ScopeLocks, ScopeRepository, Store, WriteTransaction,
};
use crate::refusal::{Refusal, RefusalCode};

// Why an admission's transaction stopped before its commit.
enum Stop {
    Refused(Refusal),
    Answered(Admitted),
    Rejected(AdmitError),
    Store(StoreFault),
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
    // engine.md §6.1: an intent from its origin at the one `serverNow` its caller read, admitted whole,
    // refused, or stopped by a fault.
    pub async fn admit(
        &self,
        caller: &AccountId,
        origin: &Origin,
        intent: &Json,
        server_now: EpochMs,
    ) -> Result<Admitted, AdmitError> {
        let registry = self.binding().registry();
        let digest = PayloadDigest::new(&Canonical::new(intent));

        let shaped = shape::check(registry, caller, origin, intent, server_now);
        let intent = match shaped {
            Ok(intent) => intent,
            Err(refusal) => return self.refuse(caller, origin, digest, refusal).await,
        };

        let held = self.gates().hold(caller, intent.scope()).await;
        let _held = held.map_err(AdmitError::Transient)?;

        let admitted = async {
            let mut transaction = self.store().write().await?;
            let receipt = self.bind(&mut transaction, caller, origin, digest).await?;

            let working = Working::new(intent, server_now);
            let held_tree = match access::tree_locks(working.intent()) {
                Some(locks) => transaction.scopes().lock(&locks).await?,
                None => Vec::new(),
            };
            let working = working.with_locked(held_tree);

            let tree = working.intent().tree().map(access::tree_key);
            let tree = tree.as_ref().and_then(|tree| working.head(tree));
            let scope_locks = access::scope_locks(registry, working.intent(), caller, tree);
            let held_scopes = transaction.scopes().lock(&scope_locks).await?;
            let working = working.with_locked(held_scopes);
            access::refuse(registry, &working, caller, origin)?;

            let addresses: Vec<RowAddress> = working
                .intent()
                .record_keys()
                .into_iter()
                .map(|key| RowAddress::new(working.intent().scope().clone(), key))
                .collect();
            let global_keys = identity::global_keys(registry, &addresses);
            let working =
                self.hold_global_ids(&mut transaction, working, caller, &global_keys).await?;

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
            let no_targets = BTreeSet::new();

            let command = working.intent().command();
            let engine_command =
                command.and_then(|command| registry.command(command.id()).engine());
            let product_command = match (command, engine_command) {
                (Some(command), None) => Some(command),
                (Some(_), Some(_)) | (None, _) => None,
            };

            let replays = match product_command {
                Some(command) => {
                    let call = CommandCall::new(view, command.id(), command.args());
                    let mut locked =
                        LockedView::new(&mut transaction, &working, caller, &no_targets);
                    self.binding().commands().replays(&call, &mut locked).await?
                }
                None => false,
            };
            if !replays {
                guards::hold(registry, &working)?;
            }

            let mut declared = {
                let mut locked = LockedView::new(&mut transaction, &working, caller, &no_targets);
                let rules = self.binding().rules().declare(&view, &mut locked).await?;
                rules.scopes().clone()
            };
            if let Some(command) = product_command {
                let call = CommandCall::new(view, command.id(), command.args());
                let mut locked = LockedView::new(&mut transaction, &working, caller, &no_targets);
                let scopes = self.binding().commands().declare(&call, &mut locked).await?;
                declared.extend(scopes.scopes().iter().cloned());
            }
            declared.remove(working.intent().scope());

            // A tree no record id can name has no governing row to lock.
            let governing: Vec<RecordKey> = declared
                .iter()
                .filter_map(|target| {
                    let (ScopePlace::Tree(tree) | ScopePlace::Overlay { tree, .. }) =
                        target.place()
                    else {
                        return None;
                    };
                    let id = RecordId::new(&Json::String(tree.as_str().into())).ok()?;
                    Some(RecordKey::new(registry.governor()?, id))
                })
                .collect();
            if !governing.is_empty() {
                transaction.rows().lock_ids(&governing).await?;
            }

            let mut tree_locks = ScopeLocks::new();
            let mut target_locks = ScopeLocks::new();
            for target in &declared {
                if let ScopePlace::Overlay { tree, .. } = target.place() {
                    tree_locks.lock(access::tree_key(&tree), LockMode::KeyShare);
                }
                target_locks.lock(target.clone(), LockMode::NoKeyUpdate);
            }

            let held_trees = if tree_locks.locks().is_empty() {
                Vec::new()
            } else {
                transaction.scopes().lock(&tree_locks).await?
            };
            let held_targets = if target_locks.locks().is_empty() {
                Vec::new()
            } else {
                transaction.scopes().lock(&target_locks).await?
            };
            let working = working.with_locked(held_trees).with_locked(held_targets);

            for target in &declared {
                access::refuse_target(&working, caller, target)?;
            }

            let outcome = match (working.intent().command(), engine_command) {
                (Some(command), None) => {
                    let view = working.view(caller, origin, &epoch);
                    let call = CommandCall::new(view, command.id(), command.args());
                    let mut locked = LockedView::new(&mut transaction, &working, caller, &declared);
                    Some(self.binding().commands().run(&call, &mut locked).await?)
                }
                (Some(_), Some(EngineCommand::Capture | EngineCommand::Restore)) => {
                    return Err(Stop::Refused(Refusal::new(RefusalCode::Internal)));
                }
                (None, _) => None,
            };
            let working = match outcome {
                Some(outcome) => {
                    let effects = Effect::commanded(outcome.effects());
                    let working = working.with_command(outcome);
                    self.append(&mut transaction, working, caller, &declared, effects).await?
                }
                None => working,
            };

            let working = self.join(&mut transaction, working).await?;

            let changes = working.staged_changes();
            let checked = {
                let view = working.view(caller, origin, &epoch);
                let mut locked = LockedView::new(&mut transaction, &working, caller, &declared);
                self.binding().rules().check(&view, &changes, &mut locked).await?
            };
            let working = if checked.is_empty() {
                working
            } else {
                let effects = Effect::checked(&checked);
                let working =
                    self.append(&mut transaction, working, caller, &declared, effects).await?;
                self.join(&mut transaction, working).await?
            };

            let groups = serial::groups(working.records());
            let greatest = if groups.is_empty() {
                BTreeMap::new()
            } else {
                transaction.rows().find_max_serials(&groups).await?
            };
            let numbered = serial::assign(working.records(), &greatest);
            let working = working.with_numbered(&numbered);

            let counts = Counts::new(&working)?;

            let created_trees = identity::created_trees(&working, caller)?;
            let working = created_trees.into_iter().fold(working, Working::with_created_tree);
            access::refuse_absent_targets(&working, &declared)?;

            let revisions_kept = self.binding().revisions_kept();
            let applied = Applied::new(&working, &counts, registry, revisions_kept, &epoch);
            let seq = applied.seq(&working);
            let (mut batch, changes, frames) = applied.into_parts();

            let result = IntentResult::Ok {
                seq,
                write: working.write_map(),
                detail: working.detail().cloned(),
            };
            if let Some(receipt) = &receipt {
                receipt.store(&result, 0, &mut batch);
            }

            let committed = Committed::new(
                origin.clone(),
                working.server_now(),
                changes,
                working.created().clone(),
                BTreeSet::new(),
            );
            let writes = self.binding().projection().project(&committed);
            self.binding().projection().write(writes, &mut transaction).await?;
            transaction.commit(batch).await?;

            self.publisher().publish(&frames);
            Ok::<Admitted, Stop>(Admitted::Answered(result))
        };

        match admitted.await {
            Ok(answer) => Ok(answer),
            Err(Stop::Refused(refusal)) => self.refuse(caller, origin, digest, refusal).await,
            Err(Stop::Store(fault)) => self.count_fault(caller, origin, digest, fault).await,
            Err(Stop::Answered(answer)) => Ok(answer),
            Err(Stop::Rejected(error)) => Err(error),
        }
    }

    // Step 3.3: the caller's replica locked with its next `n`; a stale `n` answers its stored result.
    async fn bind(
        &self,
        transaction: &mut S::Write,
        caller: &AccountId,
        origin: &Origin,
        digest: PayloadDigest,
    ) -> Result<Option<Receipt>, Stop> {
        match origin {
            Origin::Replica { .. } => {}
            Origin::Server { request: None } => return Ok(None),
            Origin::Server { request: Some(_) } => {
                return Err(Stop::Refused(Refusal::new(RefusalCode::Internal)));
            }
        }
        let Origin::Replica { replica, n } = origin else {
            unreachable!("a server origin answered above");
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

        let receipt = Receipt::new(bound.clone(), *n, digest);
        if n.get() == last_n.get() + 1 {
            return Ok(Some(receipt));
        }

        let stored = transaction.results().find(&[receipt.key()]).await?;
        let answered = stored.iter().find(|stored| stored.digest() == digest);
        match answered.and_then(|stored| stored.result()) {
            Some(result) => Err(Stop::Answered(Admitted::Stored(result.clone()))),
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
        effects: BTreeMap<ScopeKey, Vec<Effect>>,
    ) -> Result<Working, Stop> {
        let origin = working.intent().scope();
        let undeclared =
            effects.keys().find(|scope| *scope != origin && !declared.contains(*scope));
        if let Some(undeclared) = undeclared {
            let scope = Box::new(undeclared.clone());
            return Err(Stop::Store(StoreFault::Fault(
                FaultCause::UndeclaredEffect { scope },
            )));
        }

        let addresses: Vec<RowAddress> = effects
            .iter()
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

        let appended = identity::apply_effects(&working, effects)?;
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

    // Step R: the refusal answered and, for a replica, stored in a transaction of its own.
    async fn refuse(
        &self,
        caller: &AccountId,
        origin: &Origin,
        digest: PayloadDigest,
        refusal: Refusal,
    ) -> Result<Admitted, AdmitError> {
        let result = IntentResult::Refused(refusal);
        let Origin::Replica { .. } = origin else {
            return Ok(Admitted::Answered(result));
        };

        let stored = async {
            let mut transaction = self.store().write().await?;
            let Some(receipt) = self.bind(&mut transaction, caller, origin, digest).await? else {
                unreachable!("a replica origin binds its replica");
            };
            let mut batch = Batch::new();
            receipt.store(&result, 0, &mut batch);
            transaction.commit(batch).await?;
            Ok::<(), Stop>(())
        };

        match stored.await {
            Ok(()) => Ok(Admitted::Answered(result)),
            Err(Stop::Answered(answer)) => Ok(answer),
            Err(Stop::Rejected(error)) => Err(error),
            Err(Stop::Store(fault)) => self.count_fault(caller, origin, digest, fault).await,
            Err(Stop::Refused(_)) => unreachable!("step R refuses nothing of its own"),
        }
    }

    // §6.6: transient records nothing; a fault counts toward `K_POISON`; a server fault is `internal`.
    async fn count_fault(
        &self,
        caller: &AccountId,
        origin: &Origin,
        digest: PayloadDigest,
        fault: StoreFault,
    ) -> Result<Admitted, AdmitError> {
        if let StoreFault::Transient(_) = fault {
            return Err(AdmitError::Transient(fault));
        }
        let Origin::Replica { .. } = origin else {
            let result = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
            return Ok(Admitted::Answered(result));
        };

        let counted = async {
            let mut transaction = self.store().write().await?;
            let Some(receipt) = self.bind(&mut transaction, caller, origin, digest).await? else {
                unreachable!("a replica origin binds its replica");
            };
            let stored = transaction.results().find(&[receipt.key()]).await?;
            let prior = stored.iter().find(|stored| stored.digest() == digest);
            let prior_faults = prior.map_or(0, |stored| stored.faults());

            let mut batch = Batch::new();
            let counted = receipt.count_fault(prior_faults, &mut batch);
            transaction.commit(batch).await?;
            Ok::<Counted, Stop>(counted)
        };

        match counted.await {
            Ok(Counted::Poisoned(result)) => Ok(Admitted::Answered(result)),
            Ok(Counted::Faulted(faults)) => Err(AdmitError::Faulted {
                fault,
                count: FaultCount::Counted(faults),
            }),
            Err(Stop::Answered(answer)) => Ok(answer),
            Err(Stop::Rejected(error)) => Err(error),
            Err(Stop::Store(counting)) => Err(AdmitError::Faulted {
                fault,
                count: FaultCount::Uncounted(Box::new(counting)),
            }),
            Err(Stop::Refused(_)) => unreachable!("counting a fault refuses nothing of its own"),
        }
    }
}
