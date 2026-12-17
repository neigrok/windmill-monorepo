use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, Instant};
use std::vec;

use sync_core::clock::ServerClock;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::stamp::Stamp;
use sync_memory::state::{ServerState, StateObject};
use sync_probe::memory::MemoryProbeTables;

use crate::differential::generator::Generator;
use crate::differential::held::Held;
use crate::differential::server::DifferentialServer;
use crate::differential::step::Step;
use crate::errors::ServerFault;

// The reference and a Rust server run step by step over one seed's steps. After each step both answer it, dump
// all they hold and sum their digests, and every answer compares byte for byte, but a clock (`ClockLead`). The
// first step answered otherwise ends the run, and the steps up to it shrink to the fewest that still disagree.
pub struct Differential<R, S> {
    reference: R,
    rust: S,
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
// a refusal back. It may lead only after a step that refused an intent it admitted, and only as far as the
// greatest ms that refusal can have observed or ticked at: the step's serverNow, a stamp its line carries, or a
// stamp a row it locked holds. While the ms are equal, the Rust counter may lead by the ticks the refused
// passes took; past the reference's ms, its counter is what its last tick or observed stamp left. The lead
// ends when the two clocks meet again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockLead {
    greatest_ms: Option<u64>,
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

// The step of a seed the servers answered otherwise: the shortest prefix of its steps found to disagree still,
// the seed's state first, what was compared at its last step, and both answers there.
#[derive(Clone, Debug, PartialEq)]
pub struct Disagreement {
    seed: u64,
    step: usize,
    steps_run: usize,
    compared: Compared,
    prefix: Vec<Step>,
    shrinking: Option<Duration>,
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

impl<R, S> Differential<R, S> {
    pub const SHRINKING: Duration = Duration::from_secs(60);

