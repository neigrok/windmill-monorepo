use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, Instant};
use std::vec;

use sync_core::clock::{EpochMs, ServerClock, SkewBound};
use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::stamp::Stamp;
use sync_memory::state::{ServerState, StateObject};
use sync_probe::memory::MemoryProbeTables;
use sync_server::refusal::RefusalCode;

use crate::differential::generator::Generator;
use crate::differential::held::{Held, Scope};
use crate::differential::server::DifferentialServer;
use crate::differential::step::Step;
use crate::errors::ServerFault;

// The reference and a Rust server run step by step over one seed's steps. After each step both answer it, dump
// all they hold and sum their digests, and every answer compares byte for byte, but a clock (`ClockLead`). The
// first step answered otherwise ends the run, and the steps up to it shrink to the fewest that still disagree.
pub struct Differential<R, S> {
    reference: R,
    rust: S,
    registry: Registry,
    shrinking: Duration,
}

// Where a run's steps come from: drawn over what the servers hold, or a failure's steps sent again, each served
// no earlier than the one before it and past a clock one server holds ahead of the other.
pub enum Steps {
    Drawn {
        generator: Generator,
        left: usize,
    },
    Replayed {
        seed: Step,
        steps: vec::IntoIter<Step>,
        served_until: u64,
    },
}

// §10.3: a refused intent need not advance the clock, so the Rust server's may lead the reference's, which rolls
// a refusal back: by no more than the greatest stamp the refused passes could observe, then the ticks they could take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockLead {
    observable: Option<ServerClock>,
    ticks: u64,
}

// Why a seed's run stopped: the servers answered a step otherwise, or one of them gave no answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Stopped {
    Disagreed(Box<Disagreement>),
    Faulted {
        seed: u64,
        step: usize,
        fault: ServerFault,
    },
}

// What two servers' answers to one step were compared for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compared {
    Answer,
    State,
    Clock { lead: ClockLead },
    Digests,
}

// The step of a seed the servers answered otherwise: the steps sent up to it, the seed's state first, what was
// compared there, both answers there, and how far the run was shrunk to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Disagreement {
    seed: u64,
    step: usize,
    compared: Compared,
    prefix: Vec<Step>,
    shrinking: Shrinking,
    reference: Json,
    rust: Json,
}

// How far a disagreement was shrunk from the step its run first disagreed at, `from`: not at all, as far as
// dropping steps goes, or until its time ran out `after` it began.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shrinking {
    NotShrunk,
    Shrunk { from: usize, elapsed: Duration },
    Stopped { from: usize, after: Duration },
}

// What a run's steps came to, as the reference answered them: how many of each outcome.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    outcomes: BTreeMap<String, usize>,
}

// A dump's clock, and everything else it holds as one text.
struct Dumped {
    clock: Option<ServerClock>,
    rest: Canonical,
}

impl<R, S> Differential<R, S> {
    pub const SHRINKING: Duration = Duration::from_secs(60);

    // `registry` is the probe's, whose codes the servers refuse with. A failure shrinks for `SHRINKING`.
    pub fn new(reference: R, rust: S, registry: Registry) -> Self {
        Self {
            reference,
            rust,
            registry,
            shrinking: Self::SHRINKING,
        }
    }

    pub fn with_shrinking(self, shrinking: Duration) -> Self {
        Self { shrinking, ..self }
    }
}

impl<R: DifferentialServer, S: DifferentialServer> Differential<R, S> {
    // A seed's steps, drawn; a disagreement comes back shrunk.
    pub async fn run(&mut self, seed: u64, step_count: usize) -> Result<Ran, Stopped> {
        let steps = Steps::Drawn {
            generator: Generator::new(seed),
            left: step_count,
        };
        match self.drive(seed, steps).await {
            Ok(ran) => Ok(ran),
            Err(Stopped::Disagreed(disagreement)) => {
                let shrunk = self.shrink(*disagreement).await;
                Err(Stopped::Disagreed(Box::new(shrunk)))
            }
            Err(faulted @ Stopped::Faulted { .. }) => Err(faulted),
        }
    }

