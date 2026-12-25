use std::collections::BTreeMap;
use std::iter;

use sync_core::id::ScopeRef;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::number::Number;
use sync_replica::call::Query;
use sync_replica::decisions::subscribe::Subscribe;
use sync_replica::door::{Door, Frames};
use sync_replica::instance::open::OpenScope;
use sync_replica::instance::value::Instance;
use sync_replica::views::view::ViewKind;

use crate::errors::HostError;
use crate::replica::byte_store::{
    ByteMet, ByteRecord, ByteSelection, ByteSet, ByteStore, ByteWrite,
};
use crate::replica::client_steps::{StepHost, StepHosts};
use crate::replica::rounds::Rounds;

// One call as a host of the door holds it through a transaction: what it asks, and the slice its rounds loaded, each part a frame.
pub struct DoorCall {
    asked: &'static str,
    name: &'static str,
    args: Json,
    slice: Vec<Json>,
    named: Vec<Vec<u8>>,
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
        }
    }

    // The instance as the door last answered it, handed back unread: a frame of the call, named among its arguments.
    pub fn with_instance(mut self, instance: &[u8]) -> Self {
        self.named.push(instance.to_vec());
        let index = Json::Number(Number::count(self.named.len() as u64));

        let members = self.args.as_object().map(|args| args.members().to_vec());
        let members = members.unwrap_or_default().into_iter().chain([("instance".into(), index)]);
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
        match self.text("outcome")? {
            "refused" => Err(HostError::DoorRefused {
                code: self.text("code")?.into(),
            }),
            "corrupt" => Err(HostError::DoorCorrupt {
                table: self.text("table")?.into(),
            }),
            "unreadable" => {
                let frame = self.members.get("frame").and_then(Json::as_number);
                let frame = frame
                    .and_then(Number::safe_count)
                    .and_then(|frame| usize::try_from(frame).ok());
                Err(HostError::DoorUnreadable {
                    frame: frame.ok_or(HostError::OutcomeUnread { place: "frame" })?,
                    fault: self.text("fault")?.into(),
                })
            }
            _ => Err(HostError::OutcomeUnread { place: "outcome" }),
        }
    }
}

// A host of the door in memory, as the web's is: it packs frames, looks inside frame 0 only, and hands every key, body and instance on unread.
pub struct DoorHost<'d> {
    door: &'d Door,
    store: ByteStore,
    // The instance as a frame. No call of the door answers an engine's first one yet, so this host takes that from the library.
    instance: Vec<u8>,
    // The most rounds a call of each name took.
    most_rounds: BTreeMap<&'static str, usize>,
}

impl<'d> DoorHost<'d> {
    pub fn new(door: &'d Door) -> Self {
        Self {
            door,
            store: ByteStore::new(),
            instance: Instance::new().canonical().into_string().into_bytes(),
            most_rounds: BTreeMap::new(),
        }
    }

    pub fn store(&self) -> &ByteStore {
        &self.store
    }

    pub fn most_rounds(&self) -> &BTreeMap<&'static str, usize> {
        &self.most_rounds
    }

    // One decision inside one transaction: the call grows by each round's answers, and the writes are read whole before one is applied. The instance it names is adopted once they are in.
    pub fn decide(&mut self, mut call: DoorCall) -> Result<DoorOutcome, HostError> {
        let request = call.name;
        let mut rounds = Rounds::new(request);

        let decided = loop {
            let outcome = DoorOutcome::new(&self.door.decide(&call.frames()))?;
            match outcome.text("outcome")? {
                "decided" => break outcome,
                "lacks" => {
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
        if let Some(instance) = decided.members.get("instance") {
            self.instance = decided.frame("instance", Some(instance))?.to_vec();
        }

        let most = self.most_rounds.entry(request).or_default();
        *most = rounds.count().max(*most);
        Ok(decided)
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

impl StepHost for DoorHost<'_> {
    fn seed_device(&mut self, device: &Json) -> Result<(), HostError> {
        let args = ObjectBuilder::new().json("device", device.clone()).object();
        self.decide(DoorCall::request("seedDevice", args))?;
        Ok(())
    }

    fn read_device(&self) -> Result<Canonical, HostError> {
        let call = DoorCall::query(Query::DEVICE, ObjectBuilder::new().object());
        let answer = self.read(call)?;
        Canonical::parse(&answer).map_err(|_| HostError::OutcomeUnread { place: "answer" })
    }

    // A view's arguments are those of the corpus's step: the scope, and whether the held entries are drawn.
    fn read_view(&self, scope: &ScopeRef, kind: ViewKind) -> Result<Canonical, HostError> {
        let with_held = match kind {
            ViewKind::Drawn => true,
            ViewKind::Stored => false,
        };
        let args =
            ObjectBuilder::new().str("scope", &scope.to_string()).bool("withHeld", with_held);

        let answer = self.read(DoorCall::query(Query::VIEW, args.object()))?;
        Canonical::parse(&answer).map_err(|_| HostError::OutcomeUnread { place: "answer" })
    }

    // An answer is a frame where the decision holds one, and the step answers nothing where it names none.
    fn subscribe(&mut self, scope: &OpenScope) -> Result<Canonical, HostError> {
        let args = ObjectBuilder::new().str("scope", &scope.scope().to_string()).object();
        let call = DoorCall::request(Subscribe::NAME, args).with_instance(&self.instance);
        let decided = self.decide(call)?;

        let Some(answer) = decided.members.get("answer") else {
            return Ok(Canonical::new(&Json::Null));
        };
        let answer = decided.frame("answer", Some(answer))?;
        Canonical::parse(answer).map_err(|_| HostError::OutcomeUnread { place: "answer" })
    }

    fn read_subscriptions(&self) -> Result<Canonical, HostError> {
        let call = DoorCall::query(Query::SUBSCRIPTIONS, ObjectBuilder::new().object());
        let answer = self.read(call.with_instance(&self.instance))?;
        Canonical::parse(&answer).map_err(|_| HostError::OutcomeUnread { place: "answer" })
    }
}

// Each vector's host goes through the door, as the web's does.
impl StepHosts for Door {
    fn open(&self) -> Box<dyn StepHost + '_> {
        Box::new(DoorHost::new(self))
    }
}
