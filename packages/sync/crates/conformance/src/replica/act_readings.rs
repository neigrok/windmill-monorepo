use sync_core::declarations::identity::Identity;
use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_replica::clock::ClockReading;
use sync_replica::model::device::Device;
use sync_replica::views::view::ViewKind;

use crate::corpus::Corpus;
use crate::errors::{CorpusError, HostError};
use crate::ledger::{LEDGER, Standing};
use crate::replica::client_steps::{StepCall, StepHosts, starting_actor};

// A device and an act of gestures over it, read after each of them: what every reader answers through the first gestures is what it answers once those are committed, a segment that is refused in the same words.
pub struct ActReadings {
    device: Json,
    moment: ClockReading,
    // Each as a segment of the corpus's step has it.
    gestures: Vec<Json>,
    draws: Vec<u8>,
}

// How the acts read came out, each counted by its first gestures alone, and how many answers were held to one another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActsRead {
    pub committed: usize,
    pub unwritten: usize,
    pub refused: usize,
    pub thrown: usize,
    pub answers: usize,
}

impl ActsRead {
    // Every act of the claimed files whose path begins as said, and the commits of each of their vectors taken as one act, each proved over the hosts given.
    pub fn over(
        corpus: &Corpus,
        beginning: &str,
        hosts: &dyn StepHosts,
        registry: &Registry,
    ) -> Result<Self, CorpusError> {
        let mut total = Self::default();
        for path in corpus.files()? {
            let is_claimed = LEDGER.standing(&path) == Some(Standing::Stepped);
            if !is_claimed || !path.as_str().starts_with(beginning) {
                continue;
            }

            for vector in corpus.read(&path)?.vectors()? {
                let Some(readings) = ActReadings::new(vector.input()) else {
                    continue;
                };
                // Over a body its type does not read no act is committed, so there is nothing to hold a reading to.
                let device = Device::decode(&readings.device, registry);
                if device.is_ok_and(|device| device.first_unread().is_some()) {
                    continue;
                }

                let place = format!("{} · {}", path.as_str(), vector.name().as_str());
                let read = readings.prove(hosts, registry, &place);
                total = total.with(read.map_err(|error| CorpusError::HostFailed {
                    path: path.clone(),
                    vector: vector.name().clone(),
                    error,
                })?);
            }
        }

        Ok(total)
    }

    pub fn with(self, other: Self) -> Self {
        Self {
            committed: self.committed + other.committed,
            unwritten: self.unwritten + other.unwritten,
            refused: self.refused + other.refused,
            thrown: self.thrown + other.thrown,
            answers: self.answers + other.answers,
        }
    }
}

impl ActReadings {
    // The gestures of a vector's steps: the segments of its acts, and its commits one after another, which are an act as well where nothing stands between them. A commit names itself and an act names its gestures, so the name goes.
    pub fn new(input: &Json) -> Option<Self> {
        let steps = input.get("steps").and_then(Json::as_array)?;
        let op = |step: &Json| step.get("op").and_then(Json::as_str).map(String::from);
        let asked = |step: &&Json| matches!(op(step).as_deref(), Some("commit" | "commitAct"));
        let asked: Vec<&Json> = steps.iter().filter(asked).collect();
        let now = asked.first()?.get("deviceNow").and_then(Json::as_number);
        let now = now.and_then(|now| now.safe_count()).unwrap_or_default();

        let mut gestures = Vec::new();
        for step in asked {
            match step.get("segments").and_then(Json::as_array) {
                Some(segments) => gestures.extend(segments.iter().cloned()),
                None => gestures.extend(Self::segment(step)),
            }
        }

        let draws = input.get("draws").and_then(Json::as_array).unwrap_or_default().iter();
        let draws = draws.filter_map(|index| index.as_number()?.safe_count());
        let draws = draws.filter_map(|index| u8::try_from(index).ok());
        // Past the vector's own draws come others, since an act may mint where the vector's commits did not.
        let more = (0..4096u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8);
        Some(Self {
            device: input.get("device")?.clone(),
            moment: ClockReading::new(now, now, "boot-1"),
            gestures,
            draws: draws.chain(more).collect(),
        })
    }

    fn segment(commit: &Json) -> Option<Json> {
        let changes = commit.get("changes").filter(|changes| **changes != Json::Null)?;
        let opts = commit.get("opts").and_then(Json::as_object).map(Object::members);
        let opts = opts.unwrap_or_default().iter();
        let opts = opts.filter(|(name, _)| &**name != "gestureId").cloned();

        let segment = ObjectBuilder::new()
            .json("changes", changes.clone())
            .json("opts", Json::Object(Object::new(opts.collect())))
            .json("scope", commit.get("scope")?.clone());
        Some(segment.object())
    }

    // The act of the first gestures, as a host whose store stands as the device asks for its commit.
    fn act(&self, binding: &Json, count: usize) -> StepCall {
        let segments = Json::Array(self.gestures[..count].into());
        let step = ObjectBuilder::new().json("segments", segments).object();
        let gesture_id = GestureId::new("g_the_act");

        StepCall::commit_act(
            &step,
            binding,
            starting_actor(),
            self.moment.clone(),
            &[gesture_id],
            &self.draws,
        )
    }