    // Steps sent again as given, the first of them a seed.
    pub async fn replay(&mut self, seed: u64, prefix: &[Step]) -> Result<Ran, Stopped> {
        let Some((state, steps)) = prefix.split_first() else {
            return Ok(Ran::default());
        };
        let steps: Vec<Step> = steps.to_vec();
        let steps = Steps::Replayed {
            seed: state.clone(),
            steps: steps.into_iter(),
            served_until: 0,
        };
        self.drive(seed, steps).await
    }

    // Drops runs of steps, halving their length, as long as what is left still disagrees the same way, until its
    // time has passed. The seed's state is never dropped, and the shortest run is shown as it ran.
    pub async fn shrink(&mut self, disagreement: Disagreement) -> Disagreement {
        let started = Instant::now();
        let from = disagreement.step;
        let mut shortest = disagreement;
        let mut length = shortest.prefix.len() / 2;

        while length > 0 {
            let mut at = 1;
            while at < shortest.prefix.len() {
                if started.elapsed() >= self.shrinking {
                    let after = self.shrinking;
                    return shortest.shrunk(Shrinking::Stopped { from, after });
                }

                let mut candidate = shortest.prefix.clone();
                candidate.drain(at..(at + length).min(candidate.len()));
                match self.replay(shortest.seed, &candidate).await {
                    Err(Stopped::Disagreed(found)) if found.disagrees_as(&shortest) => {
                        shortest = *found;
                    }
                    Ok(_) | Err(Stopped::Disagreed(_) | Stopped::Faulted { .. }) => at += length,
                }
            }
            length /= 2;
        }

        let elapsed = started.elapsed();
        shortest.shrunk(Shrinking::Shrunk { from, elapsed })
    }

    // Seeds both servers, then each step: its answers, both dumps and both digests, each compared.
    pub async fn drive(&mut self, seed: u64, mut steps: Steps) -> Result<Ran, Stopped> {
        let mut ran = Ran::default();
        let mut sent = vec![steps.seed()];
        let mut lead = ClockLead::default();
        let mut clock_floor = None;

        self.exchange(seed, 0, &sent).await?;
        let Some(Step::Seed { state }) = sent.first() else {
            unreachable!("a run starts from a seed");
        };
        let mut held = state.clone();

        while let Some(step) = steps.next(&held, clock_floor) {
            let number = sent.len();
            sent.push(step.clone());
            let answer = self.exchange(seed, number, &sent).await?;
            steps.observe(&step, &answer);
            ran.count(&step, &answer);
            lead = lead.opened_by(&step, &answer, &held, &self.registry);

            let (reference_dump, rust_dump) = self.answer_both(seed, number, &Step::Dump).await?;
            let reference = Dumped::new(&reference_dump);
            let rust = Dumped::new(&rust_dump);
            if rust.rest != reference.rest {
                let disagreement = Disagreement::new(
                    seed,
                    number,
                    Compared::State,
                    sent,
                    reference_dump,
                    rust_dump,
                );
                return Err(Stopped::Disagreed(Box::new(disagreement)));
            }
            clock_floor = match (rust.clock, reference.clock) {
                (rust_clock, reference_clock) if rust_clock == reference_clock => None,
                (Some(rust_clock), Some(reference_clock))
                    if lead.admits(rust_clock, reference_clock) =>
                {
                    Some(rust_clock.ms())
                }
                (Some(_) | None, Some(_) | None) => {
                    let compared = Compared::Clock { lead };
                    let disagreement =
                        Disagreement::new(seed, number, compared, sent, reference_dump, rust_dump);
                    return Err(Stopped::Disagreed(Box::new(disagreement)));
                }
            };
            match clock_floor {
                Some(_) => ran.note("the Rust clock ahead after a refusal"),
                None => lead = ClockLead::default(),
            }
            held = reference_dump.get("state").cloned().unwrap_or(Json::Null);

            let (reference, rust) = self.answer_both(seed, number, &Step::Digests).await?;
            if Canonical::new(&reference) != Canonical::new(&rust) {
                let disagreement =
                    Disagreement::new(seed, number, Compared::Digests, sent, reference, rust);
                return Err(Stopped::Disagreed(Box::new(disagreement)));
            }
        }

        let finished = self.reference.finish().await.and(self.rust.finish().await);
        finished.map_err(|fault| Stopped::Faulted {
            seed,
            step: sent.len() - 1,
            fault,
        })?;
        Ok(ran)
    }

