use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::iter;
use std::mem;

use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::number::Number;
use sync_core::stamp::Actor;

use crate::call::{Call, Query, Request};
use crate::clock::ClockReading;
use crate::decisions::commit_act::CommitAct;
use crate::errors::{FrameError, FrameFault, Refusal, RegistryBytesError};
use crate::given::Given;
use crate::hooks::questions::{HookAnswers, Hooks};
use crate::identity::IdKind;
use crate::instance::actor::EngineActor;
use crate::instance::sender::ServerAsk;
use crate::instance::value::Instance;
use crate::limits::Limits;
use crate::model::device_meta::ForkGuard;
use crate::model::unread_scopes::UnreadScopes;
use crate::outcome::{Decision, Lacks, Next, Reading};
use crate::replica::Replica;
use crate::store::batch::StoreWrite;
use crate::store::body::Body;
use crate::store::key::{Key, KeyPart, Range, SearchKey, Table};
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Answered, Met, Slice};

// A list of byte strings as it crosses the door, in one byte string: each frame behind its length, eight bytes, the greatest first.
#[derive(Clone, PartialEq, Eq)]
pub struct Frames(Vec<u8>);

// Frames carry bodies, which may hold a person's words: printed, they say how long each frame is, or how many bytes that are no frames.
impl fmt::Debug for Frames {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut printed = formatter.debug_struct("Frames");
        match self.frames() {
            Ok(frames) => {
                let sizes: Vec<usize> = frames.iter().map(|frame| frame.len()).collect();
                printed.field("frames", &sizes)
            }
            Err(_) => printed.field("bytes", &self.0.len()),
        };

        printed.finish()
    }
}

impl Frames {
    pub fn new(frames: &[Vec<u8>]) -> Self {
        let mut packed = Vec::new();
        for frame in frames {
            packed.extend((frame.len() as u64).to_be_bytes());
            packed.extend(frame);
        }

        Self(packed)
    }

    // Bytes as a host hands them over, which nothing has read yet: `frames` finds what they hold.
    pub fn packed(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    // Each frame, in order. A length is held against the bytes that are left, and nothing is taken or kept by its number.
    pub fn frames(&self) -> Result<Vec<&[u8]>, FrameError> {
        let mut frames = Vec::new();
        let mut rest = self.0.as_slice();

        while !rest.is_empty() {
            let cut = || FrameError::new(frames.len(), FrameFault::Cut);
            let (length, counted) = rest.split_first_chunk::<8>().ok_or_else(cut)?;
            let length = usize::try_from(u64::from_be_bytes(*length)).ok();
            let counted = length.and_then(|length| counted.split_at_checked(length));
            let (frame, after) = counted.ok_or_else(cut)?;

            frames.push(frame);
            rest = after;
        }

        Ok(frames)
    }
}

// The replica's calls as bytes, for a host in another language. It keeps nothing between two calls: each carries its slice whole.
pub struct Door {
    replica: Replica,
}

impl Door {
    pub fn new(registry: &[u8]) -> Result<Self, RegistryBytesError> {
        let document = Json::parse(registry).map_err(RegistryBytesError::NotJson)?;
        let registry = Registry::load(&document).map_err(RegistryBytesError::Refused)?;

        let replica = Replica::new(registry);
        Ok(Self { replica })
    }

    // The same door for a host whose products have hooks: JSON that says, by the hook and the product, which kinds of device row each reads.
    pub fn with_hooks(self, hooks: &[u8]) -> Result<Self, FrameFault> {
        let hooks = Json::parse(hooks).map_err(FrameFault::NotJson)?;
        let no_hooks = FrameFault::shape("hooks", "kinds of row by their hook and their product");
        let hooks = Hooks::decode(&hooks).ok_or(no_hooks)?;

        let replica = self.replica.with_hooks(hooks)?;
        Ok(Self { replica })
    }

    // A door of the same registry under other bounds, for a host in Rust that runs the corpus's vectors. No frame carries a bound, so no other host shrinks one.
    pub fn with_limits(&self, limits: Limits) -> Self {
        Self {
            replica: self.replica.with_limits(limits),
        }
    }

    // What a host makes its stores from, before its first call: the layout's version, and a store for each table, by its name.
    pub fn stores() -> Frames {
        let tables = Replica::tables().map(|table| Json::String(table.name().into()));
        let members = ObjectBuilder::new()
            .str("outcome", "stores")
            .count("layout", Replica::layout())
            .json("tables", Json::Array(tables.into()));

        OutcomeFrames::new().finish(members)
    }

    // `IdKind::mint` over frames: the kind by its name, and the random bytes as a frame of their own. It reads nothing of a replica, so it asks for no door.
    pub fn mint(call: &Frames) -> Frames {
        let outcome = Self::minted(call);
        outcome.unwrap_or_else(|error| OutcomeFrames::unreadable(&error))
    }

    // `Replica::decide` over frames. Frames that are no call are answered as that, and nothing is evaluated.
    pub fn decide(&self, call: &Frames) -> Frames {
        let outcome = self.decision(call);
        outcome.unwrap_or_else(|error| OutcomeFrames::unreadable(&error))
    }

    // `Replica::read` over frames, answered the same way.
    pub fn read(&self, query: &Frames) -> Frames {
        let outcome = self.reading(query);
        outcome.unwrap_or_else(|error| OutcomeFrames::unreadable(&error))
    }

    // The way through `mint`. An id is no content of a person's, so it rides in frame 0; random bytes that ran out are the fault of their frame.
    fn minted(call: &Frames) -> Result<Frames, FrameError> {
        let mut frames = CallFrames::new(call)?;
        let directory = frames.directory(&["entropy", "kind"])?;

        let kind = directory.get("kind").and_then(Json::as_str).and_then(IdKind::named);
        let kind = kind.ok_or(FrameError::new(
            0,
            FrameFault::shape("kind", "a kind of id the door mints"),
        ))?;
        let (frame, entropy) = frames.take("entropy", directory.get("entropy"))?;
        frames.finish()?;

        let minted = kind.mint(entropy);
        let minted = minted.map_err(|error| FrameError::new(frame, FrameFault::Entropy(error)))?;

        let members = ObjectBuilder::new().str("outcome", "minted").str("id", minted.as_str());
        Ok(OutcomeFrames::new().finish(members))
    }

    // The way through `decide`: the call read whole, evaluated once, its decision written. It ends at the first frame it cannot read.
    fn decision(&self, call: &Frames) -> Result<Frames, FrameError> {
        let shape = |place, expected| FrameError::new(0, FrameFault::shape(place, expected));
        let mut frames = CallFrames::new(call)?;
        let mut directory = frames.directory(&["args", "request", "slice"])?;

        // A request's arguments follow the corpus's step of its name, and hold no member the request does not read. The request reads them itself, as it does for a host that hands it no frames.
        let args = directory.remove("args");
        let name = directory.get("request").and_then(Json::as_str);
        let name = name.ok_or(shape("request", "a request by its name"))?;
        let (args, given) = frames.arguments(args)?;
        let request = Request::decode(self.replica.registry(), name, &args, given);
        let request = request.map_err(|fault| FrameError::new(0, fault))?;

        let loaded = frames.slice(directory.get("slice"))?;
        frames.finish()?;

        let decision = self.replica.decide(&Call::new(request), loaded);

        let mut outcome = OutcomeFrames::new();
        let members = match decision {
            // The instance and an answer are each a frame of their own, named only where the decision holds one.
            Decision::Decided(decided) => {
                let writes = outcome.writes(decided.writes());
                let next = outcome.next(decided.next());
                let members = ObjectBuilder::new()
                    .str("outcome", "decided")
                    .json("writes", writes)
                    .json("next", next);

                // What the writes move in the active replica is a frame too, named only where they move anything a view shows.
                let members = match decided.change() {
                    Some(change) => members.json("change", outcome.canonical(change.canonical())),
                    None => members,
                };

                let members = match decided.instance() {
                    Some(instance) => {
                        members.json("instance", outcome.canonical(instance.canonical()))
                    }
                    None => members,
                };
                let members = match decided.answer() {
                    Some(answer) => members.json("answer", outcome.canonical(answer.canonical())),
                    None => members,
                };

                // What the host tells whoever observes the engine, each event a frame, named only where the decision emits one.
                let events: Vec<Json> = decided
                    .events()
                    .iter()
                    .map(|event| outcome.canonical(event.canonical()))
                    .collect();
                let members = match events.as_slice() {
                    [] => members,
                    [_, ..] => members.json("events", Json::Array(events.into())),
                };

                // What the host reports of the decision, each word a frame, named the same way.
                let telemetry = decided.telemetry().iter();
                let telemetry: Vec<Json> =
                    telemetry.map(|word| outcome.canonical(word.canonical())).collect();
                match telemetry.as_slice() {
                    [] => members,
                    [_, ..] => members.json("telemetry", Json::Array(telemetry.into())),
                }
            }
            // The slice a `Lacks` gives back is dropped: its host keeps the frames it was read from.
            Decision::Lacks(lacks, _) => outcome.lacks(&lacks),
            Decision::Refused(refusal) => OutcomeFrames::refused(&refusal),
            Decision::Forgets(unread) => outcome.forgets(&unread),
            Decision::Corrupt(error) => {
                ObjectBuilder::new().str("outcome", "corrupt").str("table", error.table().name())
            }
        };
        Ok(outcome.finish(members))
    }

