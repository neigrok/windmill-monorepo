use std::collections::BTreeMap;

use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::number::Number;

use crate::errors::CopyError;
use crate::links::SourceLinks;
use crate::pulls::PulledScopes;
use crate::source::UnstampedColumn;

// The steps of a copy, in the order it takes them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Open,
    Read,
    Prove,
    Map,
    Write,
    Verify,
    Commit,
}

impl Step {
    pub fn name(self) -> &'static str {
        match self {
            Step::Open => "open",
            Step::Read => "read",
            Step::Prove => "prove",
            Step::Map => "map",
            Step::Write => "write",
            Step::Verify => "verify",
            Step::Commit => "commit",
        }
    }
}

// One copy's account of itself, in scopes, types, ids, counts, digests and rules, never a record's value.
#[derive(Default)]
pub struct CopyReport {
    step: Step,
    error: Option<(&'static str, String)>,
    unstamped: Object,
    links: Object,
    scopes: Object,
}

impl CopyReport {
    pub fn new() -> CopyReport {
        CopyReport::default()
    }

    pub fn enter(&mut self, step: Step) {
        self.step = step;
    }

    // Tells how many values of each column the copy leaves behind for want of a stamp.
    pub fn tell_unstamped(&mut self, columns: &[UnstampedColumn]) {
        let counted = columns.iter().map(|column| {
            let values = Json::Number(Number::count(column.values()));
            (column.place(), values)
        });
        self.unstamped = Object::new(counted.collect());
    }

    // Tells how many links to a workout and to a log the source holds, and how many workouts those froze.
    pub fn tell_links(&mut self, links: &SourceLinks) {
        let counts = [
            ("workout", links.workout_count()),
            ("log", links.log_count()),
            ("frozenWorkout", links.frozen_count()),
        ];
        let counted = counts.map(|(kind, count)| {
            let count = Json::Number(Number::count(count as u64));
            (kind.into(), count)
        });
        self.links = Object::new(BTreeMap::from(counted));
    }

    // Tells the head and the counts of every scope the pulls were proven by.
    pub fn prove(&mut self, pulled: &PulledScopes) {
        let counts = pulled.counts();
        let mut scopes = BTreeMap::new();
        for (key, scope) in pulled.scopes() {
            let proven = ObjectBuilder::new()
                .count("seq", scope.seq().get())
                .str("digest", &scope.digest().to_string())
                .json("types", counts.scope_json(key))
                .object();
            scopes.insert(key.as_str().into(), proven);
        }
        self.scopes = Object::new(scopes);
    }

    // Stopped at the step it was in, by the error the copy ends with.
    pub fn stop(&mut self, error: &CopyError) {
        self.error = Some((error.code(), error.to_string()));
    }

    // How the copy ended, told once it has.
    pub fn outcome(&self) -> &'static str {
        match self.error {
            Some(_) => "stopped",
            None => "committed",
        }
    }

    pub fn to_json(&self) -> Json {
        let report = ObjectBuilder::new()
            .str("outcome", self.outcome())
            .str("step", self.step.name())
            .json("unstamped", Json::Object(self.unstamped.clone()))
            .json("links", Json::Object(self.links.clone()))
            .json("scopes", Json::Object(self.scopes.clone()));

        let Some((code, text)) = &self.error else {
            return report.object();
        };
        let error = ObjectBuilder::new().str("code", code).str("text", text).object();
        report.json("error", error).object()
    }
}