    // The last step sent, answered by both servers alike: the reference's answer.
    async fn exchange(&mut self, seed: u64, number: usize, sent: &[Step]) -> Result<Json, Stopped> {
        let Some(step) = sent.last() else {
            unreachable!("a step is sent before it is answered");
        };
        let (reference, rust) = self.answer_both(seed, number, step).await?;

        if Canonical::new(&reference) != Canonical::new(&rust) {
            let disagreement = Disagreement::new(
                seed,
                number,
                Compared::Answer,
                sent.to_vec(),
                reference,
                rust,
            );
            return Err(Stopped::Disagreed(Box::new(disagreement)));
        }
        Ok(reference)
    }

    // One step answered by the reference, then by the Rust server.
    async fn answer_both(
        &mut self,
        seed: u64,
        number: usize,
        step: &Step,
    ) -> Result<(Json, Json), Stopped> {
        let faulted = |fault| Stopped::Faulted {
            seed,
            step: number,
            fault,
        };
        let reference = self.reference.answer(step).await.map_err(faulted)?;
        let rust = self.rust.answer(step).await.map_err(faulted)?;
        Ok((reference, rust))
    }
}

impl Steps {
    pub fn seed(&self) -> Step {
        match self {
            Self::Drawn { generator, .. } => generator.seed(),
            Self::Replayed { seed, .. } => seed.clone(),
        }
    }

    // The next step over the state `held`, served past `clock_floor`; none once the steps are done.
    pub fn next(&mut self, held: &Json, clock_floor: Option<u64>) -> Option<Step> {
        match self {
            Self::Drawn { generator, left } => {
                *left = left.checked_sub(1)?;
                Some(generator.next(held, clock_floor))
            }
            Self::Replayed {
                steps,
                served_until,
                ..
            } => {
                let step = steps.next()?;
                let Some(own) = step.server_now() else {
                    return Some(step);
                };
                let past_floor = clock_floor.map_or(0, |floor| floor + 1);
                *served_until = own.max(*served_until).max(past_floor);
                Some(step.at(*served_until))
            }
        }
    }

    pub fn observe(&mut self, step: &Step, answer: &Json) {
        match self {
            Self::Drawn { generator, .. } => generator.observe(step, answer),
            Self::Replayed { .. } => {}
        }
    }
}

impl ClockLead {
    // §6.1: an admission joins in two passes of step 9 at most, its own deltas' and those step 10 appends.
    const TICKS_PER_ADMISSION: u64 = 2;