    pub fn new(reference: R, rust: S) -> Self {
        Self { reference, rust }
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

    // Drops runs of steps, halving their length, as long as what is left still disagrees, until `SHRINKING`
    // has passed. The seed's state is never dropped.
    pub async fn shrink(&mut self, disagreement: Disagreement) -> Disagreement {
        let started = Instant::now();
        let mut shortest = disagreement;
        let mut length = shortest.prefix.len() / 2;

        while length > 0 {
            let mut at = 1;
            while at < shortest.prefix.len() {
                if started.elapsed() > Self::SHRINKING {
                    return shortest;
                }

                let mut candidate = shortest.prefix.clone();
                candidate.drain(at..(at + length).min(candidate.len()));
                match self.replay(shortest.seed, &candidate).await {
                    Err(Stopped::Disagreed(found)) => shortest = shortest.shortened(*found),
                    Ok(_) | Err(Stopped::Faulted { .. }) => at += length,
                }
            }
            length /= 2;
        }
        shortest.shrunk_in(started.elapsed())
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
            lead = lead.opened_by(&step, &answer, &held);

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
    // The lead a step leaves: raised to the greatest ms it explains where its answer refuses an intent it
    // admitted. A push result for an `n` the replica had admitted before, and a call under a request id the state
    // already held, were answered from what was stored and admitted nothing.
    pub fn opened_by(self, step: &Step, answer: &Json, held: &Json) -> Self {
        let refused = |result: &Json| result.get("s").and_then(Json::as_str) == Some("refused");
        let refused_admission = match step {
            Step::Push { request, .. } => {
                let replica = request.get("replica").and_then(Json::as_str).unwrap_or_default();
                let last_n = Held::new(held).last_n(replica);
                let response = answer.get("response");
                let body = response.and_then(|response| response.get("body"));
                let results = body.and_then(|body| body.get("results")).and_then(Json::as_array);
                results.unwrap_or_default().iter().any(|result| {
                    let n = result.get("n").and_then(Json::as_number).and_then(Number::safe_count);
                    refused(result) && n.is_some_and(|n| n > last_n)
                })
            }
            Step::Call {
                account,
                request_id,
                ..
            } => {
                let stored = request_id
                    .as_ref()
                    .is_some_and(|request_id| Held::new(held).holds_request(account, request_id));
                let result = answer.get("result");
                !stored && result.is_some_and(refused)
            }
            Step::Seed { .. }
            | Step::Pull { .. }
            | Step::Hello { .. }
            | Step::Dump
            | Step::Digests => false,
        };
        if !refused_admission {
            return self;
        }

        let rows = held.get("rows").unwrap_or(&Json::Null);
        let explained = [
            step.server_now(),
            Self::greatest_stamp_ms(&step.line()),
            Self::greatest_stamp_ms(rows),
        ];
        let greatest_ms = explained.into_iter().chain([self.greatest_ms]).flatten().max();
        Self { greatest_ms }
    }

    // Whether the Rust clock may stand where it does beside the reference's: ahead of it, by no ms past the lead.
    pub fn admits(&self, rust: ServerClock, reference: ServerClock) -> bool {
        let Some(greatest_ms) = self.greatest_ms else {
            return false;
        };
        let ahead = (rust.ms(), rust.counter()) > (reference.ms(), reference.counter());
        ahead && rust.ms() <= greatest_ms.max(reference.ms())
    }

    pub fn greatest_ms(&self) -> Option<u64> {
        self.greatest_ms
    }

    // The greatest ms of any stamp a value holds, at any depth.
    pub fn greatest_stamp_ms(value: &Json) -> Option<u64> {
        let mut greatest = None;
        let mut unvisited = vec![value];
        while let Some(value) = unvisited.pop() {
            match value {
                Json::String(text) => {
                    let ms = Stamp::parse(text).ok().map(|stamp| stamp.ms());
                    greatest = greatest.max(ms);
                }
                Json::Array(items) => unvisited.extend(items.iter()),
                Json::Object(object) => {
                    unvisited.extend(object.members().iter().map(|(_, value)| value));
                }
                Json::Null | Json::Bool(_) | Json::Number(_) => {}
            }
        }
        greatest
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
            steps_run: prefix.len() - 1,
            compared,
            prefix,
            shrinking: None,
            reference,
            rust,
        }
    }

    // The same failure, shown by a shorter prefix that disagrees still.
    pub fn shortened(self, shorter: Disagreement) -> Self {
        Self {
            compared: shorter.compared,
            prefix: shorter.prefix,
            reference: shorter.reference,
            rust: shorter.rust,
            ..self
        }
    }

    // Shrunk as far as dropping steps goes, in `elapsed`.
    pub fn shrunk_in(self, elapsed: Duration) -> Self {
        Self {
            shrinking: Some(elapsed),
            ..self
        }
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
            Compared::Clock { lead } => match lead.greatest_ms() {
                Some(greatest_ms) => format!(
                    "the Rust clock leads the reference's past {greatest_ms}, the most its refusals explain"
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
        let shrinking = match self.shrinking {
            Some(elapsed) => format!("shrunk in {} ms", elapsed.as_millis()),
            None => format!(
                "shrinking stopped after {} s",
                Differential::<(), ()>::SHRINKING.as_secs()
            ),
        };
        writeln!(
            formatter,
            "the shortest prefix that still disagrees, {steps} of the {} steps run ({shrinking}), each step \
             followed by a dump and digests:",
            self.steps_run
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
    use super::*;
    use crate::differential::step::Served;

    #[test]
    fn a_refused_admission_lets_the_rust_clock_lead_only_as_far_as_its_step_explains() {
        let held = Json::parse(
            br#"{"replicas": {"rp_000000000000000000000000000000a1": {"account": "A", "lastN": 2}},
                 "rows": {"acct:A/probe": [{"t": "card", "id": "card0001", "f": {"title": ["Hi", "6000:0:r_aaaaaaaaaaaa"]}}]}}"#,
        )
        .unwrap();
        let push = Step::Push {
            served: Served::new(Some("A"), 5_000),
            request: Json::parse(
                br#"{"replica": "rp_000000000000000000000000000000a1", "account": "A", "ackThrough": 0,
                     "intents": [{"n": 3, "scope": "self/probe", "d": [{"t": "card", "id": "card0001",
                         "f": {"title": ["Ho", "7000:0:r_aaaaaaaaaaaa"]}}]}]}"#,
            )
            .unwrap(),
        };
        let answered = |results: &str| {
            let answer =
                format!(r#"{{"op": "push", "response": {{"body": {{"results": {results}}}}}}}"#);
            Json::parse(answer.as_bytes()).unwrap()
        };
        let clock = |ms: u64, counter: u32| ServerClock::new(ms, counter).unwrap();

        let resent = ClockLead::default().opened_by(
            &push,
            &answered(r#"[{"n": 2, "s": "refused"}]"#),
            &held,
        );
        let refused = ClockLead::default().opened_by(
            &push,
            &answered(r#"[{"n": 3, "s": "refused"}]"#),
            &held,
        );
        let admitted =
            ClockLead::default().opened_by(&push, &answered(r#"[{"n": 3, "s": "ok"}]"#), &held);

        assert_eq!(
            [resent, admitted].map(|lead| lead.admits(clock(5_000, 0), clock(1_000, 0))),
            [false, false]
        );
        assert_eq!(
            [
                refused.admits(clock(7_000, 0), clock(1_000, 0)),
                refused.admits(clock(1_000, 3), clock(1_000, 1)),
                refused.admits(clock(7_001, 0), clock(1_000, 0)),
                refused.admits(clock(1_000, 0), clock(1_000, 1)),
            ],
            [true, true, false, false]
        );
    }
}
