use sync_core::json::{Json, ObjectBuilder};

use crate::errors::CopyError;
use crate::pulls::PulledScopes;

// Whether a copy keeps what it wrote, or rolls it back once every check has passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Copy,
    Rehearsal,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Copy => "copy",
            Mode::Rehearsal => "rehearsal",
        }
    }
}

// The steps of a copy, in the order it takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Read,
    Prove,
    Map,
    Write,
    Verify,
    End,
}

impl Step {
    pub fn name(self) -> &'static str {
        match self {
            Step::Read => "read",
            Step::Prove => "prove",
            Step::Map => "map",
            Step::Write => "write",
            Step::Verify => "verify",
            Step::End => "end",
        }
    }
}

// One copy's account of itself, in scopes, types, ids, counts, digests and rules, never a record's value.
pub struct CopyReport {
    mode: Mode,
    step: Step,
    error: Option<(&'static str, String)>,
    scopes: Json,
}

impl CopyReport {
    pub fn new(mode: Mode) -> CopyReport {
        CopyReport {
            mode,
            step: Step::Read,
            error: None,
            scopes: ObjectBuilder::new().object(),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn enter(&mut self, step: Step) {
        self.step = step;
    }

    // Tells the head and the counts of every scope the pulls were proven by.
    pub fn prove(&mut self, pulled: &PulledScopes) {
        let counts = pulled.counts();
        let mut scopes = ObjectBuilder::new();
        for (key, scope) in pulled.scopes() {
            let proven = ObjectBuilder::new()
                .count("seq", scope.seq().get())
                .str("digest", &scope.digest().to_string())
                .json("types", counts.scope_json(key))
                .object();
            scopes = scopes.json(key.as_str(), proven);
        }
        self.scopes = scopes.object();
    }

    // Stopped at the step it was in, by the error the copy ends with.
    pub fn stop(&mut self, error: &CopyError) {
        self.error = Some((error.code(), error.to_string()));
    }

    // How the copy ended, told once it has.
    pub fn outcome(&self) -> &'static str {
        match (&self.error, self.mode) {
            (Some(_), Mode::Copy | Mode::Rehearsal) => "stopped",
            (None, Mode::Copy) => "committed",
            (None, Mode::Rehearsal) => "rehearsed",
        }
    }

    pub fn to_json(&self) -> Json {
        let report = ObjectBuilder::new()
            .str("mode", self.mode.name())
            .str("outcome", self.outcome())
            .str("step", self.step.name())
            .json("scopes", self.scopes.clone());

        let Some((code, text)) = &self.error else {
            return report.object();
        };
        let error = ObjectBuilder::new().str("code", code).str("text", text).object();
        report.json("error", error).object()
    }
}