    // The lead a step leaves, raised by each admission it refuses once a step 9 pass may have ticked: a push's past
    // its replica's lastN, and a call's under a request id the state did not hold, which stops at its first refusal.
    pub fn opened_by(self, step: &Step, answer: &Json, held: &Json, registry: &Registry) -> Self {
        let held = Held::new(held);
        let follows_a_tick = |result: &Json| {
            let refused = result.get("s").and_then(Json::as_str) == Some("refused");
            let code = result.get("code").and_then(Json::as_str).unwrap_or_default();
            let code = RefusalCode::new(registry, code);
            refused && code.is_ok_and(|code| Self::may_follow_a_tick(&code))
        };
        let (account, refused, admissions) = match step {
            Step::Push { served, request } => {
                let replica = request.get("replica").and_then(Json::as_str).unwrap_or_default();
                let last_n = held.last_n(replica);
                let intents = request.get("intents").and_then(Json::as_array).unwrap_or_default();
                let response = answer.get("response");
                let body = response.and_then(|response| response.get("body"));
                let results = body.and_then(|body| body.get("results")).and_then(Json::as_array);
                let refused: Vec<&Json> = results
                    .unwrap_or_default()
                    .iter()
                    .filter(|result| {
                        let n = result.get("n").and_then(Json::as_number);
                        let n = n.and_then(Number::safe_count);
                        follows_a_tick(result) && n.is_some_and(|n| n > last_n)
                    })
                    .filter_map(|result| {
                        intents.iter().find(|intent| intent.get("n") == result.get("n"))
                    })
                    .collect();
                let admissions = refused.len() as u64;
                (served.account().unwrap_or_default(), refused, admissions)
            }
            Step::Call {
                account,
                request_id,
                intents,
                ..
            } => {
                let stored = request_id
                    .as_ref()
                    .is_some_and(|request_id| held.holds_request(account, request_id));
                if stored || !answer.get("result").is_some_and(follows_a_tick) {
                    return self;
                }
                (account.as_str(), intents.iter().collect(), 1)
            }
            Step::Seed { .. }
            | Step::Pull { .. }
            | Step::Hello { .. }
            | Step::Dump
            | Step::Digests => return self,
        };
        if admissions == 0 {
            return self;
        }
        let Some(server_now) = step.server_now().and_then(EpochMs::new) else {
            return self;
        };

        // §10.3: the stamps a refused intent writes, none past §10.4's bound, and those of every scope it names.
        let skew = SkewBound::new(server_now);
        let mut observable = vec![(server_now.get(), 0)];
        for intent in refused {
            let named = Self::strings(intent);
            let written = named.iter().filter_map(|text| Stamp::parse(text).ok());
            let written = written.filter(|stamp| !skew.is_past(stamp.ms()));

            let scopes =
                named.iter().flat_map(|text| [Scope::new(account, text), Some(Scope::tree(text))]);
            let rows = scopes.flatten().flat_map(|scope| held.rows(&scope));
            let stored = rows.flat_map(Self::strings).filter_map(|text| Stamp::parse(text).ok());

            observable.extend(written.chain(stored).map(|stamp| (stamp.ms(), stamp.counter())));
        }

        let prior = self.observable.map(|clock| (clock.ms(), clock.counter()));
        let greatest = observable.into_iter().chain(prior).max();
        Self {
            observable: greatest.and_then(|(ms, counter)| ServerClock::new(ms, counter).ok()),
            ticks: self.ticks + Self::TICKS_PER_ADMISSION * admissions,
        }
    }

    // §6.1 and §10.3: whether a refusal with this code can be decided once a step 9 pass has observed and ticked.
    // The steps that decide each code are §6's table of their sources.
    pub fn may_follow_a_tick(code: &RefusalCode) -> bool {
        match code {
            // Step 2.
            RefusalCode::ClockSkew => false,
            // Step 3.7, and step 8 judges its targets as 3.7 would.
            RefusalCode::ScopeDead | RefusalCode::Forbidden => false,
            // Step 4, by §6.3's lookup.
            RefusalCode::RequestConflict | RefusalCode::RequestRunning => false,
            // Step 2, §4 at step 6, a command at step 8, and step 10's checks.
            RefusalCode::Invalid => true,
            // §4.3 at step 6, and again for the deltas step 10 appends.
            RefusalCode::IdTaken
            | RefusalCode::IdSpent
            | RefusalCode::UnknownRecord
            | RefusalCode::RecordDead => true,
            // Step 7, and step 10's checks.
            RefusalCode::Stale => true,
            // Step 9 after its mint, §6.11 within it, and step 16.
            RefusalCode::TooLarge | RefusalCode::BaseUnknown => true,
            // Step 10.
            RefusalCode::ParentDead | RefusalCode::Product(_) => true,
            // Step 12.
            RefusalCode::Cap => true,
            // Step 3.7, and an absent target after step 14.
            RefusalCode::NotFound => true,
            // §6.6, at any step.
            RefusalCode::Internal => true,
        }
    }

    // Whether the Rust clock may stand where it does beside the reference's: ahead of it, by no more than the
    // greatest of the two and what the refusals could observe, then the ticks they could take.
    pub fn admits(&self, rust: ServerClock, reference: ServerClock) -> bool {
        let Some(observable) = self.observable else {
            return false;
        };
        let rust = (rust.ms(), u64::from(rust.counter()));
        let reference = (reference.ms(), u64::from(reference.counter()));

        let (ms, counter) = reference.max((observable.ms(), u64::from(observable.counter())));
        rust > reference && rust <= (ms, counter + self.ticks)
    }

