use std::collections::BTreeMap;
use std::iter;
use std::sync::Arc;

use sync_core::id::{GestureId, ProductName, RecordId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::number::Number;
use sync_replica::clock::ClockReading;
use sync_replica::decisions::commit_act::CommitAct;
use sync_replica::door::{Door, Frames};
use sync_replica::hooks::answered_push::{HeardResult, HeardResults, LandedRows, RenamedRecord};
use sync_replica::hooks::questions::{
    Hook, HookAnswer, MetRows, ProductHooks, Question, RowValues,
};
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::value::Instance;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::model::references::RecordName;
use sync_replica::rounds::Rounds;
use sync_replica::store::key::Table;

use crate::errors::HostError;
use crate::replica::byte_store::{
    ByteMet, ByteRecord, ByteSelection, ByteSet, ByteStore, ByteWrite,
};
use crate::replica::client_steps::{StepCall, StepHost, StepHosts, VectorTerms};
use crate::replica::probe_hooks::ProbeHooks;

// One call as a host of the door holds it through a transaction: what it asks, and the slice its rounds loaded, each part a frame.
#[derive(Clone)]
pub struct DoorCall {
    asked: &'static str,
    name: &'static str,
    args: Json,
    slice: Vec<Json>,
    named: Vec<Vec<u8>>,
    // The tab that adopts the instance its decision answers: the one whose instance it carries, or the one it starts.
    tab: Option<EngineActor>,
    // Where its products' answers stand among its frames, once a question was answered.
    hook_answers: Option<usize>,
}

impl DoorCall {
    pub fn request(name: &'static str, args: Json) -> Self {
        Self::new("request", name, args)
    }

    pub fn query(name: &'static str, args: Json) -> Self {
        Self::new("query", name, args)
    }

    fn new(asked: &'static str, name: &'static str, args: Json) -> Self {
        Self {
            asked,
            name,
            args,
            slice: Vec::new(),
            named: Vec::new(),
            tab: None,
            hook_answers: None,
        }
    }

    // The act the query is read through, as it would cross alone: its frames are the call's first, so what its arguments name stands where they name it.
    pub fn with_act(self, act: DoorCall) -> Self {
        let through = Self {
            named: act.named,
            ..self
        };
        through.given("act", act.args)
    }

    // A tab's instance as the door last answered it, handed back unread: a frame of the call, named among its arguments.
    pub fn with_instance(mut self, tab: EngineActor, instance: &[u8]) -> Self {
        self.named.push(instance.to_vec());
        let index = Json::Number(Number::count(self.named.len() as u64));

        self.tab = Some(tab);
        self.given("instance", index)
    }

    // The clocks' reading the host took for the call, among its arguments.
    pub fn with_moment(self, moment: &ClockReading) -> Self {
        self.given("moment", moment.to_json())
    }

    // The gesture ids the host minted for the call, among its arguments.
    pub fn with_gesture_ids(self, minted: &[GestureId]) -> Self {
        let minted = minted.iter().map(|id| Json::String(id.as_str().into()));
        self.given("gestureIds", Json::Array(minted.collect()))
    }

    // The replica ids the host minted for the call, among its arguments.
    pub fn with_replica_ids(self, minted: &[ReplicaId]) -> Self {
        let minted = minted.iter().map(|id| Json::String(id.as_str().into()));
        self.given("ids", Json::Array(minted.collect()))
    }

    // The actors the host minted for the call, among its arguments. The instance the door answers such a call is a frame its host cannot read, and bears the actor given: that one's tab adopts it, whichever tab asked.
    pub fn with_actors(mut self, minted: &[EngineActor]) -> Self {
        self.tab = minted.first().copied().or(self.tab);
        let minted = minted.iter().map(|actor| Json::String(actor.as_str().into()));
        self.given("actors", Json::Array(minted.collect()))
    }

    // The fork guards the host minted for the call, among its arguments.
    pub fn with_fork_guards(self, minted: &[ForkGuard]) -> Self {
        let minted = minted.iter().map(|guard| Json::String(guard.as_str().into()));
        self.given("forkGuards", Json::Array(minted.collect()))
    }

    // The random bytes the host drew for the call: a frame of the call, named among its arguments.
    pub fn with_draws(mut self, drawn: &[u8]) -> Self {
        self.named.push(drawn.to_vec());
        let index = Json::Number(Number::count(self.named.len() as u64));

        self.given("draws", index)
    }

    // The body of the server's answer, as its bytes came: a frame of the call, named among its arguments.
    pub fn with_body(mut self, body: &[u8]) -> Self {
        self.named.push(body.to_vec());
        let index = Json::Number(Number::count(self.named.len() as u64));

        self.given("body", index)
    }

    // The key the turn before keyed the store through, as the door answered it: a frame of the call, named among its arguments.
    pub fn with_keyed_through(mut self, keyed_through: &[u8]) -> Self {
        self.named.push(keyed_through.to_vec());
        let index = Json::Number(Number::count(self.named.len() as u64));

        self.given("keyedThrough", index)
    }

    // What the products answered so far: a frame of the call, a list in the order they were asked, named among its arguments in place of the one before.
    pub fn with_hook_answers(mut self, answers: &[HookAnswer]) -> Self {
        let answers = answers.iter().map(HookAnswer::to_json);
        let answers = Canonical::new(&Json::Array(answers.collect()));
        let answers = answers.into_string().into_bytes();

        match self.hook_answers {
            Some(named) => {
                self.named[named] = answers;
                self
            }
            None => {
                self.named.push(answers);
                self.hook_answers = Some(self.named.len() - 1);
                let index = Json::Number(Number::count(self.named.len() as u64));
                self.given("hookAnswers", index)
            }
        }
    }

    // One more member among the arguments, which the host gives beside what the call says.
    fn given(mut self, name: &str, value: Json) -> Self {
        let members = self.args.as_object().map(|args| args.members().to_vec());
        let members = members.unwrap_or_default().into_iter().chain([(name.into(), value)]);
        self.args = Json::Object(Object::new(members.collect()));
        self
    }

    // One answered selection: the frame its `Lacks` gave it as, handed back unread, with the key and body of every record the walk met, and the search key it met each at where the store gave one.
    pub fn load(&mut self, selection: &[u8], found: &[ByteMet<'_>]) {
        let mut add = |frame: &[u8]| {
            self.named.push(frame.to_vec());
            Json::Number(Number::count(self.named.len() as u64))
        };

        let selection = add(selection);
        let mut records = Vec::new();
        for met in found {
            let key = add(met.record().key());
            let body = add(met.record().body());
            let record = ObjectBuilder::new().json("key", key).json("body", body);
            let record = match met.search_key() {
                Some(search_key) => record.json("searchKey", add(search_key)),
                None => record,
            };
            records.push(record.object());
        }

        let answered = ObjectBuilder::new().json("selection", selection);
        self.slice.push(answered.json("found", Json::Array(records.into())).object());
    }

    // The call as it crosses: frame 0 names every other frame once.
    pub fn frames(&self) -> Frames {
        let slice = Json::Array(self.slice.clone().into());
        let directory =
            ObjectBuilder::new().json("args", self.args.clone()).str(self.asked, self.name);
        let directory = Canonical::new(&directory.json("slice", slice).object());

        let directory = directory.into_string().into_bytes();
        let frames: Vec<Vec<u8>> =
            iter::once(directory).chain(self.named.iter().cloned()).collect();
        Frames::new(&frames)
    }
}

// What the door answered, as its host reads it: frame 0's members, and the frames they name. The host looks inside frame 0 only.
pub struct DoorOutcome {
    members: Json,
    frames: Vec<Vec<u8>>,
}

impl DoorOutcome {
    pub fn new(outcome: &Frames) -> Result<Self, HostError> {
        let unread = HostError::OutcomeUnread { place: "frame 0" };
        let frames = outcome.frames().map_err(|_| unread.clone())?;
        let members = frames.first().and_then(|first| Json::parse(first).ok()).ok_or(unread)?;

        let frames = frames.into_iter().map(<[u8]>::to_vec).collect();
        Ok(Self { members, frames })
    }

    // The key an engine start keyed its store through, which its host asks it again with; none where the outcome names none.
    pub fn keyed_through(&self) -> Result<Option<Vec<u8>>, HostError> {
        let next = self.members.get("next");
        let Some(keyed_through) = next.and_then(|next| next.get("keyedThrough")) else {
            return Ok(None);
        };
        let keyed_through = self.frame("next.keyedThrough", Some(keyed_through))?;
        Ok(Some(keyed_through.to_vec()))
    }

    // Whether the outcome asks its host to make the same call again.
    pub fn asks_again(&self) -> bool {
        let next = self.members.get("next");
        next.and_then(|next| next.get("again")) == Some(&Json::Bool(true))
    }

    // The question a `Lacks` asks its products; none where it asks none.
    pub fn question(&self) -> Result<Option<Question>, HostError> {
        let unread = HostError::OutcomeUnread { place: "question" };
        let Some(question) = self.members.get("question") else {
            return Ok(None);
        };
        let hook = question.get("hook").and_then(Json::as_str);
        let hook = Hook::ALL.into_iter().find(|known| hook == Some(known.name()));
        let asked = Json::parse(self.frame("question.asked", question.get("asked"))?);
        let (Some(hook), Ok(asked)) = (hook, asked) else {
            return Err(unread);
        };

        let products = asked.as_object().map(Object::members).unwrap_or_default().iter();
        let products = products
            .map(|(product, asked)| Some((ProductName::new(product).ok()?, asked)))
            .collect::<Option<BTreeMap<ProductName, &Json>>>()
            .ok_or(unread.clone())?;
        let rows = |products: BTreeMap<ProductName, &Json>| {
            let rows = products.into_iter();
            rows.map(|(product, rows)| Some((product, RowValues::decode(rows)?)))
                .collect::<Option<BTreeMap<ProductName, RowValues>>>()
        };
        let question = match hook {
            Hook::PendingRows => rows(products).map(Question::PendingRows),
            Hook::EndingRows => rows(products).map(Question::EndingRows),
            Hook::AdoptedRows => {
                let met = products.into_iter().map(|(product, met)| {
                    let incoming = met.get("incoming").and_then(RowValues::decode)?;
                    let kept = met.get("kept").and_then(RowValues::decode)?;
                    Some((product, MetRows::new(incoming, kept)))
                });
                met.collect::<Option<BTreeMap<ProductName, MetRows>>>().map(Question::AdoptedRows)
            }
            Hook::PushResults => {
                let heard = products.into_iter().map(|(product, heard)| {
                    let results = heard.get("results")?.as_array()?.iter().map(|result| {
                        let command =
                            result.get("command").filter(|command| **command != Json::Null);
                        let epoch = result.get("epoch")?.as_str()?;
                        let said = result.get("result")?.clone();
                        Some(HeardResult::new(command.cloned(), said, epoch))
                    });
                    let results = results.collect::<Option<Vec<HeardResult>>>()?;
                    let rows = RowValues::decode(heard.get("rows")?)?;
                    let notices = heard.get("notices")?.as_object()?.members().iter().cloned();
                    Some((product, HeardResults::new(results, rows, notices.collect())))
                });
                heard.collect::<Option<_>>().map(Question::PushResults)
            }
            Hook::RenamedRows => {
                let renamed = products.into_iter().map(|(product, renamed)| {
                    let name = |id: &str| {
                        let id = RecordId::new(renamed.get(id)?).ok()?;
                        Some(RecordName::new(renamed.get("t")?.as_str()?, id))
                    };
                    let rows = RowValues::decode(renamed.get("rows")?)?;
                    Some((
                        product,
                        RenamedRecord::new(name("from")?, name("to")?, rows),
                    ))
                });
                renamed.collect::<Option<_>>().map(Question::RenamedRows)
            }
            Hook::LandedRows => {
                let landed = products.into_iter().map(|(product, landed)| {
                    let landed = landed.as_object()?.members().iter().map(|(row_key, rows)| {
                        let moved = rows.get("moved")?.as_array()?.iter().cloned();
                        let landed = LandedRows::new(rows.get("kept")?.clone());
                        Some((row_key.clone(), moved.fold(landed, LandedRows::with_moved)))
                    });
                    Some((product, landed.collect::<Option<_>>()?))
                });
                landed.collect::<Option<_>>().map(Question::LandedRows)
            }
        };
        question.map(Some).ok_or(unread)
    }

    pub fn text(&self, member: &'static str) -> Result<&str, HostError> {
        let text = self.members.get(member).and_then(Json::as_str);
        text.ok_or(HostError::OutcomeUnread { place: member })
    }

    pub fn items(&self, member: &'static str) -> Result<&[Json], HostError> {
        let items = self.members.get(member).and_then(Json::as_array);
        items.ok_or(HostError::OutcomeUnread { place: member })
    }

    // The frame a member names by its index.
    pub fn frame(&self, place: &'static str, index: Option<&Json>) -> Result<&[u8], HostError> {
        let index = index.and_then(Json::as_number).and_then(Number::safe_count);
        let index = index.and_then(|index| usize::try_from(index).ok());
        let frame = index.and_then(|index| self.frames.get(index));
        frame.map(Vec::as_slice).ok_or(HostError::OutcomeUnread { place })
    }

    // A key set of frame 0 in the store's terms: each table by its name, each key and bound as the bytes of the frame that carries it.
    pub fn key_set(&self, named: &Json) -> Result<ByteSet, HostError> {
        let table = |named: &Json| {
            let table = named.get("table").and_then(Json::as_str);
            table.map(String::from).ok_or(HostError::OutcomeUnread { place: "table" })
        };

        match named.get("by").and_then(Json::as_str) {
            Some("keys") => {
                let keys = named.get("keys").and_then(Json::as_array);
                let keys = keys.ok_or(HostError::OutcomeUnread { place: "keys" })?;

                let mut held = Vec::new();
                for key in keys {
                    let bytes = self.frame("keys.key", key.get("key"))?;
                    held.push((table(key)?, bytes.to_vec()));
                }
                Ok(ByteSet::Keys(held))
            }
            Some("keyRange") => Ok(ByteSet::KeyRange {
                table: table(named)?,
                lower: self.frame("lower", named.get("lower"))?.to_vec(),
                upper: self.frame("upper", named.get("upper"))?.to_vec(),
            }),
            Some("searchRange") => Ok(ByteSet::SearchRange {
                table: table(named)?,
                lower: self.frame("lower", named.get("lower"))?.to_vec(),
                upper: self.frame("upper", named.get("upper"))?.to_vec(),
            }),
            Some(_) | None => Err(HostError::OutcomeUnread { place: "by" }),
        }
    }

    // Each row of a `Lacks`: the frame that names its selection to the library, and what its host asks the store for.
    pub fn rows(&self) -> Result<Vec<(&[u8], ByteSelection)>, HostError> {
        let mut rows = Vec::new();
        for row in self.items("rows")? {
            let selection = self.frame("rows.selection", row.get("selection"))?;
            let set = self.key_set(row)?;

            let descending = row.get("direction").and_then(Json::as_str) == Some("descending");
            let limit = row.get("limit").and_then(Json::as_number).and_then(Number::safe_count);
            let limit = limit.and_then(|limit| usize::try_from(limit).ok());

            rows.push((selection, ByteSelection::new(set, descending, limit)));
        }

        Ok(rows)
    }

    // The writes of a `decided`, in their order: a put's key, body and search keys are each a frame.
    pub fn writes(&self) -> Result<Vec<ByteWrite>, HostError> {
        let unread = |place| HostError::OutcomeUnread { place };

        let mut writes = Vec::new();
        for write in self.items("writes")? {
            match write.get("write").and_then(Json::as_str) {
                Some("put") => {
                    let table = write.get("table").and_then(Json::as_str).ok_or(unread("table"))?;
                    let key = self.frame("writes.key", write.get("key"))?;
                    let body = self.frame("writes.body", write.get("body"))?;
                    let named = write.get("searchKeys").and_then(Json::as_array);
                    let mut search_keys = Vec::new();
                    for index in named.ok_or(unread("writes.searchKeys"))? {
                        let search_key = self.frame("writes.searchKeys", Some(index))?;
                        search_keys.push(search_key.to_vec());
                    }

                    writes.push(ByteWrite::Put {
                        table: table.into(),
                        record: ByteRecord::new(key.to_vec(), body.to_vec(), search_keys),
                    });
                }
                Some("delete") => writes.push(ByteWrite::Delete(self.key_set(write)?)),
                Some(_) | None => return Err(unread("writes.write")),
            }
        }

        Ok(writes)
    }

    // The error a call ends with at this outcome, which decided nothing and answered nothing.
    pub fn ended<T>(&self) -> Result<T, HostError> {
        let said = |member: &str| self.members.get(member).and_then(Json::as_str).map(String::from);
        let counted = |member: &str| {
            let count = self.members.get(member).and_then(Json::as_number);
            count.and_then(Number::safe_count).and_then(|count| usize::try_from(count).ok())
        };

        match self.text("outcome")? {
            "refused" => Err(HostError::DoorRefused {
                code: self.text("code")?.into(),
                reason: said("reason").map(String::into_boxed_str),
                change: counted("change"),
                segment: counted("segment"),
            }),
            "actRefused" => {
                let unread = HostError::OutcomeUnread { place: "answer" };
                let refused = self.frame("answer", self.members.get("answer"))?;
                Err(HostError::ActRefused(
                    Canonical::parse(refused).map_err(|_| unread)?,
                ))
            }
            "forgets" => {
                let unread = HostError::OutcomeUnread { place: "args" };
                let args = self.frame("args", self.members.get("args"))?;
                Err(HostError::Forgets(
                    Canonical::parse(args).map_err(|_| unread)?,
                ))
            }
            "corrupt" => Err(HostError::DoorCorrupt {
                table: self.text("table")?.into(),
            }),
            "unreadable" => Err(HostError::DoorUnreadable {
                frame: counted("frame").ok_or(HostError::OutcomeUnread { place: "frame" })?,
                fault: self.text("fault")?.into(),
                place: said("place"),
            }),
            _ => Err(HostError::OutcomeUnread { place: "outcome" }),
        }
    }
}

// A host of the door in memory, as the web's is: it packs frames, looks inside frame 0 only, and hands every key, body and instance on unread.
pub struct DoorHost<'d> {
    door: &'d Door,
    products: Arc<dyn ProductHooks>,
    store: ByteStore,
    // Each tab's instance as a frame, by the actor its engine started with. A vector that runs no engine start has a tab that never asked for one, so this host takes that tab's first from the library.
    tabs: BTreeMap<EngineActor, Vec<u8>>,
    // What its decisions told whoever observes the engine, in order.
    events: Vec<Canonical>,
    // What they reported to whoever runs the service, in order.
    telemetry: Vec<Canonical>,
    // The most rounds a call of each name took.
    most_rounds: BTreeMap<&'static str, usize>,
    // What its decisions moved in what the active replica's views show, in order: one for each that moved anything.
    changes: Vec<Canonical>,
}

impl<'d> DoorHost<'d> {
    pub fn new(door: &'d Door) -> Self {
        Self {
            door,
            products: Arc::new(ProbeHooks),
            store: ByteStore::new(),
            tabs: BTreeMap::new(),
            events: Vec::new(),
            telemetry: Vec::new(),
            most_rounds: BTreeMap::new(),
            changes: Vec::new(),
        }
    }

    // The same host, whose products have these hooks in place of the probe's own.
    pub fn with_products(self, products: Arc<dyn ProductHooks>) -> Self {
        Self { products, ..self }
    }

    // A host over a store as another left it: what a process finds that opens a store again, with no instance of the one before.
    pub fn reopened(door: &'d Door, store: ByteStore) -> Self {
        Self {
            store,
            ..Self::new(door)
        }
    }

    pub fn store(&self) -> &ByteStore {
        &self.store
    }

    // A record no decision wrote, as a store that was damaged holds one: its test composes it, key and all.
    pub fn hold(&mut self, table: Table, record: ByteRecord) {
        let table = table.name().into();
        self.store.apply(vec![ByteWrite::Put { table, record }]);
    }

    pub fn most_rounds(&self) -> &BTreeMap<&'static str, usize> {
        &self.most_rounds
    }

    // The frame of the instance a tab holds: what the door last answered its decision, and before any the one its engine started with.
    pub fn tab(&self, actor: EngineActor) -> Vec<u8> {
        let held = self.tabs.get(&actor).cloned();
        held.unwrap_or_else(|| Instance::new(actor).canonical().into_string().into_bytes())
    }

    // One decision inside one transaction: the call grows by each round's answers, and the writes are read whole before one is applied. The instance it names is adopted by the call's tab once they are in.
    pub fn decide(&mut self, mut call: DoorCall) -> Result<DoorOutcome, HostError> {
        let request = call.name;
        let mut rounds = Rounds::new(request);
        let mut answers: Vec<HookAnswer> = Vec::new();

        let decided = loop {
            let outcome = DoorOutcome::new(&self.door.decide(&call.frames()))?;
            match outcome.text("outcome")? {
                "decided" => break outcome,
                "lacks" => {
                    // This host mints no id and draws no byte: whoever made the call makes it again with what it lacks.
                    if let Some(kinds) = outcome.members.get("ids") {
                        let kinds = kinds.as_array().map(|kinds| kinds.iter().map(Json::as_str));
                        let kinds = kinds.and_then(|kinds| kinds.collect::<Option<Vec<&str>>>());
                        let kinds = kinds.ok_or(HostError::OutcomeUnread { place: "ids" })?;
                        return Err(HostError::LacksIds {
                            call: request,
                            kinds: kinds.into_iter().map(String::from).collect(),
                        });
                    }
                    if let Some(draws) = outcome.members.get("draws") {
                        let draws = draws.as_number().and_then(Number::safe_count);
                        let draws = draws.and_then(|draws| usize::try_from(draws).ok());
                        let draws = draws.ok_or(HostError::OutcomeUnread { place: "draws" })?;
                        return Err(HostError::LacksDraws {
                            call: request,
                            draws,
                        });
                    }

                    if let Some(question) = outcome.question()? {
                        rounds.ask(&question)?;
                        answers.push(question.answered_by(self.products.as_ref()));
                        call = call.with_hook_answers(&answers);
                        continue;
                    }

                    let rows = outcome.rows()?;
                    let lacked: Vec<Vec<u8>> =
                        rows.iter().map(|(frame, _)| frame.to_vec()).collect();
                    rounds.open(&lacked)?;

                    for (selection, asked) in &rows {
                        call.load(selection, &self.store.load(asked));
                    }
                }
                _ => return outcome.ended(),
            }
        };

        self.store.apply(decided.writes()?);
        let answered = decided.members.get("instance");
        if let (Some(tab), Some(instance)) = (call.tab, answered) {
            self.tabs.insert(tab, decided.frame("instance", Some(instance))?.to_vec());
        }

        // An event is a frame where the decision emitted one, and the outcome names none where it emitted none.
        let emitted = decided.members.get("events").and_then(Json::as_array);
        for event in emitted.unwrap_or_default() {
            let event = Canonical::parse(decided.frame("events", Some(event))?);
            self.events.push(event.map_err(|_| HostError::OutcomeUnread { place: "events" })?);
        }

        // A word of telemetry is one too.
        let reported = decided.members.get("telemetry").and_then(Json::as_array);
        for word in reported.unwrap_or_default() {
            let word = Canonical::parse(decided.frame("telemetry", Some(word))?);
            let word = word.map_err(|_| HostError::OutcomeUnread { place: "telemetry" })?;
            self.telemetry.push(word);
        }

        // A change is a frame where the decision moved what a view shows, and the outcome names none where it moved nothing.
        if let Some(change) = decided.members.get("change") {
            let change = Canonical::parse(decided.frame("change", Some(change))?);
            self.changes.push(change.map_err(|_| HostError::OutcomeUnread { place: "change" })?);
        }

        let most = self.most_rounds.entry(request).or_default();
        *most = rounds.count().max(*most);
        Ok(decided)
    }

    // A request of the table as it crosses, with the instance its tab holds now.
    pub fn crossing(&self, call: &StepCall) -> DoorCall {
        let crossing = DoorCall::request(call.name(), call.args().clone());
        let crossing = match call.tab() {
            Some(tab) => crossing.with_instance(tab, &self.tab(tab)),
            None => crossing,
        };
        let crossing = match call.moment() {
            Some(moment) => crossing.with_moment(moment),
            None => crossing,
        };
        let crossing = match call.gesture_ids() {
            Some(minted) => crossing.with_gesture_ids(minted),
            None => crossing,
        };
        let crossing = match call.draws() {
            Some(drawn) => crossing.with_draws(drawn),
            None => crossing,
        };
        let crossing = match call.replica_ids() {
            Some(minted) => crossing.with_replica_ids(minted),
            None => crossing,
        };
        let crossing = match call.actors() {
            Some(minted) => crossing.with_actors(minted),
            None => crossing,
        };
        let crossing = match call.fork_guards() {
            Some(minted) => crossing.with_fork_guards(minted),
            None => crossing,
        };
        match call.body() {
            Some(body) => crossing.with_body(body),
            None => crossing,
        }
    }

    // One query inside one read transaction, by the same loop. Its answer is a frame, which the host parses where it wants an object.
    pub fn read(&self, mut call: DoorCall) -> Result<Vec<u8>, HostError> {
        let mut rounds = Rounds::new(call.name);

        loop {
            let outcome = DoorOutcome::new(&self.door.read(&call.frames()))?;
            match outcome.text("outcome")? {
                "answered" => {
                    let answer = outcome.frame("answer", outcome.members.get("answer"))?;
                    return Ok(answer.to_vec());
                }
                "lacks" => {
                    // This host mints no id and draws no byte: whoever made the call makes it again with what it lacks.
                    if let Some(kinds) = outcome.members.get("ids") {
                        let kinds = kinds.as_array().map(|kinds| kinds.iter().map(Json::as_str));
                        let kinds = kinds.and_then(|kinds| kinds.collect::<Option<Vec<&str>>>());
                        let kinds = kinds.ok_or(HostError::OutcomeUnread { place: "ids" })?;
                        return Err(HostError::LacksIds {
                            call: call.name,
                            kinds: kinds.into_iter().map(String::from).collect(),
                        });
                    }
                    if let Some(draws) = outcome.members.get("draws") {
                        let draws = draws.as_number().and_then(Number::safe_count);
                        let draws = draws.and_then(|draws| usize::try_from(draws).ok());
                        let draws = draws.ok_or(HostError::OutcomeUnread { place: "draws" })?;
                        let call = match outcome.members.get("act") {
                            Some(_) => CommitAct::NAME,
                            None => call.name,
                        };
                        return Err(HostError::LacksDraws { call, draws });
                    }

                    let rows = outcome.rows()?;
                    let lacked: Vec<Vec<u8>> =
                        rows.iter().map(|(frame, _)| frame.to_vec()).collect();
                    rounds.open(&lacked)?;

                    for (selection, asked) in &rows {
                        call.load(selection, &self.store.load(asked));
                    }
                }
                _ => return outcome.ended(),
            }
        }
    }
}

