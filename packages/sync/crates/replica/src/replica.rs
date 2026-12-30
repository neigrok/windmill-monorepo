use sync_core::declarations::registry::Registry;

use crate::call::{Call, Heard, Request};
use crate::decisions::commit_act::{CommitAct, Staged};
use crate::errors::{FrameFault, Stopped};
use crate::hooks::questions::Hooks;
use crate::instance::value::Instance;
use crate::limits::Limits;
use crate::model::unread_scopes::UnreadScopes;
use crate::outcome::{Decision, Lacks, Prepared, Reading};
use crate::queries::typed_query::TypedQuery;
use crate::store::batch::Batch;
use crate::store::key::Table;
use crate::store::slice::{Slice, SliceReader};

// One product's replica: the registry it decides under, the bounds it writes and sends within and the hooks its host's products have, and nothing that changes while its store is open.
pub struct Replica {
    registry: Registry,
    limits: Limits,
    hooks: Hooks,
}

impl Replica {
    pub fn new(registry: Registry) -> Self {
        Self {
            registry,
            limits: Limits::new(),
            hooks: Hooks::default(),
        }
    }

    // The same replica for a host whose products have hooks, each of which reads kinds of device row its product declares.
    pub fn with_hooks(self, hooks: Hooks) -> Result<Self, FrameFault> {
        hooks.check(&self.registry)?;
        Ok(Self { hooks, ..self })
    }