    pub fn observable(&self) -> Option<ServerClock> {
        self.observable
    }

    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    // Every string a value holds, at any depth, its members' names aside.
    pub fn strings(value: &Json) -> Vec<&str> {
        let mut strings = Vec::new();
        let mut unvisited = vec![value];
        while let Some(value) = unvisited.pop() {
            match value {
                Json::String(text) => strings.push(&**text),
                Json::Array(items) => unvisited.extend(items.iter()),
                Json::Object(object) => {
                    unvisited.extend(object.members().iter().map(|(_, value)| value));
                }
                Json::Null | Json::Bool(_) | Json::Number(_) => {}
            }
        }
        strings
    }
}

impl Compared {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Answer => "answer",
            Self::State => "state",
            Self::Clock { .. } => "clock",
            Self::Digests => "digests",
        }
    }
}

impl Disagreement {
    pub fn new(
        seed: u64,
        step: usize,
        compared: Compared,
        prefix: Vec<Step>,
        reference: Json,
        rust: Json,
    ) -> Self {
        Self {
            seed,
            step,
            compared,
            prefix,
            shrinking: Shrinking::NotShrunk,
            reference,
            rust,
        }
    }

    pub fn shrunk(self, shrinking: Shrinking) -> Self {
        Self { shrinking, ..self }
    }

    // Whether another run disagrees as this one does: on the same comparison, at a step of the same kind.
    pub fn disagrees_as(&self, other: &Disagreement) -> bool {
        let last_op = |disagreement: &Disagreement| disagreement.prefix.last().map(Step::op);
        self.compared.name() == other.compared.name() && last_op(self) == last_op(other)
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn step(&self) -> usize {
        self.step
    }

    pub fn compared(&self) -> Compared {
        self.compared
    }

    pub fn shrinking(&self) -> Shrinking {
        self.shrinking
    }

    pub fn prefix(&self) -> &[Step] {
        &self.prefix
    }

    pub fn reference(&self) -> &Json {
        &self.reference
    }

    pub fn rust(&self) -> &Json {
        &self.rust
    }
}

impl fmt::Display for Stopped {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disagreed(disagreement) => write!(formatter, "{disagreement}"),
            Self::Faulted { seed, step, fault } => {
                write!(formatter, "seed {seed} step {step}: {fault}")
            }
        }
    }
}

impl fmt::Display for Disagreement {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let heading = match self.compared {
            Compared::Answer => "the servers answer it otherwise".to_string(),
            Compared::State => "the servers hold otherwise after it".to_string(),
            Compared::Digests => "the servers sum their digests otherwise after it".to_string(),
            Compared::Clock { lead } => match lead.observable() {
                Some(observable) => format!(
                    "the Rust clock leads the reference's past {}:{} and {} ticks on, the most its refusals explain",
                    observable.ms(),
                    observable.counter(),
                    lead.ticks()
                ),
                None => {
                    "the Rust clock stands apart from the reference's, and no refusal explains it"
                        .to_string()
                }
            },
        };
        writeln!(
            formatter,
            "seed {} step {}: {heading}",
            self.seed, self.step
        )?;

        let steps = self.prefix.len() - 1;
        let shown = match self.shrinking {
            Shrinking::NotShrunk => format!("the {steps} steps run"),
            Shrinking::Shrunk { from, elapsed } => format!(
                "the shortest prefix that still disagrees, {steps} of the {from} steps run (shrunk in {} ms)",
                elapsed.as_millis()
            ),
            Shrinking::Stopped { from, after } => format!(
                "a prefix that still disagrees, {steps} of the {from} steps run (shrinking stopped after {} ms)",
                after.as_millis()
            ),
        };
        writeln!(
            formatter,
            "{shown}, each step followed by a dump and digests:"
        )?;
        for step in &self.prefix {
            writeln!(formatter, "{}", Canonical::new(&step.line()).as_str())?;
        }
        writeln!(formatter, "the reference answers:")?;
        writeln!(formatter, "{}", Canonical::new(&self.reference).as_str())?;
        writeln!(formatter, "the Rust server answers:")?;
        write!(formatter, "{}", Canonical::new(&self.rust).as_str())
    }
}

