use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::errors::StampError;
use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::stamp::{Actor, Stamp};
use sync_core::versions::Slot;

use crate::errors::{Malformed, MalformedReason, Stopped};
use crate::followed::covering::Covering;
use crate::followed::scopes::Followed;
use crate::hooks::answered_push::HeardResult;
use crate::hooks::questions::AskedHooks;
use crate::journal::value::Journal;
use crate::model::intent::{Cmd, RecordDelta, ScopedPrediction};
use crate::model::notice::{Notice, NoticeContent};
use crate::model::outbox_entry::{DeltaPlace, EntryState, IntentEvent, OutboxEntry};
use crate::model::references::{Mapping, RecordName};
use crate::model::replica_meta::ReplicaMeta;
use crate::outcome::{Decided, StoreChange, Telemetry};
use crate::queue::ending::Ending;
use crate::queue::outbox::{Followers, Outbox};
use crate::queue::refused_fold::RefusedFold;
use crate::queue::value::Queue;
use crate::sender::accepted_versions::AcceptedVersions;
use crate::sender::product_rows::ProductRows;
use crate::sender::receipt::{ScopedReceipt, UnreadReceipt};
use crate::sender::server_answer::{Accepted, PushResult, Refused};
use crate::sender::write_map::WriteMap;
use crate::store::batch::Batch;
use crate::store::key::{Handle, Table};
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Found, SliceReader};

// What one decision over an answer of the server does to the active replica: its record, its queue and its notices as the steps so far leave them, what it holds of the server, and the journal a changed epoch rewinds. Each step reads what it needs beyond that from the slice, and a step that lacks it ends the evaluation, which begins again over more. Nothing is written until the last step is through.
#[derive(Debug)]
pub struct Work<'r> {
    registry: &'r Registry,
    handle: Handle,
    meta: ReplicaMeta,
    outbox: Outbox,
    // The notices written or changed, by their ids, and the position the next new one takes, once one was asked for.
    notices: BTreeMap<Box<str>, Notice>,
    next_position: Option<u64>,
    // The scopes whose notices a product dismissed, which no notice shows any more.
    dismissed_in: BTreeSet<ScopeRef>,
    // The rows of its products, where any of them is asked about an answer.
    products: Option<ProductRows<'r>>,
    followed: Followed<'r>,
    journal: Option<Journal>,
    telemetry: Vec<Telemetry>,
    // Whoever stamps a write again, and the device's time.
    actor: Actor,
    now: u64,
}

impl<'r> Work<'r> {
    pub fn new(
        registry: &'r Registry,
        meta: ReplicaMeta,
        queue: &Queue,
        actor: Actor,
        now: u64,
    ) -> Self {
        Self {
            registry,
            handle: meta.handle().clone(),
            followed: Followed::new(registry, meta.handle().clone()),
            meta,
            outbox: Outbox::new(queue),
            notices: BTreeMap::new(),
            next_position: None,
            dismissed_in: BTreeSet::new(),
            products: None,
            journal: None,
            telemetry: Vec::new(),
            actor,
            now,
        }
    }

    // The same for an answer that products may be asked about.
    pub fn with_products(self, hooks: AskedHooks<'r>) -> Self {
        let products = ProductRows::new(hooks, self.handle.clone());
        Self {
            products: Some(products),
            ..self
        }
    }