    // A replica of the same registry under other bounds, which a corpus vector shrinks and no product sets.
    pub fn with_limits(&self, limits: Limits) -> Self {
        Self {
            registry: self.registry.clone(),
            limits,
            hooks: self.hooks.clone(),
        }
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    // The version of the store's layout, which a host opens its store by: it rises when a build writes a key or a body an older one would not read, and a store of a greater one is refused.
    pub fn layout() -> u64 {
        1
    }

    // The tables of a store, each a store of its own by its name where a host keeps them apart.
    pub fn tables() -> [Table; 12] {
        Table::ALL
    }

    // One evaluation of a decision. It owns the slice: spent with the writes held against it, or given back with what it lacks.
    pub fn decide(&self, call: &Call, loaded: Slice) -> Decision {
        let mut reader = SliceReader::new(&loaded);
        let mut batch = Batch::new();

        let ended = match call.request() {
            Request::SeedDevice(seed_device) => seed_device.decide(&mut reader, &mut batch),
            Request::Subscribe(subscribe) => {
                subscribe.decide(&self.registry, &mut reader, &mut batch)
            }
            Request::Commit(commit) => {
                commit.decide(&self.registry, &self.limits, &mut reader, &mut batch)
            }
            Request::CommitAct(act) => {
                act.decide(&self.registry, &self.limits, &mut reader, &mut batch)
            }
            Request::EngineStart(start) => start.decide(&self.registry, &mut reader, &mut batch),
            Request::Dismiss(dismiss) => dismiss.decide(&self.registry, &mut reader, &mut batch),
            Request::Release(release) => release.decide(&self.registry, &mut reader, &mut batch),
            Request::ReleaseAll(release_all) => {
                release_all.decide(&self.registry, &mut reader, &mut batch)
            }
            Request::ReleaseDue(release_due) => {
                release_due.decide(&self.registry, &mut reader, &mut batch)
            }
            Request::Undo(undo) => undo.decide(&self.registry, &mut reader, &mut batch),
            Request::BeginSignIn(begin) => begin.decide(&self.registry, &mut reader, &mut batch),
            Request::AskSignIn(ask) => {
                ask.decide(&self.registry, &self.hooks, &mut reader, &mut batch)
            }
            Request::SignIn(sign_in) => {
                sign_in.decide(&self.registry, &self.hooks, &mut reader, &mut batch)
            }
            Request::SignOut(sign_out) => {
                sign_out.decide(&self.registry, &self.hooks, &mut reader, &mut batch)
            }
            Request::BeginSignOut(begin) => begin.decide(&self.registry, &mut reader, &mut batch),
            Request::FlushSignOut(flush) => flush.decide(&self.registry, &mut reader, &mut batch),
            Request::CancelSignOut(cancel) => {
                cancel.decide(&self.registry, &mut reader, &mut batch)
            }
            Request::ClearCleanup(clear) => clear.decide(&self.registry, &mut reader, &mut batch),
            Request::HearSession(hear) => hear.decide(&self.registry, &mut reader, &mut batch),
            Request::EndSession(end) => end.decide(&self.registry, &mut reader, &mut batch),
            Request::CancelSignIn(cancel) => cancel.decide(&self.registry, &mut reader, &mut batch),
            Request::DiscardUnsent(discard) => {
                discard.decide(&self.registry, &mut reader, &mut batch)
            }
            Request::Reidentify(reidentify) => {
                reidentify.decide(&self.registry, &mut reader, &mut batch)
            }
            Request::EpochChange(change) => change.decide(&self.registry, &mut reader, &mut batch),
            Request::Push(push) => {
                push.decide(&self.registry, &self.limits, &mut reader, &mut batch)
            }
            Request::PushResponse(response) => response.decide(
                &self.registry,
                &self.hooks,
                &self.limits,
                &mut reader,
                &mut batch,
            ),
            Request::Pull(pull) => {
                pull.decide(&self.registry, &self.limits, &mut reader, &mut batch)
            }
            Request::PullResponse(response) => {
                response.decide(&self.registry, &self.limits, &mut reader, &mut batch)
            }
            Request::Frame(frame) => {
                frame.decide(&self.registry, &self.limits, &mut reader, &mut batch)
            }
            Request::Reconcile(reconcile) => {
                reconcile.decide(&self.registry, &mut reader, &mut batch)
            }
            Request::Forget(forget) => forget.decide(&self.registry, &mut reader, &mut batch),
            Request::Hello(hello) => hello.decide(&self.registry, &mut reader, &mut batch),
        };

        let rows = reader.into_lacks();
        match ended {
            // A body that does not decode ends the evaluation whatever else it lacked, as it ends a reading: no load mends it.
            Err(Stopped::Corrupt(error)) => {
                match UnreadScopes::behind(&error, &self.registry, &loaded) {
                    Some(unread) => Decision::Forgets(unread),
                    None => Decision::Corrupt(error),
                }
            }
            // An evaluation that lacked anything is run again over what it named, whatever it went on to answer.
            Ok(_)
            | Err(
                Stopped::Refused(_)
                | Stopped::Lacking
                | Stopped::LackingIds(_)
                | Stopped::LackingDraws(_)
                | Stopped::Asking(_),
            ) if !rows.is_empty() => Decision::Lacks(Lacks::new(rows), loaded),
            Ok(decided) => {
                let decided = decided.with_standing().with_writes(batch.into_writes(loaded));
                Decision::Decided(Box::new(decided))
            }
            Err(Stopped::Refused(refusal)) => Decision::Refused(refusal),
            // Every row is in, and the decision needs ids its host mints: the same call comes again with them.
            Err(Stopped::LackingIds(kinds)) => {
                Decision::Lacks(Lacks::new(rows).with_ids(kinds), loaded)
            }
            // Or random bytes, more than its host gave: the same call comes again with as many.
            Err(Stopped::LackingDraws(draws)) => {
                Decision::Lacks(Lacks::new(rows).with_draws(draws), loaded)
            }
            // Or what a product answers of its device rows: the same call comes again with it.
            Err(Stopped::Asking(question)) => {
                Decision::Lacks(Lacks::new(rows).with_question(question), loaded)
            }
            // Stopped as lacking with no lack kept: a `Lacks` that names nothing, which a host reports as this library's bug.
            Err(Stopped::Lacking) => Decision::Lacks(Lacks::new(rows), loaded),
        }
    }

    // What the instance makes of something heard from outside the store. It reads no store and writes none, so a host runs it in the instance's queue, outside every transaction.
    pub fn prepare(&self, heard: &Heard, instance: Instance) -> Prepared {
        let prepared = match heard {
            Heard::Peer(post) => post.prepare(instance),
            Heard::Sender(word) => word.prepare(instance),
            Heard::Puller(word) => word.prepare(instance),
            Heard::Live(word) => word.prepare(instance),
            Heard::Presence(word) => word.prepare(instance),
        };
        prepared.with_standing()
    }

    // One evaluation of a query over a slice it borrows. A read writes nothing, so it spends nothing.
    pub fn read<Q: TypedQuery + ?Sized>(&self, query: &Q, loaded: &Slice) -> Reading<Q::Answer> {
        let mut reader = SliceReader::new(loaded);

        let ended = query.answer(&self.registry, &mut reader);

        Reading::new(ended, reader.into_lacks(), &self.registry, loaded)
    }

    // The same query over what the segments of an act so far would leave, which nothing has written: what an act's next segment reads. An act that lacks a body, an id or bytes of its own is lacked before the query is asked, and one a segment of which is refused is read no further.
    pub fn read_through<Q: TypedQuery + ?Sized>(
        &self,
        act: &CommitAct,
        query: &Q,
        loaded: &Slice,
    ) -> Reading<Q::Answer> {
        let mut reader = SliceReader::new(loaded);
        let staged = act.staged(&self.registry, &self.limits, &mut reader);

        match Reading::new(staged, reader.into_lacks(), &self.registry, loaded) {
            Reading::Answered(Staged::Segments(staged)) => match staged.into_slice() {
                Some(slice) => self.read(query, &slice),
                None => self.read(query, loaded),
            },
            Reading::Answered(Staged::Refused(refusal)) | Reading::ActRefused(refusal) => {
                Reading::ActRefused(refusal)
            }
            Reading::Lacks(lacks) => Reading::Lacks(lacks.of_the_act()),
            Reading::Refused(refusal) => Reading::Refused(refusal),
            Reading::Forgets(unread) => Reading::Forgets(unread),
            Reading::Corrupt(error) => Reading::Corrupt(error),
        }
    }
}