    // The way through `read`, as through `decide`. A reading writes nothing, so its outcome names no write.
    fn reading(&self, query: &Frames) -> Result<Frames, FrameError> {
        let shape = |place, expected| FrameError::new(0, FrameFault::shape(place, expected));
        let mut frames = CallFrames::new(query)?;
        let mut directory = frames.directory(&["args", "query", "slice"])?;

        // A query's arguments follow the corpus's step of its name, and hold no member the query does not read.
        let args = directory.remove("args");
        let name = directory.get("query").and_then(Json::as_str);
        let name = name.ok_or(shape("query", "a query by its name"))?;
        let (args, act) = match args {
            Some(Json::Object(args)) => {
                let mut members: BTreeMap<Box<str>, Json> =
                    args.into_members().into_iter().collect();
                let act = members.remove("act");
                (
                    Some(Json::Object(Object::new(members.into_iter().collect()))),
                    act,
                )
            }
            args => (args, None),
        };
        let (args, given) = frames.arguments(args)?;
        let asked = Query::decode(self.replica.registry(), name, &args, given);
        let asked = asked.map_err(|fault| FrameError::new(0, fault))?;

        // The act a query reads through is a commit of its gestures so far, with what its host gave it: its own instance, moment, id and bytes among its own members.
        let act = match act {
            Some(act) => {
                let (args, mut given) = frames.arguments(Some(act))?;
                let act = CommitAct::decode(self.replica.registry(), &args, &mut given);
                let act = act.and_then(|act| given.finish().map(|()| act));
                Some(act.map_err(|fault| FrameError::new(0, fault))?)
            }
            None => None,
        };

        let loaded = frames.slice(directory.get("slice"))?;
        frames.finish()?;

        let reading = match &act {
            Some(act) => self.replica.read_through(act, &asked, &loaded),
            None => self.replica.read(&asked, &loaded),
        };

        let mut outcome = OutcomeFrames::new();
        let members = match reading {
            // An answer is a frame of its own, canonical JSON, which a host parses where it wants an object.
            Reading::Answered(answer) => {
                let answer = outcome.canonical(answer.canonical());
                ObjectBuilder::new().str("outcome", "answered").json("answer", answer)
            }
            Reading::Lacks(lacks) => outcome.lacks(&lacks),
            Reading::Refused(refusal) => OutcomeFrames::refused(&refusal),
            // The local refusal of a segment of the act it read through, a frame as an answer is.
            Reading::ActRefused(refusal) => {
                let refused = outcome.canonical(refusal.canonical());
                ObjectBuilder::new().str("outcome", "actRefused").json("answer", refused)
            }
            Reading::Forgets(unread) => outcome.forgets(&unread),
            Reading::Corrupt(error) => {
                ObjectBuilder::new().str("outcome", "corrupt").str("table", error.table().name())
            }
        };
        Ok(outcome.finish(members))
    }
}

// A call's frames while the door reads them: each frame after frame 0 is given out once, to the member of frame 0 that names it.
struct CallFrames<'f> {
    frames: Vec<&'f [u8]>,
    named: Vec<bool>,
}

impl<'f> CallFrames<'f> {
    fn new(call: &'f Frames) -> Result<Self, FrameError> {
        let frames = call.frames()?;

        // Frame 0 is named by standing first, so a member that names it names it twice.
        let named = (0..frames.len()).map(|index| index == 0).collect();
        Ok(Self { frames, named })
    }

    // Frame 0: the members its call reads, and no other. They are owned, so that the door takes each out once and copies none: a call's arguments may hold all a person pasted.
    fn directory(&self, members: &[&str]) -> Result<BTreeMap<Box<str>, Json>, FrameError> {
        let first = self.frames.first().ok_or(FrameError::new(0, FrameFault::Missing))?;
        let directory = Json::parse(first);
        let directory =
            directory.map_err(|error| FrameError::new(0, FrameFault::NotJson(error)))?;

        let no_directory = FrameFault::shape("frame 0", "an object of the members its call reads");
        let Json::Object(directory) = directory else {
            return Err(FrameError::new(0, no_directory));
        };
        if !directory.holds_only(members) {
            return Err(FrameError::new(0, no_directory));
        }

        Ok(directory.into_members().into_iter().collect())
    }

