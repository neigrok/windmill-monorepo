use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, Instant};
use std::vec;

use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;

use crate::differential::generator::Generator;
use crate::differential::server::DifferentialServer;
use crate::differential::step::Step;
use crate::errors::ServerFault;

// The reference and a Rust server run step by step over one seed's steps. After each step both answer it, dump
// all they hold and sum their digests, and every answer compares byte for byte, the clocks too: both keep a
// refused admission's ticks. The first step answered otherwise ends the run, and the steps up to it shrink to the
// fewest that still disagree.
pub struct Differential<R, S> {
    reference: R,
    rust: S,
    shrinking: Duration,
}

// Where a run's steps come from: drawn over what the servers hold, or a failure's steps sent again.
pub enum Steps {
    Drawn {
        generator: Generator,
        left: usize,
    },
    Replayed {
        seed: Step,
        steps: vec::IntoIter<Step>,
    },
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
    Clock,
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

// A dump's clock and everything else it holds, each as one text, so that a failure names a clock that stands apart.
struct Dumped {
    clock: Canonical,
    rest: Canonical,
}

impl<R, S> Differential<R, S> {
    pub const SHRINKING: Duration = Duration::from_secs(60);

    // A failure shrinks for `SHRINKING`.
    pub fn new(reference: R, rust: S) -> Self {
        Self {
            reference,
            rust,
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

        self.exchange(seed, 0, &sent).await?;
        let Some(Step::Seed { state }) = sent.first() else {
            unreachable!("a run starts from a seed");
        };
        let mut held = state.clone();

        while let Some(step) = steps.next(&held) {
            let number = sent.len();
            sent.push(step.clone());
            let answer = self.exchange(seed, number, &sent).await?;
            steps.observe(&step, &answer);
            ran.count(&step, &answer);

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
            if rust.clock != reference.clock {
                let disagreement = Disagreement::new(
                    seed,
                    number,
                    Compared::Clock,
                    sent,
                    reference_dump,
                    rust_dump,
                );
                return Err(Stopped::Disagreed(Box::new(disagreement)));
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

    // The next step over the state `held`; none once the steps are done.
    pub fn next(&mut self, held: &Json) -> Option<Step> {
        match self {
            Self::Drawn { generator, left } => {
                *left = left.checked_sub(1)?;
                Some(generator.next(held))
            }
            Self::Replayed { steps, .. } => steps.next(),
        }
    }

    pub fn observe(&mut self, step: &Step, answer: &Json) {
        match self {
            Self::Drawn { generator, .. } => generator.observe(step, answer),
            Self::Replayed { .. } => {}
        }
    }
}

impl Compared {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Answer => "answer",
            Self::State => "state",
            Self::Clock => "clock",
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
            Compared::Answer => "the servers answer it otherwise",
            Compared::State => "the servers hold otherwise after it",
            Compared::Clock => "the servers' clocks stand apart after it",
            Compared::Digests => "the servers sum their digests otherwise after it",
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
    // A step's outcomes: status, results and retries, pages, live events, merged texts, runs ended with no start.
    pub fn count(&mut self, step: &Step, answer: &Json) {
        let response = answer.get("response");
        let body = response.and_then(|response| response.get("body"));
        let status = response.and_then(|response| response.get("status"));
        let results = body.and_then(|body| body.get("results")).and_then(Json::as_array);
        let pages = body.and_then(|body| body.get("pages")).and_then(Json::as_array);
        let error = body.and_then(|body| body.get("error")).and_then(Json::as_str);
        let retry = body.and_then(|body| body.get("retry"));
        let retry_n = retry
            .and_then(|retry| retry.get("n"))
            .and_then(Json::as_number)
            .and_then(Number::safe_count);
        let last_n = body
            .and_then(|body| body.get("lastN"))
            .and_then(Json::as_number)
            .and_then(Number::safe_count);
        let live = answer.get("live").and_then(Json::as_array).unwrap_or_default();

        let mut outcomes = Vec::new();
        if let Some(status) = status {
            outcomes.push(format!("{} {}", step.op(), Canonical::new(status).as_str()));
        }
        if let Some(error) = error {
            outcomes.push(format!("{} {error}", step.op()));
        }
        if retry.is_some() {
            outcomes.push(format!("{} retry", step.op()));
        }
        if retry_n.zip(last_n).is_some_and(|(retry_n, last_n)| retry_n <= last_n) {
            outcomes.push(format!("{} retry of a stored n", step.op()));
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

            // Only a run a restore created, or a push wrote, without `startedAt` ends with no start.
            let runs = rows.iter().filter(|row| row.get("t").and_then(Json::as_str) == Some("run"));
            for fields in runs.filter_map(|run| run.get("f")) {
                if fields.get("endedAt").is_some() && fields.get("startedAt").is_none() {
                    outcomes.push("live run ended with no start".to_string());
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
        let clock = state.and_then(|state| state.get("clock")).unwrap_or(&Json::Null);
        let clock = Canonical::new(clock);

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

    // A server whose answers follow the hellos sent since its seed: the Rust one answers the hello at 4000 otherwise
    // once one at 2000 came before it, and holds otherwise while its first hello came at 3000. One whose check
    // fails fails it once the run's steps are done.
    struct Scripted {
        rust: bool,
        hellos: Vec<u64>,
        check_fails: bool,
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
            if self.check_fails {
                let reason = "store's dump does not seed it again as it is";
                return Err(ServerFault::new("Rust server", reason));
            }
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
            hello(3_500),
            hello(4_000),
        ];
        let scripted = |rust: bool| Scripted {
            rust,
            hellos: Vec::new(),
            check_fails: false,
        };
        let mut shrinking = Differential::new(scripted(false), scripted(true));
        let mut stopping =
            Differential::new(scripted(false), scripted(true)).with_shrinking(Duration::ZERO);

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
        assert_eq!(from, 5);

        let shown = stopped.to_string();
        let heading: Vec<&str> = shown.lines().take(2).collect();
        assert_eq!(
            heading,
            [
                "seed 1 step 5: the servers answer it otherwise",
                "a prefix that still disagrees, 5 of the 5 steps run (shrinking stopped after 0 ms), each step \
                 followed by a dump and digests:"
            ]
        );
    }

    #[test]
    fn a_check_failed_after_the_last_step_stops_the_run_at_that_step() {
        let reference = Scripted {
            rust: false,
            hellos: Vec::new(),
            check_fails: false,
        };
        let rust = Scripted {
            rust: true,
            hellos: Vec::new(),
            check_fails: true,
        };
        let mut differential = Differential::new(reference, rust);

        let hello = |at: u64| Step::Hello {
            served: Served::new(Some("A"), at),
        };
        let prefix = [Step::Seed { state: Json::Null }, hello(1_000), hello(2_000)];
        let stopped = finished(differential.replay(2, &prefix));

        assert_eq!(
            stopped.map_err(|stopped| stopped.to_string()),
            Err(
                "seed 2 step 2: the Rust server store's dump does not seed it again as it is"
                    .to_string()
            )
        );
    }
}