impl Ran {
    // A step's outcomes: its status or its result, each result of a push, each page of a pull, each live event,
    // and each text a change frame carries merged.
    pub fn count(&mut self, step: &Step, answer: &Json) {
        let response = answer.get("response");
        let body = response.and_then(|response| response.get("body"));
        let status = response.and_then(|response| response.get("status"));
        let results = body.and_then(|body| body.get("results")).and_then(Json::as_array);
        let pages = body.and_then(|body| body.get("pages")).and_then(Json::as_array);
        let error = body.and_then(|body| body.get("error")).and_then(Json::as_str);
        let live = answer.get("live").and_then(Json::as_array).unwrap_or_default();

        let mut outcomes = Vec::new();
        if let Some(status) = status {
            outcomes.push(format!("{} {}", step.op(), Canonical::new(status).as_str()));
        }
        if let Some(error) = error {
            outcomes.push(format!("{} {error}", step.op()));
        }
        let result = answer.get("result").into_iter();
        for result in results.unwrap_or_default().iter().chain(result) {
            let s = result.get("s").and_then(Json::as_str).unwrap_or("null");
            let code = result.get("code").and_then(Json::as_str).unwrap_or_default();
            outcomes.push(format!("{} {s} {code}", step.op()).trim_end().to_string());
            if result.get("write").is_some() {
                outcomes.push(format!("{} {s} with a write map", step.op()));
            }
            if result.get("detail").and_then(|detail| detail.get("windmillKit")).is_some() {
                outcomes.push(format!("{} {s} with a scoped receipt", step.op()));
            }
        }
        for page in pages.unwrap_or_default() {
            let kind = page.get("kind").and_then(Json::as_str).unwrap_or_default();
            outcomes.push(format!("{} page {kind}", step.op()));
        }
        for event in live {
            let Some(frame) = event.get("frame") else {
                outcomes.push("live death".to_string());
                continue;
            };
            outcomes.push("live change".to_string());

            let rows = frame.get("rows").and_then(Json::as_array).unwrap_or_default();
            let texts = rows.iter().filter_map(|row| row.get("x")).filter_map(Json::as_object);
            for (_, text) in texts.flat_map(Object::members) {
                if text.get("merged").and_then(Json::as_bool) == Some(true) {
                    outcomes.push("text merged".to_string());
                }
            }
        }

        for outcome in outcomes {
            self.note(&outcome);
        }
    }

    pub fn note(&mut self, outcome: &str) {
        *self.outcomes.entry(outcome.to_string()).or_default() += 1;
    }

    pub fn outcomes(&self) -> &BTreeMap<String, usize> {
        &self.outcomes
    }

    pub fn merge(mut self, other: Ran) -> Self {
        for (outcome, count) in other.outcomes {
            *self.outcomes.entry(outcome).or_default() += count;
        }
        self
    }
}

impl Dumped {
    fn new(answer: &Json) -> Self {
        let state = answer.get("state").and_then(Json::as_object);
        let clock = state.and_then(|state| state.get("clock"));
        let clock = clock.and_then(|clock| {
            let clock = StateObject::new("state.clock", clock).ok()?;
            ServerState::<MemoryProbeTables>::decode_clock(clock).ok()
        });

        let rest = match state {
            Some(state) => {
                let members = state.members().iter().filter(|(name, _)| &**name != "clock");
                let members: BTreeMap<Box<str>, Json> = members.cloned().collect();
                let rest =
                    BTreeMap::from([(Box::from("state"), Json::Object(Object::new(members)))]);
                Canonical::new(&Json::Object(Object::new(rest)))
            }
            None => Canonical::new(answer),
        };
        Self { clock, rest }
    }
}

#[cfg(test)]
mod tests {
    use sync_memory::store::finished;

    use super::*;
    use crate::differential::step::Served;
    use crate::probe::load_probe_registry;

    // A server whose answers follow the hellos sent since its seed: the Rust one answers the hello at 4000 otherwise
    // once one at 2000 came before it, and holds otherwise while its first hello came at 3000.
    struct Scripted {
        rust: bool,
        hellos: Vec<u64>,
    }