    // An object that holds no member but these. The door is as strict as the wire: a member it does not read is a mistake, never passed over.
    fn object<'j>(
        frame: usize,
        place: &'static str,
        value: Option<&'j Json>,
        names: &[&str],
    ) -> Result<&'j Object, FrameError> {
        let object = value.and_then(Json::as_object).filter(|object| object.holds_only(names));

        let expected = "an object of the members the door reads there";
        object.ok_or(FrameError::new(frame, FrameFault::shape(place, expected)))
    }

    // The frame a member names by its index, and that index. A frame is given out once.
    fn take(
        &mut self,
        place: &'static str,
        index: Option<&Json>,
    ) -> Result<(usize, &'f [u8]), FrameError> {
        let index = index.and_then(Json::as_number).and_then(Number::safe_count);
        let index = index.and_then(|index| usize::try_from(index).ok());
        let index = index.ok_or(FrameError::new(
            0,
            FrameFault::shape(place, "a frame's index"),
        ))?;

        let missing = FrameError::new(index, FrameFault::Missing);
        let (Some(frame), Some(named)) = (self.frames.get(index), self.named.get_mut(index)) else {
            return Err(missing);
        };
        if mem::replace(named, true) {
            return Err(FrameError::new(index, FrameFault::NamedTwice));
        }

        Ok((index, frame))
    }

    // A call's arguments as its request or its query reads them, and what its host gave beside them. The host's members ride among the arguments, the instance as a frame: they are taken out here, so that the arguments left are those of the corpus's step.
    fn arguments(&mut self, args: Option<Json>) -> Result<(Json, Given), FrameError> {
        // Arguments that are no object hold nothing of the host's, and their reader faults them at its own place.
        let mut members: BTreeMap<Box<str>, Json> = match args {
            Some(Json::Object(args)) => args.into_members().into_iter().collect(),
            Some(args) => return Ok((args, Given::new(None, None, None, None))),
            None => return Ok((Json::Null, Given::new(None, None, None, None))),
        };

        let instance = match members.remove("instance") {
            Some(index) => Some(self.instance(Some(&index))?),
            None => None,
        };
        let moment = match members.remove("moment") {
            Some(moment) => {
                let clocks = ["boot", "mono", "wall"];
                let read = moment.as_object().filter(|read| read.holds_only(&clocks));
                let read = read.and_then(|_| ClockReading::parse(&moment));
                let no_moment = FrameFault::shape("args.moment", "the clocks' reading");
                Some(read.ok_or(FrameError::new(0, no_moment))?)
            }
            None => None,
        };

        let gesture_ids = match members.remove("gestureIds") {
            Some(minted) => {
                let ids = minted.as_array().map(|ids| ids.iter().map(Json::as_str));
                let ids = ids.and_then(|ids| ids.collect::<Option<Vec<&str>>>());
                let no_ids = FrameFault::shape("args.gestureIds", "a list of gesture ids");
                let ids = ids.ok_or(FrameError::new(0, no_ids))?;
                Some(ids.into_iter().map(GestureId::new).collect())
            }
            None => None,
        };

        // Random bytes are no JSON: they ride as a frame, as the instance does.
        let draws = match members.remove("draws") {
            Some(index) => {
                let (_, drawn) = self.take("args.draws", Some(&index))?;
                Some(drawn.to_vec())
            }
            None => None,
        };

        // The body of a server's answer rides as the bytes that came, whatever they are: whether they are JSON at all is for the request to say.
        let body = match members.remove("body") {
            Some(index) => {
                let (_, body) = self.take("args.body", Some(&index))?;
                Some(body.to_vec())
            }
            None => None,
        };

        // What a host minted for the lifecycle rides as texts, each list in the order its ids may be taken: they are ids and nothing of a person's. A replica id and an actor are read in their form, and an actor that is the server's is none an engine bears. A fork guard is any text, as a gesture id is.
        let replica_ids = match members.remove("ids") {
            Some(minted) => {
                let replica = |id: &Json| id.as_str().and_then(|id| ReplicaId::new(id).ok());
                let ids = minted.as_array().map(|ids| ids.iter().map(replica));
                let ids = ids.and_then(|ids| ids.collect::<Option<Vec<ReplicaId>>>());
                let no_ids = FrameFault::shape("args.ids", "a list of replica ids");
                Some(ids.ok_or(FrameError::new(0, no_ids))?)
            }
            None => None,
        };
        let actors = match members.remove("actors") {
            Some(minted) => {
                let actor = |actor: &Json| {
                    let actor = actor.as_str().and_then(|actor| Actor::new(actor).ok());
                    actor.and_then(EngineActor::new)
                };
                let actors = minted.as_array().map(|actors| actors.iter().map(actor));
                let actors = actors.and_then(|actors| actors.collect::<Option<Vec<EngineActor>>>());
                let no_actors =
                    FrameFault::shape("args.actors", "a list of actors, none the server's");
                Some(actors.ok_or(FrameError::new(0, no_actors))?)
            }
            None => None,
        };
        let fork_guards = match members.remove("forkGuards") {
            Some(minted) => {
                let guard = |guard: &Json| guard.as_str().map(ForkGuard::new);
                let guards = minted.as_array().map(|guards| guards.iter().map(guard));
                let guards = guards.and_then(|guards| guards.collect::<Option<Vec<ForkGuard>>>());
                let no_guards = FrameFault::shape("args.forkGuards", "a list of fork guards");
                Some(guards.ok_or(FrameError::new(0, no_guards))?)
            }
            None => None,
        };

        // The key an engine start stopped at rides as the frame it was answered in, which its host hands back unread.
        let keyed_through = match members.remove("keyedThrough") {
            Some(index) => {
                let (frame, key) = self.take("args.keyedThrough", Some(&index))?;
                let key = Key::read(key);
                Some(key.map_err(|error| FrameError::new(frame, FrameFault::Key(error)))?)
            }
            None => None,
        };

        // What the products answered holds a person's rows, so it rides as a frame.
        let hook_answers = match members.remove("hookAnswers") {
            Some(index) => {
                let (frame, answers) = self.take("args.hookAnswers", Some(&index))?;
                let answers = Json::parse(answers)
                    .map_err(|error| FrameError::new(frame, FrameFault::NotJson(error)))?;
                let no_answers =
                    FrameFault::shape("hookAnswers", "answers by their hook and their product");
                let answers = HookAnswers::decode(&answers);
                Some(answers.ok_or(FrameError::new(frame, no_answers))?)
            }
            None => None,
        };

        let given = Given::new(instance, moment, gesture_ids, draws)
            .with_body(body)
            .with_minted(replica_ids, actors, fork_guards)
            .with_keyed_through(keyed_through)
            .with_hook_answers(hook_answers);
        Ok((Json::Object(Object::new(members)), given))
    }

    // The instance, from the frame the door last answered it in, which its host hands back unread. A frame that holds no instance of this build is at fault, and is never read as a new instance.
    fn instance(&mut self, index: Option<&Json>) -> Result<Instance, FrameError> {
        let (frame, bytes) = self.take("args.instance", index)?;
        let instance = Json::parse(bytes);
        let instance =
            instance.map_err(|error| FrameError::new(frame, FrameFault::NotJson(error)))?;

        let no_instance = FrameFault::shape("instance", "an instance as the door answered it");
        let instance = Instance::decode(&instance);
        instance.ok_or(FrameError::new(frame, no_instance))
    }

    // A selection from the frame a `Lacks` gave it as. No host reads that frame, and the door reads only what `OutcomeFrames::selection` writes.
    fn selection(&mut self, index: Option<&Json>) -> Result<Selection, FrameError> {
        let (frame, bytes) = self.take("slice.selection", index)?;
        let shape = |place, expected| FrameError::new(frame, FrameFault::shape(place, expected));
        let written = Json::parse(bytes);
        let written =
            written.map_err(|error| FrameError::new(frame, FrameFault::NotJson(error)))?;

        // A text part is a string, and a number part its digits under `number`: a JSON number holds no more than 53 bits.
        let part = |part: &Json| -> Option<KeyPart<'static>> {
            match part {
                Json::String(text) => Some(KeyPart::Text(text.to_string().into())),
                Json::Object(number) => {
                    let [(name, digits)] = number.members() else {
                        return None;
                    };
                    let digits = digits.as_str().filter(|_| &**name == "number")?;
                    let number =
                        digits.parse::<u64>().ok().filter(|number| number.to_string() == digits);
                    number.map(KeyPart::Number)
                }
                Json::Null | Json::Bool(_) | Json::Number(_) | Json::Array(_) => None,
            }
        };
        let parts = |place: &'static str, parts: Option<&Json>| {
            let parts = parts.and_then(Json::as_array);
            let parts = parts.and_then(|parts| parts.iter().map(part).collect::<Option<Vec<_>>>());
            parts.ok_or(shape(place, "a list of a key's parts"))
        };
        let table = |table: Option<&Json>| {
            let table = table.and_then(Json::as_str).and_then(Table::named);
            table.ok_or(shape("table", "a table's name"))
        };

        let by = written.get("by").and_then(Json::as_str);
        if by == Some("keys") {
            Self::object(frame, "a selection", Some(&written), &["by", "keys"])?;
            let keys = written.get("keys").and_then(Json::as_array);

            let mut named = BTreeSet::new();
            for key in keys.ok_or(shape("keys", "a list"))? {
                Self::object(frame, "keys", Some(key), &["parts", "table"])?;
                let key = Key::new(
                    table(key.get("table"))?,
                    &parts("keys.parts", key.get("parts"))?,
                );

                // The frame is one this library wrote: its keys stand in their order, each once.
                if named.last().is_some_and(|last| *last >= key) {
                    return Err(shape("keys", "a set of keys in their order"));
                }
                named.insert(key);
            }

            return Ok(Selection::new(KeySet::keys(named)));
        }

        let members = [
            "after",
            "by",
            "direction",
            "limit",
            "table",
            "through",
            "within",
        ];
        Self::object(frame, "a selection", Some(&written), &members)?;
        let table = table(written.get("table"))?;
        let range = Range::new(&parts("within", written.get("within"))?);
        let range = match written.get("after") {
            Some(after) => range.with_after(&parts("after", Some(after))?),
            None => range,
        };
        let range = match written.get("through") {
            Some(through) => range.with_through(&parts("through", Some(through))?),
            None => range,
        };
        let key_set = match by {
            Some("keyRange") => KeySet::KeyRange { table, range },
            Some("searchRange") => KeySet::SearchRange { table, range },
            Some(_) | None => return Err(shape("by", "keys, keyRange or searchRange")),
        };

        // A range that is walked has its direction and its limit, and one asked whole has neither.
        match (written.get("direction"), written.get("limit")) {
            (None, None) => Ok(Selection::new(key_set)),
            (Some(direction), Some(limit)) => {
                let direction = direction.as_str().and_then(Direction::named);
                let direction = direction.ok_or(shape("direction", "ascending or descending"))?;
                let limit = limit.as_number().and_then(Number::safe_count);
                let limit = limit.and_then(|limit| usize::try_from(limit).ok());
                let limit = limit.ok_or(shape("limit", "a whole number"))?;

                Ok(Selection::first(key_set, limit, direction))
            }
            (Some(_), None) | (None, Some(_)) => {
                Err(shape("limit", "there with a direction, or neither of them"))
            }
        }
    }

    // The key and the body of one record found, each from its frame, and the frame of its key. A body is not read here: the decision that first decodes it judges its bytes.
    fn body(&mut self, record: &Json) -> Result<(usize, Body), FrameError> {
        let (frame, key) = self.take("slice.found.key", record.get("key"))?;
        let key = Key::read(key);
        let key = key.map_err(|error| FrameError::new(frame, FrameFault::Key(error)))?;
        let (_, body) = self.take("slice.found.body", record.get("body"))?;

        Ok((frame, Body::stored(key, body)))
    }

    // The slice a call carries: each answered selection by its frame, with the key and the body of every record its walk met, each a frame, and under a range of search keys the search key it met the record at.
    fn slice(&mut self, answers: Option<&Json>) -> Result<Slice, FrameError> {
        let shape = |place, expected| FrameError::new(0, FrameFault::shape(place, expected));
        let answers = answers.and_then(Json::as_array);

        let mut answered = Vec::new();
        for answer in answers.ok_or(shape("slice", "a list"))? {
            Self::object(0, "slice", Some(answer), &["found", "selection"])?;
            let selection = self.selection(answer.get("selection"))?;
            let found = answer.get("found").and_then(Json::as_array);
            let found = found.ok_or(shape("slice.found", "a list"))?;

            // The frame of the key each record was met at: its own, or under a range of search keys its search key's.
            let mut met_at = Vec::new();
            let answer = match selection.key_set() {
                KeySet::Keys(_) | KeySet::KeyRange { .. } => {
                    let mut bodies = Vec::new();
                    for record in found {
                        Self::object(0, "slice.found", Some(record), &["body", "key"])?;
                        let (frame, body) = self.body(record)?;

                        met_at.push(frame);
                        bodies.push(body);
                    }

                    Answered::new(selection, bodies)
                }
                KeySet::SearchRange { .. } => {
                    let mut met = Vec::new();
                    for record in found {
                        let members = ["body", "key", "searchKey"];
                        Self::object(0, "slice.found", Some(record), &members)?;
                        let (_, body) = self.body(record)?;
                        let (frame, search_key) =
                            self.take("slice.found.searchKey", record.get("searchKey"))?;
                        let search_key = SearchKey::read(body.key().table(), search_key);
                        let search_key = search_key
                            .map_err(|error| FrameError::new(frame, FrameFault::Key(error)))?;

                        met_at.push(frame);
                        met.push(Met::new(search_key, body));
                    }

                    Answered::met(selection, met)
                }
            };

            // A record its selection could not have found is the fault of the frame that holds the key it was met at.
            let answer = answer.map_err(|error| {
                let frame = met_at.get(error.position()).copied().unwrap_or_default();
                FrameError::new(frame, FrameFault::Stray)
            })?;
            answered.push(answer);
        }

        Ok(Slice::new(answered))
    }

    // Every frame was named: one that nothing names is a host's mistake, and the door passes over none.
    fn finish(self) -> Result<(), FrameError> {
        match self.named.iter().position(|named| !named) {
            Some(unnamed) => Err(FrameError::new(unnamed, FrameFault::Unnamed)),
            None => Ok(()),
        }
    }
}