    // Every question of the scopes the act writes, and of the scopes the device follows.
    fn questions(&self, registry: &Registry) -> Vec<Box<dyn Fn() -> StepCall + '_>> {
        let mut scopes: Vec<ScopeRef> = Vec::new();
        for gesture in &self.gestures {
            let scope = gesture.get("scope").and_then(Json::as_str);
            let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
            scopes.extend(scope.filter(|scope| !scopes.contains(scope)));
        }

        let mut questions: Vec<Box<dyn Fn() -> StepCall>> = vec![Box::new(StepCall::subscriptions)];
        for scope in scopes {
            let mut ask = |question: Box<dyn Fn(&ScopeRef) -> StepCall>| {
                let scope = scope.clone();
                questions.push(Box::new(move || question(&scope)));
            };
            ask(Box::new(|scope| StepCall::view(scope, ViewKind::Drawn)));
            ask(Box::new(|scope| StepCall::view(scope, ViewKind::Stored)));
            ask(Box::new(|scope| StepCall::records_of(scope, None)));
            ask(Box::new(StepCall::queued_commands));
            ask(Box::new(StepCall::pending_records));
            ask(Box::new(|scope| StepCall::pulled(scope, starting_actor())));

            // The names the act says, whatever a segment made of them.
            let changes = self.gestures.iter().filter_map(|gesture| gesture.get("changes"));
            let changes = changes.flat_map(|changes| changes.as_array().unwrap_or_default());
            let mut names: Vec<Json> = Vec::new();
            for change in changes {
                let named = [change.get("t").cloned(), change.get("id").cloned()];
                let [Some(type_name), Some(id)] = named else {
                    continue;
                };
                let name = Json::Array(Box::new([type_name, id]));
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            let (spent, unsent, named) = (names.clone(), names.clone(), names);
            ask(Box::new(move |scope| StepCall::spent(scope, &spent)));
            ask(Box::new(move |scope| {
                StepCall::unsent_writes(scope, &unsent)
            }));
            ask(Box::new(move |scope| StepCall::records(scope, &named)));

            let kind = registry.scope_kind(&scope);
            let held = registry.types().iter().filter(|held| Some(held.scope()) == kind);
            for held in held {
                let type_name = String::from(held.name());
                if held.cap().is_some() {
                    let type_name = type_name.clone();
                    ask(Box::new(move |scope| StepCall::room(scope, &type_name)));
                }
                for field in held.fields().iter().filter(|field| field.orders_records()) {
                    let list = (type_name.clone(), String::from(field.name()));
                    let place = list.clone();
                    let new = RecordId::named("no such record");
                    ask(Box::new(move |scope| {
                        StepCall::last_place(scope, &list.0, &list.1)
                    }));
                    ask(Box::new(move |scope| {
                        StepCall::anchor_place(scope, &place.0, &place.1, &new, None)
                    }));
                }
                match held.identity() {
                    Identity::Minted { .. } | Identity::Derived { .. } => {
                        let drawn: Vec<u8> = (0..=255).collect();
                        ask(Box::new(move |scope| {
                            StepCall::record_id(scope, &type_name, &[], &drawn)
                        }));
                    }
                    Identity::Keyed { .. } | Identity::Singleton { .. } => {}
                }
            }
        }
        questions
    }

    // Reads each question through the first gestures of the act and once those are committed, for every number of them.
    pub fn prove(
        &self,
        hosts: &dyn StepHosts,
        registry: &Registry,
        place: &str,
    ) -> Result<ActsRead, HostError> {
        let mut read = ActsRead::default();
        let questions = self.questions(registry);

        // Nothing that is read through an act is written, so one store is read through each of them.
        let mut before = hosts.open();
        before.request(&StepCall::seed_device(&self.device))?;
        let binding = before.query(&StepCall::binding())?;
        let unread = |_| HostError::OutcomeUnread { place: "answer" };
        let binding = Json::parse(binding.as_str().as_bytes()).map_err(unread)?;

        for count in 0..=self.gestures.len() {
            let mut after = hosts.open();
            after.request(&StepCall::seed_device(&self.device))?;
            let committed = after.request(&self.act(&binding, count));

            let refused = match &committed {
                Ok(answer) => {
                    let refused = Json::parse(answer.as_str().as_bytes()).map_err(unread)?;
                    let refused = refused.get("refused").is_some();
                    refused.then(|| HostError::ActRefused(answer.clone()))
                }
                Err(error) => Some(error.clone()),
            };
            match (&committed, &refused) {
                (Err(_), _) => read.thrown += 1,
                (Ok(_), Some(_)) => read.refused += 1,
                (Ok(answer), None) if *answer == Canonical::new(&Json::Null) => {
                    read.unwritten += 1;
                }
                (Ok(_), None) => read.committed += 1,
            }

            // An act that is refused answers every question alike, before it is asked.
            let asked = match &refused {
                Some(_) => &questions[..1],
                None => &questions[..],
            };
            for question in asked {
                let through = before.query(&question().through(self.act(&binding, count)));
                let expected = match &refused {
                    Some(refused) => Err(refused.clone()),
                    None => after.query(&question()),
                };
                let asked = question();
                assert_eq!(
                    through,
                    expected,
                    "{place}: {} {} through {count} gestures",
                    asked.name(),
                    Canonical::new(asked.args()).as_str()
                );
                read.answers += 1;
            }
        }

        Ok(read)
    }
}
