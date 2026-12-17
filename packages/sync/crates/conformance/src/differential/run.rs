use std::collections::BTreeMap;
use std::fmt;

use sync_core::clock::ServerClock;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_memory::state::{ServerState, StateObject};
use sync_probe::memory::MemoryProbeTables;

use crate::differential::generator::Generator;
use crate::differential::server::DifferentialServer;
use crate::differential::step::Step;

// The reference and a Rust server run step by step over one seed's steps. After each step both answer it, dump
// all they hold and sum their digests, and every answer compares byte for byte, but a clock: a refused admission
// may have advanced the Rust server's where the reference's stays, so after a refusal it compares as ahead or
// equal until the two meet again. The first step answered otherwise ends the run.
pub struct Differential<R, S> {
    reference: R,
    rust: S,
}

// The step of a seed the servers answered otherwise: every line sent up to it, each a step of the protocol,
// what was compared, and both answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Disagreement {
    seed: u64,
    step: usize,
    compared: &'static str,
    lines: Vec<Json>,
    reference: Json,
    rust: Json,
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

impl<R: DifferentialServer, S: DifferentialServer> Differential<R, S> {
    pub fn new(reference: R, rust: S) -> Self {
        Self { reference, rust }
    }

    pub async fn run(&mut self, seed: u64, step_count: usize) -> Result<Ran, Disagreement> {
        let mut generator = Generator::new(seed);
        let mut lines = Vec::new();
        let mut ran = Ran::default();

        let seeded = generator.seed();
        let Step::Seed { state } = &seeded else {
            unreachable!("a run starts from a seed");
        };
        let mut held = state.clone();
        let mut clock_may_lead = false;
        let mut clock_floor = None;
        self.exchange(seed, 0, "answer", seeded.line(), &mut lines).await?;

        for number in 1..=step_count {
            let step = generator.next(&held, clock_floor);
            let answer = self.exchange(seed, number, "answer", step.line(), &mut lines).await?;
            generator.observe(&step, &answer);
            ran.count(&step, &answer);
            clock_may_lead |= Canonical::new(&answer).as_str().contains(r#""s":"refused""#);

            let line = Step::Dump.line();
            let reference_dump = self.reference.answer(&line).await;
            let rust_dump = self.rust.answer(&line).await;
            lines.push(line);

            let reference = Dumped::new(&reference_dump);
            let rust = Dumped::new(&rust_dump);
            if !rust.agrees(&reference, clock_may_lead) {
                return Err(Disagreement::new(
                    seed,
                    number,
                    "state",
                    lines,
                    reference_dump,
                    rust_dump,
                ));
            }
            clock_floor = rust.clock_past(&reference);
            clock_may_lead &= clock_floor.is_some();
            if clock_floor.is_some() {
                ran.note("the Rust clock ahead after a refusal");
            }
            held = reference_dump.get("state").cloned().unwrap_or(Json::Null);

            self.exchange(seed, number, "digests", Step::Digests.line(), &mut lines).await?;
        }
        Ok(ran)
    }

    // A line both servers answer, the reference first: its answer, or the disagreement of two.
    async fn exchange(
        &mut self,
        seed: u64,
        step: usize,
        compared: &'static str,
        line: Json,
        lines: &mut Vec<Json>,
    ) -> Result<Json, Disagreement> {
        let reference = self.reference.answer(&line).await;
        let rust = self.rust.answer(&line).await;
        lines.push(line);

        if Canonical::new(&reference) != Canonical::new(&rust) {
            return Err(Disagreement::new(
                seed,
                step,
                compared,
                lines.clone(),
                reference,
                rust,
            ));
        }
        Ok(reference)
    }
}

impl Disagreement {
    pub fn new(
        seed: u64,
        step: usize,
        compared: &'static str,
        lines: Vec<Json>,
        reference: Json,
        rust: Json,
    ) -> Self {
        Self {
            seed,
            step,
            compared,
            lines,
            reference,
            rust,
        }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn step(&self) -> usize {
        self.step
    }

    pub fn compared(&self) -> &'static str {
        self.compared
    }

    pub fn lines(&self) -> &[Json] {
        &self.lines
    }

    pub fn reference(&self) -> &Json {
        &self.reference
    }

    pub fn rust(&self) -> &Json {
        &self.rust
    }
}

impl fmt::Display for Disagreement {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            formatter,
            "seed {} step {}: the servers answer the {} otherwise",
            self.seed, self.step, self.compared
        )?;
        writeln!(formatter, "the lines sent, the last answered otherwise:")?;
        for line in &self.lines {
            writeln!(formatter, "{}", Canonical::new(line).as_str())?;
        }
        writeln!(formatter, "the reference answers:")?;
        writeln!(formatter, "{}", Canonical::new(&self.reference).as_str())?;
        writeln!(formatter, "the Rust server answers:")?;
        write!(formatter, "{}", Canonical::new(&self.rust).as_str())
    }
}

impl Ran {
    // A step's outcomes: its status or its result, each result of a push, each page of a pull.
    pub fn count(&mut self, step: &Step, answer: &Json) {
        let response = answer.get("response");
        let body = response.and_then(|response| response.get("body"));
        let status = response.and_then(|response| response.get("status"));
        let results = body.and_then(|body| body.get("results")).and_then(Json::as_array);
        let pages = body.and_then(|body| body.get("pages")).and_then(Json::as_array);
        let error = body.and_then(|body| body.get("error")).and_then(Json::as_str);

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
        }
        for page in pages.unwrap_or_default() {
            let kind = page.get("kind").and_then(Json::as_str).unwrap_or_default();
            outcomes.push(format!("{} page {kind}", step.op()));
        }
        for event in answer.get("live").and_then(Json::as_array).unwrap_or_default() {
            let kind = if event.get("dead").is_some() {
                "death"
            } else {
                "change"
            };
            outcomes.push(format!("live {kind}"));
        }
        if Canonical::new(answer).as_str().contains(r#""merged":true"#) {
            outcomes.push("text merged".to_string());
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

    // Equal to the reference's dump, but for a clock ahead of the reference's where it may lead.
    fn agrees(&self, reference: &Dumped, clock_may_lead: bool) -> bool {
        if self.rest != reference.rest {
            return false;
        }
        self.clock == reference.clock || clock_may_lead && self.clock_past(reference).is_some()
    }

    // The ms of its clock where it is ahead of the reference's.
    fn clock_past(&self, reference: &Dumped) -> Option<u64> {
        let (Some(clock), Some(other)) = (self.clock, reference.clock) else {
            return None;
        };
        let ahead = (clock.ms(), clock.counter()) > (other.ms(), other.counter());
        ahead.then(|| clock.ms())
    }
}