// An outcome's frames while the door writes them: each frame after frame 0 gets its index as it is added, and frame 0 is written last.
struct OutcomeFrames {
    named: Vec<Vec<u8>>,
}

impl OutcomeFrames {
    fn new() -> Self {
        Self { named: Vec::new() }
    }

    // A frame of its own, and the index frame 0 names it by.
    fn add(&mut self, frame: Vec<u8>) -> Json {
        self.named.push(frame);
        Json::Number(Number::count(self.named.len() as u64))
    }

    // Canonical JSON as a frame of its own, which a host parses where it wants what the frame says and hands back unread where it does not.
    fn canonical(&mut self, canonical: Canonical) -> Json {
        self.add(canonical.into_string().into_bytes())
    }

    // What the engine does now: each thing to send is a frame, in order, the fork guard to keep a copy of is its text, and the key an engine start goes on from is a frame. Those two are named only where there is one.
    fn next(&mut self, next: &Next) -> Json {
        let send: Vec<Json> =
            next.send().iter().map(|outbound| self.canonical(outbound.canonical())).collect();
        let members = ObjectBuilder::new().json("send", Json::Array(send.into()));
        let members = match next.keyed_through() {
            Some(key) => members.json("keyedThrough", self.add(key.bytes().to_vec())),
            None => members,
        };

        let members = match next.keep_guard() {
            Some(guard) => members.str("keepGuard", guard.as_str()),
            None => members,
        };

        // What the sender does next: the same call again, the hello or the push to ask for and from which instant, when the next pull is due, and that a live socket is kept, each named only where there is one.
        let members = match next.again() {
            true => members.bool("again", true),
            false => members,
        };
        let members = match next.ask() {
            Some(ServerAsk::Hello { at }) => members.count("helloAt", at),
            Some(ServerAsk::Push { at }) => members.count("pushAt", at),
            None => members,
        };
        let members = match next.pull() {
            Some(at) => members.count("pullAt", at),
            None => members,
        };
        match next.live() {
            true => members.bool("live", true).object(),
            false => members.object(),
        }
    }

    // A key set in a store's terms: the name of each table, and each key or bound as a frame, which a host hands to its store unread.
    fn key_set(&mut self, key_set: &KeySet) -> ObjectBuilder {
        match key_set {
            KeySet::Keys(keys) => {
                let mut named = Vec::new();
                for key in keys {
                    let frame = self.add(key.bytes().to_vec());
                    let key =
                        ObjectBuilder::new().json("key", frame).str("table", key.table().name());
                    named.push(key.object());
                }

                ObjectBuilder::new().str("by", "keys").json("keys", Json::Array(named.into()))
            }
            KeySet::KeyRange { table, range } => {
                let lower = self.add(range.lower(*table));
                let upper = self.add(range.upper(*table));
                let bounds = ObjectBuilder::new().json("lower", lower).json("upper", upper);
                bounds.str("by", "keyRange").str("table", table.name())
            }
            KeySet::SearchRange { table, range } => {
                let lower = self.add(range.lower(*table));
                let upper = self.add(range.upper(*table));
                let bounds = ObjectBuilder::new().json("lower", lower).json("upper", upper);
                bounds.str("by", "searchRange").str("table", table.name())
            }
        }
    }

    // A selection as a frame only this library reads: its key set by its parts, as `CallFrames::selection` reads it back.
    fn selection(selection: &Selection) -> Vec<u8> {
        let part = |part: &KeyPart<'_>| match part {
            KeyPart::Number(number) => {
                ObjectBuilder::new().str("number", &number.to_string()).object()
            }
            KeyPart::Text(text) => Json::String(text.as_ref().into()),
        };
        let parts = |parts: &[KeyPart<'_>]| Json::Array(parts.iter().map(part).collect());

        let by = match selection.key_set() {
            KeySet::Keys(_) => "keys",
            KeySet::KeyRange { .. } => "keyRange",
            KeySet::SearchRange { .. } => "searchRange",
        };
        let written = match selection.key_set() {
            KeySet::Keys(keys) => {
                let keys = keys.iter().map(|key| {
                    let parts = parts(&key.parts());
                    ObjectBuilder::new()
                        .json("parts", parts)
                        .str("table", key.table().name())
                        .object()
                });
                ObjectBuilder::new().json("keys", Json::Array(keys.collect()))
            }
            KeySet::KeyRange { table, range } | KeySet::SearchRange { table, range } => {
                let written = ObjectBuilder::new().str("table", table.name());
                let written = written.json("within", parts(&range.within()));
                let written = match range.after() {
                    Some(after) => written.json("after", parts(&after)),
                    None => written,
                };
                let written = match range.through() {
                    Some(through) => written.json("through", parts(&through)),
                    None => written,
                };

                // A range that is walked has its direction and its limit, and one asked whole has neither.
                match selection.limit() {
                    Some(limit) => {
                        let direction = selection.direction().name();
                        written.str("direction", direction).count("limit", limit as u64)
                    }
                    None => written,
                }
            }
        };

        Canonical::new(&written.str("by", by).object()).into_string().into_bytes()
    }

    // The outcome of an evaluation that lacks: the rows a store loads for it, and what its host makes for it, the ids by their kinds and how many random bytes, and the hook it asks with the rows it asks about in a frame of their own, each named only where it lacks them.
    fn lacks(&mut self, lacks: &Lacks) -> ObjectBuilder {
        let rows = self.rows(lacks.rows());
        let mut members = ObjectBuilder::new().str("outcome", "lacks").json("rows", rows);
        if let Some(question) = lacks.question() {
            let asked = self.canonical(question.canonical());
            let question = ObjectBuilder::new().str("hook", question.hook().name());
            members = members.json("question", question.json("asked", asked).object());
        }

        if !lacks.ids().is_empty() {
            let ids = lacks.ids().iter().map(|kind| Json::String(kind.name().into()));
            members = members.json("ids", Json::Array(ids.collect()));
        }
        if lacks.draws() > 0 {
            let draws = u64::try_from(lacks.draws()).unwrap_or(u64::MAX);
            members = members.count("draws", draws);
        }
        if lacks.is_of_the_act() {
            members = members.bool("act", true);
        }

        members
    }

    // The outcome of a call that met a scope no reading reads: the arguments of the request that forgets it, which its host hands back as they are.
    fn forgets(&mut self, unread: &UnreadScopes) -> ObjectBuilder {
        let args = self.canonical(unread.canonical());
        ObjectBuilder::new().str("outcome", "forgets").json("args", args)
    }

    // The outcome of a refusal: its code, and of a malformed gesture why, by a word of a closed list, and the change it stands at where it stands at one. Nothing of what was typed.
    fn refused(refusal: &Refusal) -> ObjectBuilder {
        let members = ObjectBuilder::new().str("outcome", "refused").str("code", refusal.code());
        let malformed = match refusal {
            Refusal::Malformed(malformed) => malformed,
            Refusal::StoreNotEmpty { .. }
            | Refusal::NotWritable
            | Refusal::ReplicaChanged
            | Refusal::SignedIn
            | Refusal::SignedOut
            | Refusal::SignOutOpen
            | Refusal::SignOutEnded
            | Refusal::NotDormant
            | Refusal::DeviceRowsDiffer
            | Refusal::Misanswered(_)
            | Refusal::UnreadAnswer => return members,
        };

        let members = members.str("reason", malformed.reason().name());
        let members = match malformed.change() {
            Some(change) => members.count("change", change as u64),
            None => members,
        };
        match malformed.segment() {
            Some(segment) => members.count("segment", segment as u64),
            None => members,
        }
    }

    // What an evaluation lacks, each selection twice: in a store's terms, and as the frame that comes back with what the store found for it.
    fn rows(&mut self, rows: &[Selection]) -> Json {
        let mut written = Vec::new();
        for selection in rows {
            let frame = self.add(Self::selection(selection));
            let row = self.key_set(selection.key_set()).json("selection", frame);

            // Only a range is walked: one way, and no further than its limit where it has one.
            let row = match selection.key_set() {
                KeySet::Keys(_) => row,
                KeySet::KeyRange { .. } | KeySet::SearchRange { .. } => {
                    let row = row.str("direction", selection.direction().name());
                    match selection.limit() {
                        Some(limit) => row.count("limit", limit as u64),
                        None => row,
                    }
                }
            };

            written.push(row.object());
        }

        Json::Array(written.into())
    }

    // A decision's writes in their order. A put is its key, its body and each of its search keys, a frame each; a delete is a key set.
    fn writes(&mut self, writes: &[StoreWrite]) -> Json {
        let mut written = Vec::new();
        for write in writes {
            let write = match write {
                StoreWrite::Put(record) => {
                    let table = record.body().key().table();
                    let key = self.add(record.body().key().bytes().to_vec());
                    let body = self.add(record.body().bytes().to_vec());
                    let mut search_keys = Vec::new();
                    for search_key in record.search_keys() {
                        search_keys.push(self.add(search_key.bytes(table)));
                    }

                    let put = ObjectBuilder::new().json("key", key).json("body", body);
                    let put = put.json("searchKeys", Json::Array(search_keys.into()));
                    put.str("table", table.name()).str("write", "put")
                }
                StoreWrite::Delete(key_set) => self.key_set(key_set).str("write", "delete"),
            };

            written.push(write.object());
        }

        Json::Array(written.into())
    }