// A call of the table crosses as its name and its arguments, with what the table names among them: the instance as the frame the door last answered its tab, the clocks' reading, the gesture ids and the random bytes as a frame.
impl StepHost for DoorHost<'_> {
    // An answer is a frame where the decision holds one, and the request answers nothing where it names none.
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError> {
        let crossing = self.crossing(call);
        let mut decided = self.decide(crossing.clone())?;
        while let Some(keyed_through) = decided.keyed_through()? {
            decided = self.decide(crossing.clone().with_keyed_through(&keyed_through))?;
        }

        // An answer of the server's may take more turns than one, each with the instance the one before answered.
        let mut turns = 1;
        while decided.asks_again() && call.goes_on_after(turns) {
            decided = self.decide(self.crossing(&call.next_turn()))?;
            turns += 1;
        }

        let Some(answer) = decided.members.get("answer") else {
            return Ok(Canonical::new(&Json::Null));
        };
        let answer = decided.frame("answer", Some(answer))?;
        Canonical::parse(answer).map_err(|_| HostError::OutcomeUnread { place: "answer" })
    }

    fn query(&self, call: &StepCall) -> Result<Canonical, HostError> {
        let crossing = DoorCall::query(call.name(), call.args().clone());
        let crossing = match call.act() {
            Some(act) => crossing.with_act(self.crossing(act)),
            None => crossing,
        };
        let crossing = match call.tab() {
            Some(tab) => crossing.with_instance(tab, &self.tab(tab)),
            None => crossing,
        };
        let crossing = match call.moment() {
            Some(moment) => crossing.with_moment(moment),
            None => crossing,
        };
        let crossing = match call.gesture_ids() {
            Some(minted) => crossing.with_gesture_ids(minted),
            None => crossing,
        };
        let crossing = match call.draws() {
            Some(drawn) => crossing.with_draws(drawn),
            None => crossing,
        };

        let answer = self.read(crossing)?;
        Canonical::parse(&answer).map_err(|_| HostError::OutcomeUnread { place: "answer" })
    }

    fn events(&self) -> &[Canonical] {
        &self.events
    }

    fn telemetry(&self) -> &[Canonical] {
        &self.telemetry
    }

    fn changes(&self) -> &[Canonical] {
        &self.changes
    }
}

