use std::collections::BTreeSet;

use sync_core::id::{GestureId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::limits::ByteCount;
use sync_core::number::Number;
use sync_core::stamp::Actor;
use sync_replica::clock::ClockReading;
use sync_replica::decisions::commit::{Commit, CommitLimits};
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::decisions::subscribe::Subscribe;
use sync_replica::identity::IdKind;
use sync_replica::instance::open::OpenScope;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device::DeviceQuery;
use sync_replica::queries::head::HeadQuery;
use sync_replica::queries::subscriptions::SubscriptionsQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::ViewKind;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::{CorpusError, HostError};
use crate::names::EntryName;

// The runner's table: one call by the name the replica knows it by, with the arguments of the corpus's step of that name, and what its host hands it beside them. A host hands exactly that, so a call the table gives too little or too much is found by the call. Each call is written here once, for every host.
pub struct StepCall {
    name: &'static str,
    args: Json,
    // The tab whose instance the call is handed, by the actor that tab's engine started with.
    tab: Option<Actor>,
    moment: Option<ClockReading>,
    gesture_ids: Option<Vec<GestureId>>,
    draws: Option<Vec<u8>>,
}

impl StepCall {
    // The request for a vector's given state: its device, written whole into a store that holds nothing.
    pub fn seed_device(device: &Json) -> Self {
        let args = ObjectBuilder::new().json("device", device.clone());
        Self::new(SeedDevice::NAME, args.object())
    }

    // The query for the device the store holds, in the corpus's canonical form, read from its bodies and from nothing else.
    pub fn device() -> Self {
        Self::new(DeviceQuery::NAME, ObjectBuilder::new().object())
    }

    // The query for a scope's records in the active replica, with the names of those the view shows. Its arguments are the step's: the scope, and whether the held entries are drawn.
    pub fn view(scope: &ScopeRef, kind: ViewKind) -> Self {
        let with_held = match kind {
            ViewKind::Drawn => true,
            ViewKind::Stored => false,
        };
        let args =
            ObjectBuilder::new().str("scope", &scope.to_string()).bool("withHeld", with_held);

        Self::new(ViewQuery::NAME, args.object())
    }

    // The same query for the records named alone, each `[type, id]` as a view's `visible` names one. No step of the corpus asks it: it is what a decision reads of a scope, held by the proof.
    pub fn named_records(scope: &ScopeRef, kind: ViewKind, names: &[Json]) -> Self {
        let with_held = match kind {
            ViewKind::Drawn => true,
            ViewKind::Stored => false,
        };
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .bool("withHeld", with_held)
            .json("names", Json::Array(names.into()));

        Self::new(ViewQuery::NAME, args.object())
    }

    // The request by which a product opens a scope in the host's first tab: one more holder of it. It answers as the corpus's step does, `gone` of a scope known gone and otherwise nothing.
    pub fn subscribe(scope: &OpenScope) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.scope().to_string());
        Self {
            tab: Some(starting_actor()),
            ..Self::new(Subscribe::NAME, args.object())
        }
    }

    // The query for the scopes the active replica is subscribed to, with what the host's first tab holds open, by their names.
    pub fn subscriptions() -> Self {
        Self {
            tab: Some(starting_actor()),
            ..Self::new(SubscriptionsQuery::NAME, ObjectBuilder::new().object())
        }
    }

    // The query for the active replica's binding, which a write is planned under.
    pub fn binding() -> Self {
        Self::new(BindingQuery::NAME, ObjectBuilder::new().object())
    }

    // The gate of a write planned under a binding, asked by a tab at the clocks' one reading.
    pub fn head(binding: &Json, tab: Actor, moment: ClockReading) -> Self {
        let args = ObjectBuilder::new().json("binding", binding.clone());
        Self {
            tab: Some(tab),
            moment: Some(moment),
            ..Self::new(HeadQuery::NAME, args.object())
        }
    }

    // The corpus's `commit` step as a tab asks it: every member of the step but the runner's own, with the binding it was planned under, at the clocks' one reading, with the gesture ids minted and the random bytes drawn for it so far.
    pub fn commit(
        step: &Json,
        binding: &Json,
        tab: Actor,
        moment: ClockReading,
        minted: &[GestureId],
        drawn: &[u8],
    ) -> Self {
        let members = step.as_object().map(Object::members).unwrap_or_default().iter();
        let said = members.filter(|(name, _)| !Self::RUNNERS.contains(&&**name));
        let planned = ObjectBuilder::new().json("binding", binding.clone());
        let args = said.fold(planned, |args, (name, value)| {
            args.json(name, value.clone())
        });

        Self {
            tab: Some(tab),
            moment: Some(moment),
            gesture_ids: Some(minted.to_vec()),
            draws: Some(drawn.to_vec()),
            ..Self::new(Commit::NAME, args.object())
        }
    }

    // The members of a step that the runner reads for itself: which step it is, the device's clock and the tab that asks.
    const RUNNERS: [&'static str; 3] = ["actor", "deviceNow", "op"];

    // A call that is handed nothing beside its arguments.
    fn new(name: &'static str, args: Json) -> Self {
        Self {
            name,
            args,
            tab: None,
            moment: None,
            gesture_ids: None,
            draws: None,
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn args(&self) -> &Json {
        &self.args
    }

    // The tab whose instance the call is handed; none where it takes no instance.
    pub fn tab(&self) -> Option<Actor> {
        self.tab
    }

    // The clocks' reading the call is handed; none where it reads no clock.
    pub fn moment(&self) -> Option<&ClockReading> {
        self.moment.as_ref()
    }

    // The gesture ids the call is handed; none where it names no gesture.
    pub fn gesture_ids(&self) -> Option<&[GestureId]> {
        self.gesture_ids.as_deref()
    }

    // The random bytes the call is handed; none where it mints no id.
    pub fn draws(&self) -> Option<&[u8]> {
        self.draws.as_deref()
    }
}

// The actor a vector's engine instance starts with where the vector names none, as the corpus's README has it.
pub fn starting_actor() -> Actor {
    match Actor::new("r_aaaaaaaaaaaa") {
        Ok(actor) => actor,
        Err(_) => unreachable!("the corpus's starting actor is an actor"),
    }
}

// The client-step runner's port: a host that holds one vector's store and the instance of each tab that asks, and carries a call in whichever form of the replica's calls it makes. It knows no call by its name.
pub trait StepHost {
    // A request decided inside one transaction, its writes applied and its instance adopted. What it answered whoever asked, and null where it answers nothing.
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError>;

    // A query answered inside one read transaction.
    fn query(&self, call: &StepCall) -> Result<Canonical, HostError>;
}

// Where the runner gets its hosts: a new one for each vector, whose store holds nothing.
pub trait StepHosts {
    fn open(&self) -> Box<dyn StepHost + '_>;

    // The same hosts under the bounds a vector shrinks for itself.
    fn shrunk(&self, limits: CommitLimits) -> Box<dyn StepHosts>;
}

// What one vector's steps came to: the corpus's expectation of it as the runner answers it, and why each step that threw did.
pub struct Stepped {
    vector: EntryName,
    answer: Json,
    thrown: Vec<HostError>,
}

impl Stepped {
    pub fn vector(&self) -> &EntryName {
        &self.vector
    }

    // What every step returned, the device after the last, and the entries they ended.
    pub fn answer(&self) -> &Json {
        &self.answer
    }

    // Why each step that answered `{throws: true}` did, in the host's words: the corpus tells no throw from another.
    pub fn thrown(&self) -> &[HostError] {
        &self.thrown
    }
}

// The client-step runner, as far as it is built: it gives each vector a host of its own, seeds its device, and runs the steps that commit a gesture and open a scope.
pub struct StepRunner<'h> {
    hosts: &'h dyn StepHosts,
}

impl<'h> StepRunner<'h> {
    pub fn new(hosts: &'h dyn StepHosts) -> Self {
        Self { hosts }
    }

    // Each vector of a file of client steps: the device it starts from, seeded into its host and read back from the store.
    pub fn seeded_devices(
        &self,
        file: &CorpusFile,
    ) -> Result<Vec<(EntryName, Canonical)>, CorpusError> {
        let mut seeded = Vec::new();
        for vector in file.vectors()? {
            let failed = |error: HostError| CorpusError::HostFailed {
                path: file.path().clone(),
                vector: vector.name().clone(),
                error,
            };
            if vector.input().get("steps").and_then(Json::as_array).is_none() {
                return Err(file.malformed(vector, "holds no list of steps"));
            }
            let Some(device) = vector.input().get("device") else {
                return Err(file.malformed(vector, "holds no device to start from"));
            };

            let mut host = self.hosts.open();
            host.request(&StepCall::seed_device(device)).map_err(failed)?;
            let read_back = host.query(&StepCall::device()).map_err(failed)?;

            seeded.push((vector.name().clone(), read_back));
        }

        Ok(seeded)
    }

    // Every vector of a file of client steps but those that still wait for their claim, each run from its device.
    pub fn stepped(
        &self,
        file: &CorpusFile,
        waiting: &BTreeSet<EntryName>,
    ) -> Result<Vec<Stepped>, CorpusError> {
        let claimed = file.vectors()?.iter().filter(|vector| !waiting.contains(vector.name()));
        claimed.map(|vector| self.vector_stepped(file, vector)).collect()
    }

    // One vector: its device seeded into a host of its own, its steps run in order, and the device read back. A step of a kind the runner does not run yet ends the run: nothing is passed over.
    pub fn vector_stepped(
        &self,
        file: &CorpusFile,
        vector: &Vector,
    ) -> Result<Stepped, CorpusError> {
        let failed = |error: HostError| CorpusError::HostFailed {
            path: file.path().clone(),
            vector: vector.name().clone(),
            error,
        };
        let parsed = |answer: Canonical| {
            let answer = Json::parse(answer.as_str().as_bytes());
            answer.map_err(|error| CorpusError::AnswerNotJson {
                path: file.path().clone(),
                vector: vector.name().clone(),
                error,
            })
        };
        let Some(steps) = vector.input().get("steps").and_then(Json::as_array) else {
            return Err(file.malformed(vector, "holds no list of steps"));
        };
        let Some(device) = vector.input().get("device") else {
            return Err(file.malformed(vector, "holds no device to start from"));
        };

        // A vector may shrink a bound for itself, and runs in hosts under it. The runner shrinks the one a commit holds a gesture to; a vector that names another fails: nothing is passed over.
        let shrunk = match vector.input().get("limits") {
            Some(limits) => {
                let only_push = ["PUSH_MAX_BYTES"];
                let limits = limits.as_object().filter(|limits| limits.holds_only(&only_push));
                let bytes = limits.and_then(|limits| limits.get("PUSH_MAX_BYTES"));
                let bytes = bytes.and_then(Json::as_number).and_then(Number::safe_count);
                let Some(bytes) = bytes.and_then(|bytes| usize::try_from(bytes).ok()) else {
                    let other =
                        "names limits that are not PUSH_MAX_BYTES alone, as a count of bytes";
                    return Err(file.malformed(vector, other));
                };

                let limits = CommitLimits::new().with_push_max_bytes(ByteCount::new(bytes));
                Some(self.hosts.shrunk(limits))
            }
            None => None,
        };
        let hosts: &dyn StepHosts = match &shrunk {
            Some(shrunk) => shrunk.as_ref(),
            None => self.hosts,
        };

        // A vector's draws are indices, each below the length of the alphabet it chooses from. An index is the byte that chooses its symbol, so the queue is handed as bytes.
        let mut draws: Vec<u8> = match vector.input().get("draws") {
            Some(draws) => {
                let indices = draws.as_array().map(|indices| indices.iter());
                let bytes = indices.map(|indices| {
                    indices.map(|index| {
                        let index = index.as_number().and_then(Number::safe_count);
                        index.and_then(|index| u8::try_from(index).ok())
                    })
                });
                let bytes = bytes.and_then(|bytes| bytes.collect::<Option<Vec<u8>>>());
                bytes.ok_or_else(|| file.malformed(vector, "draws are not indices below 256"))?
            }
            None => Vec::new(),
        };

        let mut host = hosts.open();
        host.request(&StepCall::seed_device(device)).map_err(failed)?;

        // The corpus's gesture ids are `g1`, `g2` and so on, one for each commit that takes one. No vector the runner runs yet starts from a device that carries such an id, so none is passed over.
        let mut gestures = 0;
        let mut returns = Vec::new();
        let mut thrown = Vec::new();
        for step in steps {
            let throws = ObjectBuilder::new().bool("throws", true).object();
            let now = match step.get("deviceNow") {
                Some(now) => now.as_number().and_then(|now| now.safe_count()),
                None => Some(0),
            };
            let Some(now) = now else {
                return Err(file.malformed(vector, "a step's deviceNow is no count"));
            };
            let moment = ClockReading::new(now, now, "boot-1");
            let tab = match step.get("actor") {
                Some(actor) => actor.as_str().and_then(|actor| Actor::new(actor).ok()),
                None => Some(starting_actor()),
            };
            let Some(tab) = tab else {
                return Err(file.malformed(vector, "a step's actor is no actor"));
            };

            let returned = match step.get("op").and_then(Json::as_str) {
                Some("subscribe") => {
                    let scope = step.get("scope").and_then(Json::as_str);
                    let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
                    let Some(scope) = scope.as_ref().and_then(OpenScope::new) else {
                        return Err(file.malformed(vector, "a subscribe names no tree or overlay"));
                    };

                    parsed(host.request(&StepCall::subscribe(&scope)).map_err(failed)?)?
                }
                Some("commit") => {
                    let binding = parsed(host.query(&StepCall::binding()).map_err(failed)?)?;

                    // A product's function that decides no gesture passed the gate and read its views, and nothing more.
                    let commits = step.get("changes").is_some_and(|changes| *changes != Json::Null);
                    let mut minted = Vec::new();
                    let mut drawn: Vec<u8> = Vec::new();
                    let ended = loop {
                        let ended = match commits {
                            true => {
                                let moment = moment.clone();
                                host.request(&StepCall::commit(
                                    step, &binding, tab, moment, &minted, &drawn,
                                ))
                            }
                            false => host
                                .query(&StepCall::head(&binding, tab, moment.clone()))
                                .map(|_| Canonical::new(&Json::Null)),
                        };

                        // The decision asks for random bytes once it is to mint: as many of the vector's as it asks, or all that are left, and the same call again. It asks for more than it takes, so a second commit that mints finds the queue short and fails its vector: no vector the runner runs has one.
                        if let Err(HostError::LacksDraws { draws: asked, .. }) = &ended {
                            let more = asked.saturating_sub(drawn.len()).min(draws.len());
                            if more > 0 {
                                drawn.extend(draws.drain(..more));
                                continue;
                            }
                        }

                        // And for a gesture id once it is to write: the next of the vector's, and the same call again.
                        let lacked = matches!(
                            &ended,
                            Err(HostError::LacksIds { kinds, .. }) if *kinds == [IdKind::Gesture.name()]
                        );
                        if !lacked || !minted.is_empty() {
                            break ended;
                        }

                        minted.push(GestureId::new(&format!("g{}", gestures + 1)));
                    };

                    match ended {
                        Ok(answer) => {
                            gestures += minted.len();
                            parsed(answer)?
                        }
                        // A throw of the corpus is a request the replica refuses or a call it cannot read; it takes no gesture id.
                        Err(
                            error @ (HostError::Refused(_)
                            | HostError::Arguments(_)
                            | HostError::DoorRefused { .. }
                            | HostError::DoorUnreadable { .. }),
                        ) => {
                            thrown.push(error);
                            throws
                        }
                        Err(
                            error @ (HostError::Corrupt(_)
                            | HostError::NothingNew { .. }
                            | HostError::LacksIds { .. }
                            | HostError::LacksDraws { .. }
                            | HostError::Answer(_)
                            | HostError::DoorCorrupt { .. }
                            | HostError::OutcomeUnread { .. }),
                        ) => return Err(failed(error)),
                    }
                }
                Some(_) | None => {
                    return Err(file.malformed(vector, "holds a step the runner does not run yet"));
                }
            };
            returns.push(returned);
        }

        // No step the runner runs yet ends an entry.
        let device = parsed(host.query(&StepCall::device()).map_err(failed)?)?;
        let answer = ObjectBuilder::new()
            .json("returns", Json::Array(returns.into()))
            .json("device", device)
            .json("ended", Json::Array(Box::new([])));

        Ok(Stepped {
            vector: vector.name().clone(),
            answer: answer.object(),
            thrown,
        })
    }
}