    // The outcome's frames: frame 0 as canonical JSON, then every frame it names, in the order they were added.
    fn finish(self, members: ObjectBuilder) -> Frames {
        let directory = Canonical::new(&members.object()).into_string().into_bytes();
        let frames: Vec<Vec<u8>> = iter::once(directory).chain(self.named).collect();

        Frames::new(&frames)
    }

    // What the door answers frames it cannot read: the frame at fault and the fault's word, and nothing of what the frame held.
    fn unreadable(error: &FrameError) -> Frames {
        let fault = error.fault();
        let members = ObjectBuilder::new().str("outcome", "unreadable").str("fault", fault.code());
        let members = members.count("frame", error.frame() as u64);
        let members = match fault.place() {
            Some(place) => members.str("place", place),
            None => members,
        };

        Self::new().finish(members)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::GestureId;

    use super::*;

    fn probe_door() -> Door {
        let registry = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        Door::new(registry).unwrap()
    }

    // An outcome's frame 0 as text: what a host reads of it.
    fn said(outcome: &Frames) -> String {
        String::from_utf8(outcome.frames().unwrap()[0].to_vec()).unwrap()
    }

    // The example of the design's page on frames: a device of no replica, seeded into a store that holds nothing, in two calls.
    #[test]
    fn an_empty_device_is_seeded_into_an_empty_store_in_two_calls_each_held_to_the_byte() {
        let door = probe_door();

        let call: Vec<u8> = [
            &[0, 0, 0, 0, 0, 0, 0, 0x45][..],
            br#"{"args":{"device":{"replicas":[]}},"request":"seedDevice","slice":[]}"#,
        ]
        .concat();
        let lacks = door.decide(&Frames::packed(call));

        // It lacks the first record of each table: a row of frame 0 and three frames for each, the selection and its two bounds.
        let tables = [
            "DeviceMeta",
            "ReplicaMeta",
            "ConfirmedRow",
            "SpentId",
            "CursorRec",
            "KnownScope",
            "OutboxEntry",
            "Notice",
            "DeviceRow",
            "ReversibleAct",
            "InverseRequest",
            "CancellationReceipt",
        ];
        let rows = tables.iter().enumerate().map(|(row, table)| {
            let selection = 3 * row + 1;
            let lower = selection + 1;
            let upper = selection + 2;
            format!(
                r#"{{"by":"keyRange","direction":"ascending","limit":1,"lower":{lower},"selection":{selection},"table":"{table}","upper":{upper}}}"#
            )
        });
        let rows = rows.collect::<Vec<String>>().join(",");
        let selection =
            br#"{"by":"keyRange","direction":"ascending","limit":1,"table":"DeviceMeta","within":[]}"#;
        let lacked = lacks.frames().unwrap();
        assert_eq!(
            said(&lacks),
            format!(r#"{{"outcome":"lacks","rows":[{rows}]}}"#)
        );
        assert_eq!(lacked.len(), 37);
        assert_eq!(lacked[1..4], [&selection[..], &[0x01], &[0x01, 0xFF]]);
        assert_eq!(lacked[35..37], [&[0x0C][..], &[0x0C, 0xFF]]);

        // The store holds nothing, so each selection comes back as the frame it was given as, with nothing found.
        let answers: Vec<String> =
            (1..=12).map(|answer| format!(r#"{{"found":[],"selection":{answer}}}"#)).collect();
        let answers = answers.join(",");
        let again = format!(
            r#"{{"args":{{"device":{{"replicas":[]}}}},"request":"seedDevice","slice":[{answers}]}}"#
        );
        let selections = (0..12).map(|row| lacked[1 + 3 * row].to_vec());
        let again: Vec<Vec<u8>> = iter::once(again.into_bytes()).chain(selections).collect();
        let decided = door.decide(&Frames::new(&again));

        let written: Vec<u8> = [
            &[0, 0, 0, 0, 0, 0, 0, 0x79][..],
            br#"{"next":{"send":[]},"outcome":"decided","writes":[{"body":2,"key":1,"searchKeys":[],"table":"DeviceMeta","write":"put"}]}"#,
            &[0, 0, 0, 0, 0, 0, 0, 0x01, 0x01],
            &[0, 0, 0, 0, 0, 0, 0, 0x1A][..],
            br#"{"keyForm":2,"keyedFor":6}"#,
        ]
        .concat();
        assert_eq!(decided.bytes(), written);
    }

    // The design's second example: a tree opened in a store of no replica. The instance goes in as the frame it came out as, and comes out as a new one beside what the tab tells the others.
    #[test]
    fn a_tree_is_opened_with_the_instance_as_a_frame_each_way_and_the_post_as_another_held_to_the_byte()
     {
        let door = probe_door();
        let started = br#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#;

        let first = br#"{"args":{"instance":1,"scope":"tree/b_00000001"},"request":"subscribe","slice":[]}"#;
        let lacks = door.decide(&Frames::new(&[first.to_vec(), started.to_vec()]));

        let every_replica = br#"{"by":"keyRange","table":"ReplicaMeta","within":[]}"#;
        assert_eq!(
            lacks,
            Frames::new(&[
                br#"{"outcome":"lacks","rows":[{"by":"keyRange","direction":"ascending","lower":2,"selection":1,"table":"ReplicaMeta","upper":3}]}"#.to_vec(),
                every_replica.to_vec(),
                vec![0x02],
                vec![0x02, 0xFF],
            ])
        );

        let again = br#"{"args":{"instance":1,"scope":"tree/b_00000001"},"request":"subscribe","slice":[{"found":[],"selection":2}]}"#;
        let decided = door.decide(&Frames::new(&[
            again.to_vec(),
            started.to_vec(),
            every_replica.to_vec(),
        ]));

        assert_eq!(
            decided,
            Frames::new(&[
                br#"{"instance":2,"next":{"send":[1]},"outcome":"decided","writes":[]}"#.to_vec(),
                br#"{"scopes":["tree/b_00000001"],"type":"scopes"}"#.to_vec(),
                br#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[{"holders":1,"scope":"tree/b_00000001"}],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
                    .to_vec(),
            ])
        );
    }

    #[test]
    fn a_scope_nobody_opens_and_a_frame_that_holds_no_instance_are_faults_of_the_call_and_nothing_is_decided()
     {
        let door = probe_door();
        let started = br#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#;
        let subscribe = |args: &str, named: &[&[u8]]| {
            let call = format!(r#"{{"args":{args},"request":"subscribe","slice":[]}}"#);
            let named = named.iter().map(|frame| frame.to_vec());
            let frames: Vec<Vec<u8>> = iter::once(call.into_bytes()).chain(named).collect();
            said(&door.decide(&Frames::new(&frames)))
        };

        // A product's scope and a device's are no scope anybody opens, and neither is one that is no scope.
        for scope in ["self/probe", "device/probe", "somewhere"] {
            assert_eq!(
                subscribe(
                    &format!(r#"{{"instance":1,"scope":"{scope}"}}"#),
                    &[started]
                ),
                r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.scope"}"#
            );
        }

        // It takes its scope and nothing else.
        assert_eq!(
            subscribe(
                r#"{"instance":1,"live":true,"scope":"tree/b_00000001"}"#,
                &[started]
            ),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args"}"#
        );

        // The instance is a frame the door answered: one that is missing, no JSON, or anything but an instance of this build is at fault, and is never taken for a new one.
        assert_eq!(
            subscribe(r#"{"scope":"tree/b_00000001"}"#, &[]),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.instance"}"#
        );
        assert_eq!(
            subscribe(r#"{"instance":1,"scope":"tree/b_00000001"}"#, &[]),
            r#"{"fault":"missing","frame":1,"outcome":"unreadable"}"#
        );
        assert_eq!(
            subscribe(r#"{"instance":1,"scope":"tree/b_00000001"}"#, &[b""]),
            r#"{"fault":"json","frame":1,"outcome":"unreadable"}"#
        );
        let no_instances: [&[u8]; 6] = [
            b"{}",
            b"null",
            br#"{"open":{"held":[],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#,
            br#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#,
            br#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[]}}"#,
            br#"{"actor":"srv","open":{"held":[],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#,
        ];
        for no_instance in no_instances {
            assert_eq!(
                subscribe(
                    r#"{"instance":1,"scope":"tree/b_00000001"}"#,
                    &[no_instance]
                ),
                r#"{"fault":"shape","frame":1,"outcome":"unreadable","place":"instance"}"#
            );
        }

        // A request and a query that take no instance are handed none: the one they were handed is at fault, at its own place. The set's query takes nothing else.
        let seeded = br#"{"args":{"device":{"replicas":[]},"instance":1},"request":"seedDevice","slice":[]}"#;
        assert_eq!(
            said(&door.decide(&Frames::new(&[seeded.to_vec(), started.to_vec()]))),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.instance"}"#
        );
        let asked = |query: &str, args: &str| {
            let query = format!(r#"{{"args":{args},"query":"{query}","slice":[]}}"#);
            said(&door.read(&Frames::new(&[query.into_bytes(), started.to_vec()])))
        };
        assert_eq!(
            asked("device", r#"{"instance":1}"#),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.instance"}"#
        );
        assert_eq!(
            asked(
                "view",
                r#"{"instance":1,"scope":"self/probe","withHeld":true}"#
            ),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.instance"}"#
        );
        assert_eq!(
            asked("subscriptions", r#"{"instance":1,"opened":[]}"#),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args"}"#
        );
        assert_eq!(
            asked("subscriptions", "{}"),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.instance"}"#
        );
    }

    // An engine's first call, in a store that holds nothing, on a phone whose copy of the guard is missing: the rows, then the ids by their kinds, then the first instance as a frame, with the guard to keep a copy of.
    #[test]
    fn an_engine_starts_in_three_calls_and_is_answered_the_first_instance_each_held_to_the_byte() {
        let door = probe_door();

        let first =
            br#"{"args":{"backupGuard":null,"present":true},"request":"engineStart","slice":[]}"#;
        let lacks_rows = door.decide(&Frames::new(&[first.to_vec()]));

        let every_replica = br#"{"by":"keyRange","table":"ReplicaMeta","within":[]}"#;
        let the_devices_record = br#"{"by":"keys","keys":[{"parts":[],"table":"DeviceMeta"}]}"#;
        assert_eq!(
            said(&lacks_rows),
            concat!(
                r#"{"outcome":"lacks","rows":["#,
                r#"{"by":"keyRange","direction":"ascending","lower":2,"selection":1,"table":"ReplicaMeta","upper":3},"#,
                r#"{"by":"keys","keys":[{"key":5,"table":"DeviceMeta"}],"selection":4}]}"#
            )
        );
        assert_eq!(
            lacks_rows.frames().unwrap()[1..],
            [
                &every_replica[..],
                &[0x02],
                &[0x02, 0xFF],
                &the_devices_record[..],
                &[0x01]
            ]
        );

        // The store holds neither. Every row is in, so the start names what it lacks of its host's minting, each by its kind.
        let second = concat!(
            r#"{"args":{"backupGuard":null,"present":true},"request":"engineStart","#,
            r#""slice":[{"found":[],"selection":1},{"found":[],"selection":2}]}"#
        );
        let answered = [every_replica.to_vec(), the_devices_record.to_vec()];
        let asked: Vec<Vec<u8>> =
            iter::once(second.as_bytes().to_vec()).chain(answered.clone()).collect();
        assert_eq!(
            said(&door.decide(&Frames::new(&asked))),
            r#"{"ids":["actor","replica","forkGuard"],"outcome":"lacks","rows":[]}"#
        );

        // The same call again with them, each list among the arguments as texts.
        let third = concat!(
            r#"{"args":{"actors":["r_cccccccccccc"],"backupGuard":null,"#,
            r#""forkGuards":["fg_000000000000000000000000000000f1"],"#,
            r#""ids":["rp_000000000000000000000000000000c1"],"present":true},"request":"engineStart","#,
            r#""slice":[{"found":[],"selection":1},{"found":[],"selection":2}]}"#
        );
        let asked: Vec<Vec<u8>> = iter::once(third.as_bytes().to_vec()).chain(answered).collect();
        let decided = door.decide(&Frames::new(&asked));

        let started = decided.frames().unwrap();
        let texts: Vec<&str> =
            [0, 2, 4, 5, 6].map(|frame| str::from_utf8(started[frame]).unwrap()).to_vec();
        assert_eq!(
            texts,
            [
                concat!(
                    r#"{"answer":6,"instance":5,"next":{"keepGuard":"fg_000000000000000000000000000000f1","send":[]},"#,
                    r#""outcome":"decided","writes":["#,
                    r#"{"body":2,"key":1,"searchKeys":[],"table":"DeviceMeta","write":"put"},"#,
                    r#"{"body":4,"key":3,"searchKeys":[],"table":"ReplicaMeta","write":"put"}]}"#
                ),
                r#"{"forkGuard":"fg_000000000000000000000000000000f1","keyForm":2,"keyedFor":6}"#,
                concat!(
                    r#"{"ackThrough":0,"admittedHigh":"0:0:","authPaused":false,"hlc":{"counter":0,"ms":0},"hlcHigh":"0:0:","#,
                    r#""nextN":1,"offsetSamples":[],"replica":"rp_000000000000000000000000000000c1","serverEpoch":null,"#,
                    r#""serverOffsetMs":0,"state":"anon"}"#
                ),
                r#"{"actor":"r_cccccccccccc","open":{"held":[],"peers":[]},"presence":{"present":true},"puller":{"asleep":false,"awaiting":[],"every":true,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":[]},"sender":{"awaitsHello":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#,
                r#"{"actor":"r_cccccccccccc","reidentified":false}"#,
            ]
        );
        // Each record's key is a frame of its own: the store's one record under its table alone, and the replica's under the handle its id gives it.
        let the_first_replicas_key = [
            &[0x02, 0x02][..],
            b"rp_000000000000000000000000000000c1",
            &[0x00],
        ]
        .concat();
        assert_eq!(started[1], [0x01]);
        assert_eq!(started[3], the_first_replicas_key);
        assert_eq!(started.len(), 7);
    }

    #[test]
    fn a_start_reads_no_instance_and_no_clock_and_takes_no_actor_that_is_the_servers() {
        let door = probe_door();
        let started = br#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#;
        let start = |args: &str| {
            let call = format!(r#"{{"args":{args},"request":"engineStart","slice":[]}}"#);
            said(&door.decide(&Frames::new(&[call.into_bytes(), started.to_vec()])))
        };
        let faulted = |place: &str| {
            format!(r#"{{"fault":"shape","frame":0,"outcome":"unreadable","place":"{place}"}}"#)
        };

        // Its own arguments: whether anybody is present, always, and the host's copy of the guard as a text, as null or not at all.
        assert_eq!(start("{}"), faulted("args.present"));
        assert_eq!(start(r#"{"present":"yes"}"#), faulted("args.present"));
        assert_eq!(
            start(r#"{"present":true,"backupGuard":7}"#),
            faulted("args.backupGuard")
        );
        assert_eq!(
            start(r#"{"present":true,"deviceNow":4000}"#),
            faulted("args")
        );

        // What its host mints: an actor the server's is none of, one actor and one guard at most, and ids that are a replica's.
        assert_eq!(
            start(r#"{"present":true,"actors":["srv"]}"#),
            faulted("args.actors")
        );
        assert_eq!(
            start(r#"{"present":true,"actors":[""]}"#),
            faulted("args.actors")
        );
        assert_eq!(
            start(r#"{"present":true,"actors":["r_cccccccccccc","r_dddddddddddd"]}"#),
            faulted("args.actors")
        );
        assert_eq!(
            start(
                r#"{"present":true,"forkGuards":["fg_000000000000000000000000000000f1","fg_000000000000000000000000000000f2"]}"#
            ),
            faulted("args.forkGuards")
        );
        assert_eq!(
            start(r#"{"present":true,"forkGuards":[7]}"#),
            faulted("args.forkGuards")
        );
        assert_eq!(
            start(r#"{"present":true,"ids":["r_cccccccccccc"]}"#),
            faulted("args.ids")
        );

        // It is the engine's first call: it is handed no instance, and it reads no clock, no gesture id and no random byte.
        assert_eq!(
            start(r#"{"present":true,"instance":1}"#),
            faulted("args.instance")
        );
        assert_eq!(
            start(r#"{"present":true,"moment":{"boot":"first boot","mono":1000,"wall":5000}}"#),
            faulted("args.moment")
        );
        assert_eq!(
            start(r#"{"present":true,"gestureIds":[]}"#),
            faulted("args.gestureIds")
        );

        // And a request that makes no replica and starts no instance is handed none of what a start takes.
        let subscribe = |given: &str| {
            let call = format!(
                r#"{{"args":{{"instance":1,"scope":"tree/b_00000001"{given}}},"request":"subscribe","slice":[]}}"#
            );
            said(&door.decide(&Frames::new(&[call.into_bytes(), started.to_vec()])))
        };
        assert_eq!(subscribe(r#","ids":[]"#), faulted("args.ids"));
        assert_eq!(
            subscribe(r#","actors":["r_cccccccccccc"]"#),
            faulted("args.actors")
        );
        assert_eq!(subscribe(r#","forkGuards":[]"#), faulted("args.forkGuards"));
    }

    // No vector asks for a head. Its arguments are held here, each with one wrong form since their own forms are held where each is read, and its round trip in a store of no replica; a head answered over a device, with the proof's host of bytes.
    #[test]
    fn a_head_takes_the_binding_as_it_was_answered_and_in_a_store_of_no_replica_no_write_passes_the_gate()
     {
        let door = probe_door();
        let started = br#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#;
        let asked = |query: &str, args: &str| {
            let query = format!(r#"{{"args":{args},"query":"{query}","slice":[]}}"#);
            said(&door.read(&Frames::new(&[query.into_bytes(), started.to_vec()])))
        };
        let faulted = |place: &str| {
            format!(r#"{{"fault":"shape","frame":0,"outcome":"unreadable","place":"{place}"}}"#)
        };

        // A binding is read from the store alone, and a head stamps with the instance's actor.
        let moment = r#""moment":{"boot":"first boot","mono":1000,"wall":5000}"#;
        assert_eq!(
            asked("binding", r#"{"instance":1}"#),
            faulted("args.instance")
        );
        assert_eq!(
            asked("head", &format!(r#"{{"binding":null,{moment}}}"#)),
            faulted("args.instance")
        );

        // The clocks are the host's to give, as the instance is: a query that reads none is handed none, and one that is no reading is read by no query.
        let unread = said(&door.read(&Frames::new(&[
            format!(r#"{{"args":{{{moment}}},"query":"binding","slice":[]}}"#).into_bytes(),
        ])));
        assert_eq!(unread, faulted("args.moment"));
        let no_reading = said(&door.read(&Frames::new(&[
            br#"{"args":{"moment":5000},"query":"binding","slice":[]}"#.to_vec(),
        ])));
        assert_eq!(no_reading, faulted("args.moment"));

        // The gesture ids are the host's too, and no query names a gesture: handed even none of them, it has been handed what it does not read.
        let names_no_gesture = said(&door.read(&Frames::new(&[
            br#"{"args":{"gestureIds":[]},"query":"binding","slice":[]}"#.to_vec(),
        ])));
        assert_eq!(names_no_gesture, faulted("args.gestureIds"));

        // Its arguments are the binding as it was answered and the clocks read once: each said, each whole, and nothing besides.
        let head = |args: &str| asked("head", &format!(r#"{{"instance":1,{args}}}"#));
        assert_eq!(
            head(&format!(r#""binding":null,{moment},"now":5000"#)),
            faulted("args")
        );
        assert_eq!(head(moment), faulted("args.binding"));
        assert_eq!(
            head(&format!(r#""binding":{{"account":"John Doe"}},{moment}"#)),
            faulted("args.binding")
        );
        assert_eq!(head(r#""binding":null"#), faulted("args.moment"));
        assert_eq!(
            head(
                r#""binding":null,"moment":{"boot":"first boot","mono":1000,"now":5000,"wall":5000}"#
            ),
            faulted("args.moment")
        );

        // In a store of no replica no binding stands, and none is what is answered.
        let every_replica = br#"{"by":"keyRange","table":"ReplicaMeta","within":[]}"#;
        let no_binding = door.read(&Frames::new(&[
            br#"{"args":{},"query":"binding","slice":[{"found":[],"selection":1}]}"#.to_vec(),
            every_replica.to_vec(),
        ]));
        assert_eq!(
            no_binding,
            Frames::new(&[
                br#"{"answer":1,"outcome":"answered"}"#.to_vec(),
                b"null".to_vec()
            ])
        );

        // Handed back as it was answered, it is the binding a head is asked under. A head first asks every replica's meta, as each query of the active replica does.
        let whole = format!(r#"{{"instance":1,"binding":null,{moment}}}"#);
        let first = format!(r#"{{"args":{whole},"query":"head","slice":[]}}"#);
        let lacks = door.read(&Frames::new(&[first.into_bytes(), started.to_vec()]));
        assert_eq!(
            lacks,
            Frames::new(&[
                br#"{"outcome":"lacks","rows":[{"by":"keyRange","direction":"ascending","lower":2,"selection":1,"table":"ReplicaMeta","upper":3}]}"#.to_vec(),
                every_replica.to_vec(),
                vec![0x02],
                vec![0x02, 0xFF],
            ])
        );

        // And in that store no write passes the gate.
        let again =
            format!(r#"{{"args":{whole},"query":"head","slice":[{{"found":[],"selection":2}}]}}"#);
        let refused = door.read(&Frames::new(&[
            again.into_bytes(),
            started.to_vec(),
            every_replica.to_vec(),
        ]));
        assert_eq!(
            refused,
            Frames::new(&[br#"{"code":"not-writable","outcome":"refused"}"#.to_vec()])
        );
    }

    // The first thing a host asks, before it has a store to load from: the design's page on the door gives this answer.
    #[test]
    fn the_stores_a_host_makes_are_answered_before_any_call_and_held_to_the_byte() {
        let stores = Door::stores();

        let answered: Vec<u8> = [
            &[0, 0, 0, 0, 0, 0, 0, 0xD1][..],
            br#"{"layout":1,"outcome":"stores","tables":["DeviceMeta","ReplicaMeta","ConfirmedRow","SpentId","CursorRec","KnownScope","OutboxEntry","Notice","DeviceRow","ReversibleAct","InverseRequest","CancellationReceipt"]}"#,
        ]
        .concat();
        assert_eq!(stores.bytes(), answered);
    }

    // Frames carry bodies, so whatever prints them says how long each is and nothing it holds.
    #[test]
    fn frames_printed_say_their_sizes_and_nothing_they_hold() {
        let frames = Frames::new(&[b"{}".to_vec(), b"Dear diary".to_vec(), Vec::new()]);
        let cut = Frames::packed(b"Dear diary".to_vec());

        assert_eq!(format!("{frames:?}"), "Frames { frames: [2, 10, 0] }");
        assert_eq!(format!("{cut:?}"), "Frames { bytes: 10 }");
    }

    #[test]
    fn frames_come_back_as_they_were_packed_and_bytes_that_end_inside_one_are_no_frames() {
        let packed = Frames::new(&[b"first".to_vec(), Vec::new(), vec![0x00, 0xFF]]);
        let written: Vec<u8> = [
            &[0, 0, 0, 0, 0, 0, 0, 5, b'f', b'i', b'r', b's', b't'][..],
            &[0, 0, 0, 0, 0, 0, 0, 0],
            &[0, 0, 0, 0, 0, 0, 0, 2, 0x00, 0xFF],
        ]
        .concat();
        assert_eq!(packed.bytes(), written);
        assert_eq!(
            packed.frames().unwrap(),
            [&b"first"[..], &[], &[0x00, 0xFF]]
        );
        assert_eq!(Frames::new(&[]).frames().unwrap(), Vec::<&[u8]>::new());

        // The fault stands at the frame the bytes end in: inside its length, or before the bytes that length counts.
        let cut = |kept: usize| Frames::packed(written[..kept].to_vec());
        let longer_than_any_memory = Frames::packed([&[0xFF; 8][..], b"frame"].concat());
        assert_eq!(cut(7).frames(), Err(FrameError::new(0, FrameFault::Cut)));
        assert_eq!(cut(12).frames(), Err(FrameError::new(0, FrameFault::Cut)));
        assert_eq!(cut(13).frames().unwrap(), [b"first"]);
        assert_eq!(cut(20).frames(), Err(FrameError::new(1, FrameFault::Cut)));
        assert_eq!(cut(30).frames(), Err(FrameError::new(2, FrameFault::Cut)));
        assert_eq!(
            longer_than_any_memory.frames(),
            Err(FrameError::new(0, FrameFault::Cut))
        );
    }

    #[test]
    fn frames_that_are_no_call_are_answered_by_the_frame_and_the_word_of_its_fault() {
        let door = probe_door();
        let seed = |slice: &str, named: &[&[u8]]| {
            let call = format!(
                r#"{{"args":{{"device":{{"replicas":[]}}}},"request":"seedDevice","slice":{slice}}}"#
            );
            let named = named.iter().map(|frame| frame.to_vec());
            let frames: Vec<Vec<u8>> = iter::once(call.into_bytes()).chain(named).collect();
            said(&door.decide(&Frames::new(&frames)))
        };
        let first = |call: &str| said(&door.decide(&Frames::new(&[call.as_bytes().to_vec()])));
        let whole_table = br#"{"by":"keyRange","table":"DeviceMeta","within":[]}"#;

        // Frame 0 itself: not there, not JSON, or not the members the door reads.
        assert_eq!(
            said(&door.decide(&Frames::new(&[]))),
            r#"{"fault":"missing","frame":0,"outcome":"unreadable"}"#
        );
        assert_eq!(
            said(&door.decide(&Frames::packed(vec![0, 0, 0]))),
            r#"{"fault":"cut","frame":0,"outcome":"unreadable"}"#
        );
        assert_eq!(
            first("seed the device"),
            r#"{"fault":"json","frame":0,"outcome":"unreadable"}"#
        );
        assert_eq!(
            first(r#"{"args":{},"request":"seedDevice","slice":[],"store":"main"}"#),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"frame 0"}"#
        );
        assert_eq!(
            first(r#"{"args":{},"request":"dropDevice","slice":[]}"#),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"request"}"#
        );
        assert_eq!(
            first(r#"{"args":{"device":{"replicas":{}}},"request":"seedDevice","slice":[]}"#),
            r#"{"fault":"device","frame":0,"outcome":"unreadable"}"#
        );
        assert_eq!(
            first(
                r#"{"args":{"device":{"replicas":[]},"store":"main"},"request":"seedDevice","slice":[]}"#
            ),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args"}"#
        );

        // A query's arguments are its own, and none besides: the device takes none, and a view its scope and whether it draws the held.
        let asked = |call: &str| said(&door.read(&Frames::new(&[call.as_bytes().to_vec()])));
        assert_eq!(
            asked(r#"{"args":{"replica":"rp_1"},"query":"device","slice":[]}"#),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args"}"#
        );
        assert_eq!(
            asked(
                r#"{"args":{"scope":"self/probe","withHeld":true,"except":[]},"query":"view","slice":[]}"#
            ),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args"}"#
        );
        assert_eq!(
            asked(r#"{"args":{"scope":"self/probe"},"query":"view","slice":[]}"#),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.withHeld"}"#
        );
        assert_eq!(
            asked(r#"{"args":{"scope":"somewhere","withHeld":false},"query":"view","slice":[]}"#),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.scope"}"#
        );
        assert_eq!(
            asked(r#"{"args":{},"query":"commit","slice":[]}"#),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"query"}"#
        );
        assert_eq!(
            asked(r#"{"args":{"scope":"self/probe"},"query":"binding","slice":[]}"#),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args"}"#
        );

        // The names a view is asked by are a list, each a type and an id, and each is said once: none is read as another, none is dropped, and names that are none are not the scope.
        let no_names = [
            "null",
            r#""card""#,
            r#"[["card"]]"#,
            r#"[["card","cardAAAA0001","self/probe"]]"#,
            r#"[[7,"cardAAAA0001"]]"#,
            r#"[["card",{"id":"cardAAAA0001"}]]"#,
            r#"[["card","cardAAAA0001"],["card","cardAAAA0002"],["card","cardAAAA0001"]]"#,
        ];
        for no_name in no_names {
            let by_name = format!(
                r#"{{"args":{{"names":{no_name},"scope":"self/probe","withHeld":true}},"query":"view","slice":[]}}"#
            );
            assert_eq!(
                asked(&by_name),
                r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.names"}"#
            );
        }

        // The frames frame 0 names: each is there, and named once.
        assert_eq!(
            seed(r#"[{"found":[],"selection":4}]"#, &[whole_table]),
            r#"{"fault":"missing","frame":4,"outcome":"unreadable"}"#
        );
        assert_eq!(
            seed(r#"[{"found":[],"selection":-1}]"#, &[whole_table]),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"slice.selection"}"#
        );
        assert_eq!(
            seed(
                r#"[{"found":[{"body":1,"key":2}],"selection":1}]"#,
                &[whole_table, &[0x01]]
            ),
            r#"{"fault":"named-twice","frame":1,"outcome":"unreadable"}"#
        );
        assert_eq!(
            seed(r#"[{"found":[],"selection":0}]"#, &[]),
            r#"{"fault":"named-twice","frame":0,"outcome":"unreadable"}"#
        );
        assert_eq!(
            seed(r#"[{"found":[],"selection":1}]"#, &[whole_table, b"{}"]),
            r#"{"fault":"unnamed","frame":2,"outcome":"unreadable"}"#
        );

        // What a named frame holds: a selection as the door wrote it, and a key as its bytes.
        assert_eq!(
            seed(
                r#"[{"found":[],"selection":1}]"#,
                &[br#"{"by":"keyRange","limit":1,"table":"DeviceMeta","within":[]}"#]
            ),
            r#"{"fault":"shape","frame":1,"outcome":"unreadable","place":"limit"}"#
        );
        assert_eq!(
            seed(
                r#"[{"found":[],"selection":1}]"#,
                &[br#"{"by":"keyRange","table":"DeviceMeta","within":[{"number":"01"}]}"#]
            ),
            r#"{"fault":"shape","frame":1,"outcome":"unreadable","place":"within"}"#
        );
        assert_eq!(
            seed(
                r#"[{"found":[{"body":3,"key":2}],"selection":1}]"#,
                &[whole_table, &[0x0D], b"{}"]
            ),
            r#"{"fault":"key","frame":2,"outcome":"unreadable"}"#
        );

        // Keys named are a set as the door wrote it: each once, in their order.
        let named = |keys: &str| format!(r#"{{"by":"keys","keys":[{keys}]}}"#);
        let apple = r#"{"parts":["apple"],"table":"DeviceRow"}"#;
        let banana = r#"{"parts":["banana"],"table":"DeviceRow"}"#;
        assert_eq!(
            seed(
                r#"[{"found":[],"selection":1}]"#,
                &[named(&format!("{apple},{banana}")).as_bytes()]
            ),
            seed("[]", &[])
        );
        assert_eq!(
            seed(
                r#"[{"found":[],"selection":1}]"#,
                &[named(&format!("{banana},{apple}")).as_bytes()]
            ),
            r#"{"fault":"shape","frame":1,"outcome":"unreadable","place":"keys"}"#
        );
        assert_eq!(
            seed(
                r#"[{"found":[],"selection":1}]"#,
                &[named(&format!("{apple},{apple}")).as_bytes()]
            ),
            r#"{"fault":"shape","frame":1,"outcome":"unreadable","place":"keys"}"#
        );

        // What was found for a selection: a record of another table, a key a second time, a record past the limit, and one out of its walk's order.
        let first_row =
            br#"{"by":"keyRange","direction":"ascending","limit":1,"table":"DeviceRow","within":[]}"#;
        let two_found = r#"[{"found":[{"body":3,"key":2},{"body":5,"key":4}],"selection":1}]"#;
        assert_eq!(
            seed(
                r#"[{"found":[{"body":3,"key":2}],"selection":1}]"#,
                &[whole_table, &[0x02], b"{}"]
            ),
            r#"{"fault":"stray","frame":2,"outcome":"unreadable"}"#
        );
        assert_eq!(
            seed(two_found, &[whole_table, &[0x01], b"{}", &[0x01], b"{}"]),
            r#"{"fault":"stray","frame":4,"outcome":"unreadable"}"#
        );
        assert_eq!(
            seed(
                two_found,
                &[
                    first_row,
                    &[0x09, 0x02, b'a', 0x00],
                    b"{}",
                    &[0x09, 0x02, b'b', 0x00],
                    b"{}"
                ]
            ),
            r#"{"fault":"stray","frame":4,"outcome":"unreadable"}"#
        );
        let all_rows = br#"{"by":"keyRange","table":"DeviceRow","within":[]}"#;
        assert_eq!(
            seed(
                two_found,
                &[
                    all_rows,
                    &[0x09, 0x02, b'b', 0x00],
                    b"{}",
                    &[0x09, 0x02, b'a', 0x00],
                    b"{}"
                ]
            ),
            r#"{"fault":"stray","frame":4,"outcome":"unreadable"}"#
        );

        // Under a range of search keys a record comes with the search key it was met at, and under no other selection.
        let taken_by_notices =
            br#"{"by":"searchRange","table":"Notice","within":["gesture","g_0001"]}"#;
        let notice = Key::new(Table::Notice, &[KeyPart::text("replica")]);
        let notice = notice.bytes();
        let first_gesture = SearchKey::gesture(&GestureId::new("g_0001"));
        let second_gesture = SearchKey::gesture(&GestureId::new("g_0002"));
        let one_met = r#"[{"found":[{"body":3,"key":2,"searchKey":4}],"selection":1}]"#;
        let met_at = |search_key: &[u8]| {
            let named = [taken_by_notices, notice, b"{}", search_key];
            seed(one_met, &named)
        };
        assert_eq!(met_at(&first_gesture.bytes(Table::Notice)), seed("[]", &[]));
        assert_eq!(
            seed(
                r#"[{"found":[{"body":3,"key":2}],"selection":1}]"#,
                &[taken_by_notices, notice, b"{}"]
            ),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"slice.found.searchKey"}"#
        );
        assert_eq!(
            seed(one_met, &[whole_table, &[0x01], b"{}", &[0x01]]),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"slice.found"}"#
        );

        // A search key of another table's index is no key of this one, and one the range does not hold was not met in it.
        assert_eq!(
            met_at(&first_gesture.bytes(Table::ReversibleAct)),
            r#"{"fault":"key","frame":4,"outcome":"unreadable"}"#
        );
        assert_eq!(
            met_at(&second_gesture.bytes(Table::Notice)),
            r#"{"fault":"stray","frame":4,"outcome":"unreadable"}"#
        );
    }

    #[test]
    fn an_id_is_minted_from_a_frame_of_random_bytes_and_too_few_are_that_frames_fault() {
        let mint = |call: &str, entropy: &[u8]| {
            let frames = [call.as_bytes().to_vec(), entropy.to_vec()];
            said(&Door::mint(&Frames::new(&frames)))
        };
        let entropy: Vec<u8> = (0..64).collect();

        assert_eq!(
            mint(r#"{"entropy":1,"kind":"actor"}"#, &entropy),
            r#"{"id":"r_0123456789ab","outcome":"minted"}"#
        );
        assert_eq!(
            mint(r#"{"entropy":1,"kind":"replica"}"#, &entropy),
            r#"{"id":"rp_0123456789abcdef0123456789abcdef","outcome":"minted"}"#
        );

        assert_eq!(
            mint(r#"{"entropy":1,"kind":"actor"}"#, &entropy[..8]),
            r#"{"fault":"entropy","frame":1,"outcome":"unreadable"}"#
        );
        assert_eq!(
            mint(r#"{"entropy":1,"kind":"record"}"#, &entropy),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"kind"}"#
        );
        assert_eq!(
            mint(r#"{"kind":"actor"}"#, &entropy),
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"entropy"}"#
        );
    }

    #[test]
    fn a_door_opens_on_a_registrys_bytes_and_says_why_it_does_not_on_others() {
        let not_json = Door::new(b"registry").err().map(|error| error.to_string());
        let no_registry = Door::new(br#"{"products":[]}"#).err().map(|error| error.to_string());

        assert_eq!(
            (not_json.as_deref(), no_registry.as_deref()),
            (
                Some("the registry is not JSON: expected a value at byte 0"),
                Some("the registry is refused: registry: registry is required")
            )
        );
    }
}
