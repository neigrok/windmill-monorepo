use std::collections::BTreeMap;

use echoes::ids::AccountId;
use sync_core::digest::Digest;
use sync_core::json::{Json, Object, ObjectBuilder};

use crate::errors::CopyError;
use crate::import::JournalImport;
use crate::pulls::{PulledScope, PulledScopes};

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

// One copy's account of itself, in scopes, days, counts, sizes, digests and rules, never a word or a rating.
#[derive(Default)]
pub struct CopyReport {
    step: Step,
    error: Option<(&'static str, String)>,
    scopes: Object,
    echo_answers: u64,
}

impl CopyReport {
    pub fn new() -> CopyReport {
        CopyReport::default()
    }

    pub fn enter(&mut self, step: Step) {
        self.step = step;
    }

    // Tells each scope as it was pulled and as it is written, once the pulls are proven and mapped.
    pub fn map(&mut self, pulled: &PulledScopes, kept: &PulledScopes, import: &JournalImport<'_>) {
        let owed_counts = import.owed_counts();
        let mut scopes = BTreeMap::new();
        for (key, scope) in kept.scopes() {
            let pulled_digest = pulled.scopes().get(key).map(PulledScope::digest);
            let pages = scope.rows().keys().filter(|name| name.is_page()).count();
            let owner = key.place().account().map(|owner| AccountId::new(owner.as_str()));
            let owed = owner.and_then(|owner| owed_counts.get(&owner)).copied();

            let written = ObjectBuilder::new()
                .count("seq", scope.seq().get())
                .str(
                    "pulledDigest",
                    &pulled_digest.unwrap_or(Digest::ZERO).to_string(),
                )
                .str("digest", &scope.digest().to_string())
                .count("records", scope.rows().len() as u64)
                .count("pages", pages as u64)
                .count("pagesOwedToEchoes", owed.unwrap_or_default())
                .count("bodyBytes", scope.body_bytes())
                .object();
            scopes.insert(key.as_str().into(), written);
        }

        self.scopes = Object::new(scopes);
        self.echo_answers = import.echoes().accounts().len() as u64;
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
            .json("scopes", Json::Object(self.scopes.clone()))
            .count("echoAnswers", self.echo_answers);

        let Some((code, text)) = &self.error else {
            return report.object();
        };
        let error = ObjectBuilder::new().str("code", code).str("text", text).object();
        report.json("error", error).object()
    }
}
