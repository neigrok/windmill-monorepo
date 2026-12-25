use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

// transcript.jsonl: the world its session starts from, then one step a line, each with the bytes C++ answers.
pub struct Transcript {
    fixture: Fixture,
    steps: Vec<Step>,
}

impl Transcript {
    pub fn new(text: &str) -> Transcript {
        let mut lines = text.lines();
        let opening: FixtureLine = serde_json::from_str(lines.next().unwrap()).unwrap();
        let steps: Vec<Step> = lines.map(|line| serde_json::from_str(line).unwrap()).collect();

        let numbers: Vec<usize> = steps.iter().map(Step::number).collect();
        assert_eq!(
            numbers,
            (0..steps.len()).collect::<Vec<usize>>(),
            "the transcript numbers its steps from 0"
        );

        Transcript {
            fixture: opening.into_fixture(),
            steps,
        }
    }

    pub fn fixture(&self) -> &Fixture {
        &self.fixture
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
}

#[derive(Deserialize)]
struct FixtureLine {
    fixture: Fixture,
}

impl FixtureLine {
    fn into_fixture(self) -> Fixture {
        self.fixture
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Fixture {
    accounts: Vec<FixtureAccount>,
    app_origin: String,
    clock: FixtureClock,
    next_roadmap_id: String,
    roadmaps: Vec<FixtureRoadmap>,
}

impl Fixture {
    pub fn accounts(&self) -> &[FixtureAccount] {
        &self.accounts
    }

    pub fn app_origin(&self) -> &str {
        &self.app_origin
    }

    pub fn clock(&self) -> &FixtureClock {
        &self.clock
    }

    pub fn next_roadmap_id(&self) -> &str {
        &self.next_roadmap_id
    }

    pub fn roadmaps(&self) -> &[FixtureRoadmap] {
        &self.roadmaps
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureAccount {
    id: String,
    name: String,
}

impl FixtureAccount {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FixtureClock {
    now_ms: u64,
    step_ms: u64,
}

impl FixtureClock {
    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    pub fn step_ms(&self) -> u64 {
        self.step_ms
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FixtureRoadmap {
    created_at: u64,
    id: String,
    owner: String,
    removed_kinds: Vec<String>,
    seq: u64,
    title: String,
}

impl FixtureRoadmap {
    pub fn created_at(&self) -> u64 {
        self.created_at
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn removed_kinds(&self) -> &[String] {
        &self.removed_kinds
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn title(&self) -> &str {
        &self.title
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    step: usize,
    caller: StepCaller,
    method: String,
    params: Value,
    answer: String,
}

impl Step {
    pub fn number(&self) -> usize {
        self.step
    }

    pub fn caller(&self) -> &StepCaller {
        &self.caller
    }

    pub fn method(&self) -> &str {
        &self.method
    }

    pub fn params(&self) -> &Value {
        &self.params
    }

    pub fn answer(&self) -> &str {
        &self.answer
    }

    // The step as a finding names it: `step 21 (roadmap_get_diagnostics)`, a listing by its method.
    pub fn title(&self) -> String {
        let called = self.params["name"].as_str().unwrap_or(&self.method);
        format!("step {} ({called})", self.step)
    }
}

// Who a call is sent as: an account, and the grants its credential carries as an OAuth scope string.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepCaller {
    account: String,
    scope: String,
}

impl StepCaller {
    pub fn new(account: &str, scope: &str) -> StepCaller {
        StepCaller {
            account: account.to_owned(),
            scope: scope.to_owned(),
        }
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }
}

// The ids of the README's intended changes, each opening its bullet: "- `public-names`: **…".
pub struct IntendedChanges {
    ids: BTreeSet<String>,
}

impl IntendedChanges {
    pub fn new(readme: &str) -> IntendedChanges {
        let heading = "## Intended changes";
        let mut listed = Vec::new();
        let section = readme.lines().skip_while(|line| *line != heading).skip(1);
        for line in section.take_while(|line| !line.starts_with("## ")) {
            let id = line.strip_prefix("- `").and_then(|opened| opened.split_once("`: **"));
            listed.extend(id.map(|(id, _)| id.to_owned()));
        }

        let ids: BTreeSet<String> = listed.iter().cloned().collect();
        assert!(
            !ids.is_empty(),
            "the README lists no change by its id under {heading:?}"
        );
        assert_eq!(
            ids.len(),
            listed.len(),
            "the README gives one id to two changes: {listed:?}"
        );
        IntendedChanges { ids }
    }

    pub fn lists(&self, change: &str) -> bool {
        self.ids.contains(change)
    }
}

// One line of service-answers.jsonl: a step the service answers otherwise on purpose, by which changes, and how.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceAnswer {
    step: usize,
    changes: Vec<String>,
    answer: String,
}

impl ServiceAnswer {
    pub fn step(&self) -> usize {
        self.step
    }

    pub fn changes(&self) -> &[String] {
        &self.changes
    }

    pub fn answer(&self) -> &str {
        &self.answer
    }

    pub fn with_answer(self, answer: &str) -> ServiceAnswer {
        ServiceAnswer {
            answer: answer.to_owned(),
            ..self
        }
    }
}

// service-answers.jsonl, held against what the service answers.
pub struct ServiceAnswers {
    lines: Vec<ServiceAnswer>,
}

impl ServiceAnswers {
    pub fn new(text: &str) -> ServiceAnswers {
        ServiceAnswers {
            lines: text.lines().map(|line| serde_json::from_str(line).unwrap()).collect(),
        }
    }

    pub fn line(&self, step: usize) -> Option<&ServiceAnswer> {
        self.lines.iter().find(|line| line.step() == step)
    }

    // What is wrong with the lines themselves: out of order or twice, past the transcript, or by no change it lists.
    pub fn misnamed(&self, transcript: &Transcript, changes: &IntendedChanges) -> Vec<String> {
        let mut findings = Vec::new();

        let numbers: Vec<usize> = self.lines.iter().map(ServiceAnswer::step).collect();
        if !numbers.is_sorted_by(|step, next| step < next) {
            findings.push(format!(
                "the lines do not name each step once, in order: {numbers:?}"
            ));
        }

        for line in &self.lines {
            let step = line.step();
            if step >= transcript.steps().len() {
                findings.push(format!(
                    "a line names step {step}, past the transcript's end"
                ));
            }
            if line.changes().is_empty() {
                findings.push(format!("the line of step {step} names no change"));
            }
            for change in line.changes().iter().filter(|change| !changes.lists(change)) {
                findings.push(format!(
                    "the line of step {step} names the change {change:?}, which the README does not list"
                ));
            }
        }
        findings
    }

    // Each step answered neither the transcript's bytes without a line, nor its line's with one.
    pub fn departures(&self, transcript: &Transcript, answers: &[String]) -> Vec<String> {
        let mut findings = Vec::new();
        for (step, answer) in transcript.steps().iter().zip(answers) {
            let title = step.title();
            let as_the_transcript = step.answer() == answer;

            match self.line(step.number()) {
                None if as_the_transcript => {}
                None => findings.push(format!(
                    "{title} departs from the transcript, and no line names why, {}",
                    Parting::new("transcript", step.answer(), answer).text()
                )),
                Some(_) if as_the_transcript => findings.push(format!(
                    "{title} answers the transcript's bytes, so its line is stale"
                )),
                Some(line) if line.answer() == answer => {}
                Some(line) => findings.push(format!(
                    "{title} answers neither the transcript nor its line, {}",
                    Parting::new("its line", line.answer(), answer).text()
                )),
            }
        }
        findings
    }
}

// The lines anew over a replay's answers, with what a person judges: each that moved, each step no change explains.
pub struct Regenerated {
    lines: Vec<ServiceAnswer>,
    moved: Vec<String>,
    unnamed: Vec<String>,
}

impl Regenerated {
    pub fn new(lines: &ServiceAnswers, transcript: &Transcript, answers: &[String]) -> Regenerated {
        let mut written = Vec::new();
        let mut moved = Vec::new();
        let mut unnamed = Vec::new();
        for (step, answer) in transcript.steps().iter().zip(answers) {
            let title = step.title();
            let as_the_transcript = step.answer() == answer;
            let from_the_transcript = Parting::new("transcript", step.answer(), answer);

            match lines.line(step.number()).filter(|line| !line.changes().is_empty()) {
                None if as_the_transcript => {}
                None => unnamed.push(format!("{title}, {}", from_the_transcript.text())),
                Some(_) if as_the_transcript => moved.push(format!(
                    "{title} answers the transcript's bytes, so its line is dropped"
                )),
                Some(line) => {
                    if line.answer().is_empty() {
                        moved.push(format!("{title} is new, {}", from_the_transcript.text()));
                    } else if line.answer() != answer {
                        let from_its_line = Parting::new("its line", line.answer(), answer);
                        moved.push(format!("{title}, {}", from_its_line.text()));
                    }
                    written.push(line.clone().with_answer(answer));
                }
            }
        }

        Regenerated {
            lines: written,
            moved,
            unnamed,
        }
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        for line in &self.lines {
            text.push_str(&serde_json::to_string(line).unwrap());
            text.push('\n');
        }
        text
    }

    pub fn report(&self) -> String {
        format!(
            "wrote {} lines; read what follows, then clear WM_REGEN_SERVICE_ANSWERS and run again.\n\
             lines that moved, each to be read against the changes it names: {}\n{}\n\
             steps that depart with no change named, and have no line: {}\n{}",
            self.lines.len(),
            self.moved.len(),
            self.moved.join("\n"),
            self.unnamed.len(),
            self.unnamed.join("\n")
        )
    }
}

// Where the service's answer first parts from the one written, for a person to read.
struct Parting<'a> {
    written_name: &'a str,
    written: &'a str,
    answered: &'a str,
}

impl<'a> Parting<'a> {
    fn new(written_name: &'a str, written: &'a str, answered: &'a str) -> Parting<'a> {
        Parting {
            written_name,
            written,
            answered,
        }
    }

    // An answer is ASCII, so each byte is a character of its own.
    fn text(&self) -> String {
        let shared = self.written.bytes().zip(self.answered.bytes());
        let at = shared.take_while(|(written, answered)| written == answered).count();
        let from = at.saturating_sub(100);
        let shown = |answer: &str| -> String { answer.chars().skip(from).take(200).collect() };

        format!(
            "at byte {at}\n    {}: {}\n    service: {}",
            self.written_name,
            shown(self.written),
            shown(self.answered)
        )
    }
}