    impl DifferentialServer for Scripted {
        async fn answer(&mut self, step: &Step) -> Result<Json, ServerFault> {
            let answer = match step {
                Step::Seed { .. } => {
                    self.hellos.clear();
                    r#"{"op": "seed"}"#.to_string()
                }
                Step::Hello { .. } => {
                    let at = step.server_now().unwrap();
                    let otherwise = self.rust && at == 4_000 && self.hellos.contains(&2_000);
                    self.hellos.push(at);
                    format!(r#"{{"op": "hello", "otherwise": {otherwise}}}"#)
                }
                Step::Dump => {
                    let otherwise = self.rust && self.hellos.first() == Some(&3_000);
                    format!(r#"{{"op": "dump", "state": {{"otherwise": {otherwise}}}}}"#)
                }
                Step::Digests => r#"{"op": "digests"}"#.to_string(),
                Step::Push { .. } | Step::Call { .. } | Step::Pull { .. } => {
                    unreachable!("the script sends hellos only")
                }
            };
            Ok(Json::parse(answer.as_bytes()).unwrap())
        }

        async fn finish(&mut self) -> Result<(), ServerFault> {
            Ok(())
        }
    }

    #[test]
    fn a_failure_shrinks_to_the_fewest_steps_that_disagree_the_same_way_until_its_time_runs_out() {
        let hello = |at: u64| Step::Hello {
            served: Served::new(Some("A"), at),
        };
        let prefix = [
            Step::Seed { state: Json::Null },
            hello(1_000),
            hello(2_000),
            hello(3_000),
            hello(4_000),
        ];
        let scripted = |rust: bool| Scripted {
            rust,
            hellos: Vec::new(),
        };
        let registry = load_probe_registry().unwrap();
        let mut shrinking = Differential::new(scripted(false), scripted(true), registry.clone());
        let mut stopping = Differential::new(scripted(false), scripted(true), registry)
            .with_shrinking(Duration::ZERO);

        let Err(Stopped::Disagreed(found)) = finished(shrinking.replay(1, &prefix)) else {
            panic!("the scripted Rust server answers the hello at 4000 otherwise");
        };
        let shrunk = finished(shrinking.shrink(*found.clone()));
        let stopped = finished(stopping.shrink(*found));

        let times: Vec<Option<u64>> = shrunk.prefix().iter().map(Step::server_now).collect();
        assert_eq!(
            (shrunk.step(), shrunk.compared(), times),
            (2, Compared::Answer, vec![None, Some(2_000), Some(4_000)])
        );
        let Shrinking::Shrunk { from, .. } = shrunk.shrinking() else {
            panic!("a run shrinks within its minute");
        };
        assert_eq!(from, 4);

        let shown = stopped.to_string();
        let heading: Vec<&str> = shown.lines().take(2).collect();
        assert_eq!(
            heading,
            [
                "seed 1 step 4: the servers answer it otherwise",
                "a prefix that still disagrees, 4 of the 4 steps run (shrinking stopped after 0 ms), each step \
                 followed by a dump and digests:"
            ]
        );
    }

    #[test]
    fn a_refused_admission_lets_the_rust_clock_lead_only_as_far_as_its_step_explains() {
        let registry = load_probe_registry().unwrap();
        let held = Json::parse(
            br#"{"replicas": {"rp_000000000000000000000000000000a1": {"account": "A", "lastN": 2}},
                 "requests": {"A": [{"requestId": "req-1"}]},
                 "rows": {
                     "acct:A/probe": [{"t": "card", "id": "card0001", "f": {"title": ["Hi", "6000:4:r_aaaaaaaaaaaa"]}}],
                     "acct:B/probe": [{"t": "card", "id": "card0001", "f": {"title": ["Hi", "9000:0:r_bbbbbbbbbbbb"]}}]
                 }}"#,
        )
        .unwrap();
        let push = Step::Push {
            served: Served::new(Some("A"), 5_000),
            request: Json::parse(
                br#"{"replica": "rp_000000000000000000000000000000a1", "account": "A", "ackThrough": 0,
                     "intents": [{"n": 2, "scope": "self/probe", "d": [{"t": "card", "id": "card0001",
                         "f": {"title": ["Re", "5500:0:r_aaaaaaaaaaaa"]}}]},
                                 {"n": 3, "scope": "self/probe", "d": [{"t": "card", "id": "card0001",
                         "f": {"title": ["Ho", "7000:0:r_aaaaaaaaaaaa"]}}]},
                                 {"n": 4, "scope": "self/probe", "d": [{"t": "card", "id": "card0002",
                         "f": {"title": ["Far", "900000:0:r_aaaaaaaaaaaa"]}}]}]}"#,
            )
            .unwrap(),
        };
        let call = |request_id: &str| Step::Call {
            account: "A".to_string(),
            request_id: Some(request_id.to_string()),
            tool: "probe.fuzz".to_string(),
            args: Json::parse(br#"{"k": 1}"#).unwrap(),
            intents: vec![
                Json::parse(
                    br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001",
                         "f": {"title": ["Call", "8000:0:srv"]}}]}"#,
                )
                .unwrap(),
            ],
            server_now: 5_000,
        };
        let pushed = |results: &str| {
            let answer =
                format!(r#"{{"op": "push", "response": {{"body": {{"results": {results}}}}}}}"#);
            let answer = Json::parse(answer.as_bytes()).unwrap();
            ClockLead::default().opened_by(&push, &answer, &held, &registry)
        };
        let called = |request_id: &str, result: &str| {
            let answer = format!(r#"{{"op": "call", "result": {result}}}"#);
            let answer = Json::parse(answer.as_bytes()).unwrap();
            ClockLead::default().opened_by(&call(request_id), &answer, &held, &registry)
        };
        let clock = |ms: u64, counter: u32| ServerClock::new(ms, counter).unwrap();

        let resent = pushed(r#"[{"n": 2, "s": "refused", "code": "cap"}]"#);
        let admitted = pushed(r#"[{"n": 3, "s": "ok"}]"#);
        let skewed = pushed(r#"[{"n": 3, "s": "refused", "code": "clock-skew"}]"#);
        let called_again = called("req-1", r#"{"s": "refused", "code": "cap"}"#);
        let called_ok = called("req-2", r#"{"s": "ok"}"#);
        let capped = pushed(
            r#"[{"n": 3, "s": "refused", "code": "cap"}, {"n": 4, "s": "refused", "code": "clock-skew"}]"#,
        );
        let both_capped = pushed(
            r#"[{"n": 3, "s": "refused", "code": "cap"}, {"n": 4, "s": "refused", "code": "cap"}]"#,
        );
        let far = pushed(r#"[{"n": 4, "s": "refused", "code": "cap"}]"#);
        let called_capped = called("req-2", r#"{"s": "refused", "code": "cap"}"#);

        assert_eq!(
            [resent, admitted, skewed, called_again, called_ok]
                .map(|lead| lead.admits(clock(5_000, 0), clock(1_000, 0))),
            [false, false, false, false, false]
        );
        assert_eq!(
            [
                capped.admits(clock(7_000, 2), clock(1_000, 0)),
                capped.admits(clock(7_000, 3), clock(1_000, 0)),
                capped.admits(clock(8_000, 0), clock(7_000, 0)),
                capped.admits(clock(7_500, 1), clock(7_500, 0)),
                capped.admits(clock(7_500, 3), clock(7_500, 0)),
                capped.admits(clock(1_000, 0), clock(1_000, 1)),
                capped.admits(clock(5_000, 0), clock(5_000, 0)),
            ],
            [true, false, false, true, false, false, false]
        );
        assert_eq!(
            [
                both_capped.admits(clock(7_000, 4), clock(1_000, 0)),
                both_capped.admits(clock(7_000, 5), clock(1_000, 0)),
                far.admits(clock(6_000, 6), clock(1_000, 0)),
                far.admits(clock(900_000, 0), clock(1_000, 0)),
                far.admits(clock(9_000, 0), clock(1_000, 0)),
                called_capped.admits(clock(8_000, 2), clock(1_000, 0)),
                called_capped.admits(clock(8_000, 3), clock(1_000, 0)),
            ],
            [true, false, true, false, false, true, false]
        );

        let lead = Compared::Clock { lead: capped };
        let disagreement =
            Disagreement::new(1, 1, lead, vec![push.clone()], Json::Null, Json::Null);
        assert_eq!(
            disagreement.to_string().lines().next(),
            Some(
                "seed 1 step 1: the Rust clock leads the reference's past 7000:0 and 2 ticks on, the most its \
                 refusals explain"
            )
        );
    }
}