// Each vector's host goes through the door, as the web's does.
impl StepHosts for Door {
    fn open(&self) -> Box<dyn StepHost + '_> {
        Box::new(DoorHost::new(self))
    }

    fn under(&self, terms: VectorTerms) -> Box<dyn StepHosts> {
        Box::new(DoorsUnderTerms::new(self, terms))
    }
}

// The hosts of a vector that says something of its own.
struct DoorsUnderTerms {
    door: Door,
    products: Arc<dyn ProductHooks>,
}

impl DoorsUnderTerms {
    fn new(door: &Door, terms: VectorTerms) -> Self {
        let hooks = Canonical::new(&terms.products().hooks().to_json());
        let door = door.with_limits(terms.limits());
        let Ok(door) = door.with_hooks(hooks.as_str().as_bytes()) else {
            unreachable!("a vector's hooks read kinds the probe declares");
        };
        Self {
            door,
            products: Arc::clone(terms.products()),
        }
    }
}

impl StepHosts for DoorsUnderTerms {
    fn open(&self) -> Box<dyn StepHost + '_> {
        Box::new(DoorHost::new(&self.door).with_products(Arc::clone(&self.products)))
    }

    fn under(&self, terms: VectorTerms) -> Box<dyn StepHosts> {
        Box::new(Self::new(&self.door, terms))
    }
}