    pub fn registry(&self) -> &'r Registry {
        self.registry
    }

    pub fn meta(&self) -> &ReplicaMeta {
        &self.meta
    }

    pub fn put_meta(&mut self, meta: ReplicaMeta) {
        self.meta = meta;
    }

    pub fn outbox(&self) -> &Outbox {
        &self.outbox
    }

    pub fn outbox_mut(&mut self) -> &mut Outbox {
        &mut self.outbox
    }

    // What the device holds of the server, which a pull moves and an answer to a push only reads.
    pub fn followed(&self) -> &Followed<'r> {
        &self.followed
    }

    pub fn followed_mut(&mut self) -> &mut Followed<'r> {
        &mut self.followed
    }

    // The queue held against what the device has read of the server.
    pub fn covering(&mut self) -> Covering<'_, 'r> {
        let epoch = self.meta.server_epoch();
        Covering::new(self.registry, epoch, &mut self.outbox, &mut self.followed)
    }

    // The server holds a scope no more, by its own word or by its governing record's death: what waited for it ends. The journal drops here what it holds of the scope, by `JournalWork::without_scope` of step 4's J.
    pub fn end_scope(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
    ) -> Result<(), Stopped> {
        self.covering().end_scope(reader, scope)
    }

    pub fn report(&mut self, word: Telemetry) {
        self.telemetry.push(word);
    }

    // The products hear the first of the results that come next before it is applied, and what they do with it is done. They are asked of as many at once as leave their rows and notices to them alone: a refusal, and a command whose records the server resolved, end the list.
    pub(crate) fn hear_next(
        &mut self,
        reader: &mut SliceReader<'_>,
        upcoming: &[&PushResult],
        epoch: &str,
    ) -> Result<(), Stopped> {
        let Some(mut products) = self.products.take_if(|products| products.hears_results()) else {
            return Ok(());
        };

        if products.is_heard_out() {
            let ends = upcoming.iter().position(|result| result.may_move_rows());
            let run = &upcoming[..ends.map_or(upcoming.len(), |place| place + 1)];
            let heard = run.iter().map(|result| {
                let entry = self.outbox.sent_at(result.n());
                let command = entry.and_then(|entry| entry.intent().cmd()).map(Cmd::to_json);
                HeardResult::new(command, result.said().clone(), epoch)
            });
            let heard: Vec<HeardResult> = heard.collect();

            let stored = Selection::new(KeySet::notices(&self.handle));
            let stored = reader.select(&stored).ok_or(Stopped::Lacking)?;
            let mut notices = BTreeMap::new();
            for body in stored {
                if let Some(notice) = Notice::decoded(body, self.registry)? {
                    notices.insert(Box::from(notice.id()), notice);
                }
            }
            notices.extend(self.notices.clone());
            notices.retain(|_, notice| notice.shown_in().is_some());
            let told = notices.into_iter().filter_map(|(id, notice)| {
                let content = notice.content()?.to_json();
                Some((id, content))
            });

            products.ask_results(reader, self.registry, &heard, &told.collect())?;
        }

        for id in products.apply_next(self.registry)? {
            if let Some(Some(notice)) = self.find_notice(reader, &id)? {
                self.dismissed_in.extend(notice.shown_in().cloned());
                self.notices.insert(id, notice.dismissed());
            }
        }
        self.products = Some(products);
        Ok(())
    }

    // The records an answer renamed, in the device rows of the product whose command it is of.
    pub(crate) fn rename_rows(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        renamed: &[Mapping],
    ) -> Result<(), Stopped> {
        let product = self.registry.owning_product(scope).map(|product| product.name());
        let (Some(products), Some(product)) = (&mut self.products, product) else {
            return Ok(());
        };

        for mapping in renamed {
            products.rename(reader, self.registry, product, mapping)?;
        }
        Ok(())
    }

    // A notice as the steps so far leave it: none where there is none by its id, and none within where its type does not read it.
    fn find_notice(
        &self,
        reader: &mut SliceReader<'_>,
        id: &str,
    ) -> Result<Option<Option<Notice>>, Stopped> {
        if let Some(notice) = self.notices.get(id) {
            return Ok(Some(Some(notice.clone())));
        }
        match reader.find(&Notice::key(&self.handle, id)) {
            Found::Body(notice) => Ok(Some(Notice::decoded(notice, self.registry)?)),
            Found::Absent => Ok(None),
            Found::Lacking => Err(Stopped::Lacking),
        }
    }

    // The server holds an entry: it is acked at the seq and under the epoch of the answer, what the answer resolved and versioned of it reaches the queue, and where a cursor of each scope it wrote covers it already it settles at once. A receipt that cannot be read says nothing of all that but the write itself. It answers the scopes the entry wrote.
    pub(crate) fn accept(
        &mut self,
        reader: &mut SliceReader<'_>,
        order: u64,
        accepted: &Accepted,
        epoch: &str,
    ) -> Result<BTreeSet<ScopeRef>, Stopped> {
        let Some(entry) = self.outbox.entry(order).cloned() else {
            return Ok(BTreeSet::new());
        };
        let receipt = ScopedReceipt::new(self.registry, &entry, accepted);

        let written = entry.intent().written().iter().flat_map(RecordDelta::stamps);
        let written: Vec<Stamp> = written.collect();
        self.meta = self.meta.clone().admitting(&written);
        let previous = AcceptedVersions::new(entry.intent().scope(), entry.accepted_effects(), &[]);
        self.outbox.put(entry.acked(accepted.seq(), epoch));

        if let Some(entry) = self.outbox.entry(order).cloned()
            && let Some(write) = accepted.write()
        {
            WriteMap::new(&entry, write).apply(self, reader)?;
        }
        let Some(entry) = self.outbox.entry(order).cloned() else {
            return Ok(BTreeSet::new());
        };
        match &receipt {
            Ok(receipt) => {
                if let Some(effects) = receipt.effects() {
                    let write = accepted.write().unwrap_or_default();
                    let versions = AcceptedVersions::new(entry.intent().scope(), effects, write);
                    self.outbox.put(entry.with_receipt(effects.to_vec()));
                    versions.apply(self, reader, order, &previous)?;
                }
            }
            Err(UnreadReceipt) => {
                let joined = entry.joined_scopes(self.registry);
                self.outbox.put(entry.without_receipt(&joined));
            }
        }

        let answered = self.outbox.entry(order);
        let scopes = answered.into_iter().flat_map(|entry| {
            let predicted = entry.predictions().iter().map(ScopedPrediction::scope);
            [entry.intent().scope()].into_iter().chain(predicted)
        });
        let scopes = scopes.cloned().collect();
        self.covering().settle_if_covered(reader, order)?;
        Ok(scopes)
    }

    // The server refused a sent entry. What a client can mend by itself goes again at its place in the queue: a clock that ran ahead, a text based on a revision the server lost, a number out of turn. Anything else ends the entry, and a notice tells the person what of theirs was not taken. An orphan is refused into its origin's notice whatever the code.
    pub(crate) fn refuse(
        &mut self,
        reader: &mut SliceReader<'_>,
        order: u64,
        refused: &Refused,
        last_n: u64,
    ) -> Result<(), Stopped> {
        let orphan = self.outbox.entry(order).and_then(OutboxEntry::orphan_of).is_some();
        match refused.code() {
            _ if orphan => self.end_refused(reader, order, IntentEvent::Refuse, refused),
            "clock-skew" => self.recover_clock(reader, order, last_n),
            "base-unknown" => {
                if let Some(entry) = self.outbox.entry(order).cloned() {
                    self.outbox.put(entry.with_text_bases());
                }
                self.send_again(order, last_n);
                Ok(())
            }
            "out-of-turn" => {
                self.send_again(order, last_n);
                Ok(())
            }
            _ => self.end_refused(reader, order, IntentEvent::Refuse, refused),
        }
    }

    // An entry ends refused, with what hangs on it folded into a notice: a new one of its own, or its origin's where that notice already holds the entry whole. An origin's notice that is gone or that its type does not read shows nothing, so its orphan is refused as an entry of its own.
    pub(crate) fn end_refused(
        &mut self,
        reader: &mut SliceReader<'_>,
        order: u64,
        event: IntentEvent,
        refused: &Refused,
    ) -> Result<(), Stopped> {
        let Some(entry) = self.outbox.entry(order).cloned() else {
            return Ok(());
        };

        if let Some(origin) = entry.orphan_of().map(Box::<str>::from) {
            let id = format!("notice:{origin}");
            let stored = self.find_notice(reader, &id)?;
            if let Some(Some(notice)) = stored {
                self.outbox.end(order, event);
                let fold = RefusedFold::read(
                    reader,
                    self.registry,
                    &self.handle,
                    &mut self.outbox,
                    &entry,
                )?;
                let folded = fold.fold(self.registry, &mut self.outbox, &origin);
                if !folded.is_empty() {
                    self.notices.insert(id.into(), notice.with_folded(folded));
                }
                return Ok(());
            }

            if stored.is_none() {
                self.telemetry.push(Telemetry::OrphanOriginGone);
            }
            self.outbox.put(entry.clone().with_orphan_of(None));
        }

        self.outbox.end(order, event);
        let fold = RefusedFold::read(
            reader,
            self.registry,
            &self.handle,
            &mut self.outbox,
            &entry,
        )?;
        let origin = entry.local_id().text();
        let folded = fold.fold(self.registry, &mut self.outbox, &origin);

        // Its position follows the last notice's by that one's place in the index alone, so one whose body does not decode still has the next after it.
        let position = match self.next_position {
            Some(position) => position,
            None => {
                let last =
                    Selection::first(KeySet::notices(&self.handle), 1, Direction::Descending);
                match reader.met_at(&last).ok_or(Stopped::Lacking)?.first() {
                    Some(met_at) => Notice::met_position(met_at)? + 1,
                    None => 0,
                }
            }
        };
        self.next_position = Some(position + 1);

        let content = NoticeContent::refused(&entry).with_dependents(folded);
        let notice = Notice::refused(
            self.handle.clone(),
            position,
            entry.local_id(),
            entry.intent().scope().clone(),
            refused.code(),
            content,
            self.now,
        );
        let notice = notice.with_detail(refused.detail().cloned());
        self.notices.insert(notice.id().into(), notice);
        Ok(())
    }

    // A refused entry goes again at its place in the queue, and with it every later one the server left without a result, all numbered anew after the last the server holds a result of.
    fn send_again(&mut self, order: u64, last_n: u64) {
        for sent in self.outbox.places(&[EntryState::Sent]) {
            let Some(entry) = self.outbox.entry(sent).cloned() else {
                continue;
            };
            if sent == order || entry.n().is_some_and(|n| n > last_n) {
                self.outbox.put(entry.reidentified());
            }
        }

        self.meta = self.meta.clone().with_next_n(last_n + 1);
    }

    // The first entry of a push the server refused alone was never numbered for it: every later one is numbered again from there.
    pub fn rewind_after(&mut self, n: u64) {
        for sent in self.outbox.places(&[EntryState::Sent]) {
            let Some(entry) = self.outbox.entry(sent).cloned() else {
                continue;
            };
            if entry.n().is_some_and(|later| later > n) {
                self.outbox.put(entry.reidentified());
            }
        }

        self.meta = self.meta.clone().with_next_n(n);
    }

    // The epoch of a server that answers this replica for the first time.
    pub fn adopt_epoch(&mut self, epoch: &str) {
        if self.meta.server_epoch().is_none() {
            self.meta = self.meta.clone().in_epoch(epoch);
        }
    }

    // The device's clock ran ahead of what its server takes. The clock goes back to the server's time as the answer told it, but to no earlier than the greatest stamp the server holds, and every queued entry is stamped again from there in its order: what each wrote itself takes its new stamp, what later entries carry of that follows, and a stamp carried from nothing the queue holds is lowered to one that passes.
    fn recover_clock(
        &mut self,
        reader: &mut SliceReader<'_>,
        order: u64,
        last_n: u64,
    ) -> Result<(), Stopped> {
        self.join_unsettled(reader)?;
        let no_stamp = |_: StampError| Stopped::from(Malformed::new(MalformedReason::Clock));
        let mut clock = self.meta.recovered_clock(self.now, self.actor).map_err(no_stamp)?;
        let floor = Stamp::new(clock.ms(), clock.counter(), self.actor).map_err(no_stamp)?;
        self.send_again(order, last_n);

        let queued = self.outbox.places(&[EntryState::Held, EntryState::Ready]);
        let followers = Followers::new(
            &self.outbox,
            &[EntryState::Held, EntryState::Ready, EntryState::Sent],
        );
        let lowered = self.unsourced(&queued);
        let mut own = Vec::new();
        for order in &queued {
            let Some(entry) = self.outbox.entry(*order) else {
                continue;
            };
            let written = entry.intent().written().iter().enumerate();
            let slots = written.flat_map(|(place, delta)| {
                let slots = delta.slots_since(&entry.stamp()).into_iter();
                slots.map(move |slot| (DeltaPlace::Written(place), slot))
            });
            own.push((*order, slots.collect::<Vec<_>>()));
        }

        let phys_now = self.meta.phys_now(self.now);
        let mut high = *self.meta.admitted_high();
        for (order, slots) in own {
            let stamp = clock.tick(phys_now).map_err(no_stamp)?;
            for (place, slot) in slots {
                self.outbox.restamp(order, place, &slot, stamp, &followers);
            }
            if let Some(entry) = self.outbox.entry(order).cloned() {
                self.outbox.put(entry.restamped(stamp));
            }
            high = high.max(stamp);
        }

        for (order, place, slot) in lowered {
            let Some(entry) = self.outbox.entry(order).cloned() else {
                continue;
            };
            let Some(delta) = entry.intent().written().get(place) else {
                continue;
            };
            let stamp = delta.stamp(&slot).map_or(floor, |stamp| stamp.min(floor));
            let delta = delta.clone().restamped(&slot, stamp);
            self.outbox.put(entry.with_delta(DeltaPlace::Written(place), delta));
        }

        self.meta = self.meta.clone().with_clock_at(&high);
        Ok(())
    }

    // The births and lives queued entries carry above everything the server holds, that no entry yet to be answered wrote: each was predicted by a command whose answer gave it no stamp, so no server ever checked it.
    fn unsourced(&self, queued: &[u64]) -> Vec<(u64, usize, Slot)> {
        let mut written: BTreeSet<(ScopeRef, RecordName, Stamp)> = BTreeSet::new();
        let unsettled = [EntryState::Held, EntryState::Ready, EntryState::Sent];
        for order in self.outbox.places(&unsettled) {
            let Some(entry) = self.outbox.entry(order) else {
                continue;
            };

            let scope = entry.intent().scope();
            let own = entry.intent().written().iter();
            let own = own.filter(|delta| delta.slots_since(&entry.stamp()).contains(&Slot::Life));
            let lives = own.map(|delta| (scope, delta)).chain(entry.predicted());
            written.extend(lives.filter_map(|(scope, delta)| {
                Some((
                    scope.clone(),
                    delta.name().clone(),
                    delta.stamp(&Slot::Life)?,
                ))
            }));
        }

        let mut carried = Vec::new();
        for order in queued {
            let Some(entry) = self.outbox.entry(*order) else {
                continue;
            };

            let scope = entry.intent().scope();
            for (place, delta) in entry.intent().written().iter().enumerate() {
                let unsourced = |stamp: &Stamp| {
                    let named = (scope.clone(), delta.name().clone(), *stamp);
                    stamp > self.meta.admitted_high() && !written.contains(&named)
                };
                let born = delta.stamp(&Slot::Born).filter(|_| !delta.creates());
                if born.is_some_and(|born| unsourced(&born)) {
                    carried.push((*order, place, Slot::Born));
                }
                let life = delta.stamp(&Slot::Life).filter(|life| *life < entry.stamp());
                if life.is_some_and(|life| unsourced(&life)) {
                    carried.push((*order, place, Slot::Life));
                }
            }
        }

        carried
    }

    // Every entry no answer reached yet, which a step over the whole queue reads.
    pub(crate) fn join_unsettled(&mut self, reader: &mut SliceReader<'_>) -> Result<(), Stopped> {
        let unsettled = [EntryState::Held, EntryState::Ready, EntryState::Sent];
        let unsettled = unsettled.map(|state| KeySet::standing(&self.handle, state.name()));
        let queue = Queue::read(reader, self.registry, &unsettled, &Ending::none())?;
        self.outbox.join(&queue.ok_or(Stopped::Lacking)?);
        Ok(())
    }

    // The entries some ranges of the queue hold, beside those already here.
    pub(crate) fn join(
        &mut self,
        reader: &mut SliceReader<'_>,
        ranges: &BTreeSet<KeySet>,
    ) -> Result<(), Stopped> {
        let ranges: Vec<KeySet> = ranges.iter().cloned().collect();
        let queue = Queue::read(reader, self.registry, &ranges, &Ending::none())?;
        self.outbox.join(&queue.ok_or(Stopped::Lacking)?);
        Ok(())
    }

    // Stamps the server gave or holds: the replica's clock goes past them, and no recovery lowers it beneath them.
    pub fn observe(&mut self, stamps: &[Stamp]) {
        self.meta = self.meta.clone().observing(stamps).admitting(stamps);
    }

    // Each entry named is written after what the server just told of the same slots: those slots of it take one new stamp, and what later entries carry of them follows.
    pub fn stamp_anew(
        &mut self,
        rewritten: &[(u64, Vec<(DeltaPlace, Slot)>)],
        followers: &Followers,
    ) -> Result<(), Stopped> {
        let no_stamp = |_: StampError| Stopped::from(Malformed::new(MalformedReason::Clock));
        let phys_now = self.meta.phys_now(self.now);
        let mut clock = self.meta.clock(self.actor).map_err(no_stamp)?;

        for (order, slots) in rewritten {
            let stamp = clock.tick(phys_now).map_err(no_stamp)?;
            for (place, slot) in slots {
                self.outbox.restamp(*order, *place, slot, stamp, followers);
            }
            self.meta = self.meta.clone().with_clock_at(&stamp);
        }

        Ok(())
    }

    // The replica takes another id, as its server says this one is another device's too: it numbers from one again, and what it had sent goes again.
    pub fn reidentify(&mut self, replica: ReplicaId) {
        for order in self.outbox.places(&[EntryState::Sent]) {
            if let Some(entry) = self.outbox.entry(order).cloned() {
                self.outbox.put(entry.reidentified());
            }
        }

        self.meta = self.meta.clone().reidentified(replica);
    }

    // The server was restored, and says so by another epoch: what it answered since the copy it was restored from may be gone. The replica draws every write again that no answer of this epoch covers and reads every scope anew. It takes a new id with it, by which it sends them again.
    pub(crate) fn change_epoch(
        &mut self,
        reader: &mut SliceReader<'_>,
        epoch: &str,
    ) -> Result<(), Stopped> {
        let whole = [KeySet::replica(Table::OutboxEntry, &self.handle)];
        let queue = Queue::read(reader, self.registry, &whole, &Ending::none())?;
        self.followed.rewind(reader)?;
        let journal = Journal::read(reader, self.registry, &self.handle)?;
        let (Some(queue), Some(journal)) = (queue, journal) else {
            return Err(Stopped::Lacking);
        };
        self.outbox.join(&queue);

        // An answer of another epoch is no answer: what its entry wrote is drawn again, where a cursor covered it.
        for order in self.outbox.places(&[EntryState::Acked]) {
            if let Some(entry) = self.outbox.entry(order).cloned() {
                self.outbox.put(entry.in_epoch(epoch));
            }
        }

        // A source still queued earns its proof again; what an entry that is gone proved is lost with its epoch.
        let queued = self.outbox.entries().into_iter();
        let queued = queued.map(|entry| entry.local_id().text()).collect();
        self.journal = Some(journal.in_epoch(self.meta.server_epoch(), epoch, &queued));

        self.meta = self.meta.clone().in_epoch(epoch);
        Ok(())
    }

    // A decision that tells all the steps moved, whoever asked for them.
    pub(crate) fn decided(&self) -> Decided {
        Decided::new()
            .with_change(self.change())
            .with_arrived(self.followed.arrived())
            .with_telemetry(self.telemetry.clone())
    }

    // What the steps moved in the active replica, named.
    fn change(&self) -> StoreChange {
        let mut change = StoreChange::new().with_ended(self.outbox.ended());
        for entry in self.outbox.changed() {
            change = change.with_entry(entry.local_id());
        }
        for (scope, name) in self.outbox.moved() {
            change = change.with_record(&scope, &name);
        }
        let shown = self.notices.values().filter_map(Notice::shown_in);
        for scope in shown.chain(&self.dismissed_in) {
            change = change.with_notice(scope);
        }

        let change = self.followed.change(change);
        match &self.products {
            Some(products) => products.change(change),
            None => change,
        }
    }

    pub(crate) fn offload(&self, batch: &mut Batch) {
        batch.put(&self.meta);
        self.outbox.offload(batch);
        for notice in self.notices.values() {
            batch.put(notice);
        }
        if let Some(products) = &self.products {
            products.offload(batch);
        }

        self.followed.offload(batch);
        if let Some(journal) = &self.journal {
            journal.offload(batch);
        }
    }
}
