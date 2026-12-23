use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::activity::SkippedOp;
use crate::errors::CopyError;
use crate::source::TypeCounts;

// The steps of a copy, in the order it takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Open,
    Read,
    Prove,
    Map,
    Write,
    Verify,
    Commit,
}

impl Step {
    pub fn all() -> [Step; 7] {
        [
            Step::Open,
            Step::Read,
            Step::Prove,
            Step::Map,
            Step::Write,
            Step::Verify,
            Step::Commit,
        ]
    }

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

// One copy's account of itself, in ids, counts, codes and field paths, never a record's value.
#[derive(Debug, Default, PartialEq)]
pub struct CopyReport {
    passed: Vec<Step>,
    stopped: Option<(Step, &'static str)>,
    counts: BTreeMap<String, BTreeMap<String, TypeCounts>>,
    proven: Vec<String>,
    audit: Option<AuditCounts>,
    projected: Option<ProjectedCounts>,
    held: BTreeMap<&'static str, usize>,
}

impl CopyReport {
    pub fn new() -> CopyReport {
        CopyReport::default()
    }

    pub fn pass(&mut self, step: Step) {
        self.passed.push(step);
    }

    // Tells the step it stopped at, where the step caught the error, and hands the error on.
    pub fn stop(&mut self, step: Step, error: CopyError) -> CopyError {
        self.stopped = Some((step, error.code()));
        error
    }

    pub fn count(&mut self, scope: &str, type_name: &str, counts: TypeCounts) {
        let scope = self.counts.entry(scope.to_owned()).or_default();
        scope.insert(type_name.to_owned(), counts);
    }

    pub fn prove(&mut self, scope: &str) {
        self.proven.push(scope.to_owned());
    }

    pub fn audit(&mut self, audit: AuditCounts) {
        self.audit = Some(audit);
    }

    pub fn project(&mut self, projected: ProjectedCounts) {
        self.projected = Some(projected);
    }

    // A table read back whole and held to the source, by the rows it holds.
    pub fn hold(&mut self, table: &'static str, rows: usize) {
        self.held.insert(table, rows);
    }

    // Committed once every step passed, stopped otherwise.
    pub fn outcome(&self) -> &'static str {
        match self.stopped {
            Some(_) => "stopped",
            None => "committed",
        }
    }

    pub fn to_json(&self) -> Value {
        let steps: Vec<Value> = Step::all()
            .into_iter()
            .map(|step| {
                if self.passed.contains(&step) {
                    return json!({"step": step.name(), "outcome": "passed"});
                }
                match self.stopped {
                    Some((stopped, code)) if stopped == step => {
                        json!({"step": step.name(), "outcome": "stopped", "code": code})
                    }
                    Some(_) | None => json!({"step": step.name(), "outcome": "not run"}),
                }
            })
            .collect();

        let mut counts = Map::new();
        for (scope, types) in &self.counts {
            let mut by_type = Map::new();
            for (type_name, counted) in types {
                let counted = json!({
                    "alive": counted.alive(),
                    "dead": counted.dead(),
                    "spent": counted.spent(),
                    "revisions": counted.revisions(),
                });
                by_type.insert(type_name.clone(), counted);
            }
            counts.insert(scope.clone(), Value::Object(by_type));
        }

        json!({
            "outcome": self.outcome(),
            "steps": steps,
            "counts": counts,
            "proven": self.proven,
            "audit": self.audit.as_ref().map(AuditCounts::to_json),
            "projected": self.projected.as_ref().map(ProjectedCounts::to_json),
            "held": self.held,
        })
    }
}

// What the digest audit read and found, with its first findings by scope, type, row id and rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditCounts {
    scopes: usize,
    rows: usize,
    findings: usize,
    places: Vec<FindingPlace>,
}

impl AuditCounts {
    pub fn new(
        scopes: usize,
        rows: usize,
        findings: usize,
        places: Vec<FindingPlace>,
    ) -> AuditCounts {
        AuditCounts {
            scopes,
            rows,
            findings,
            places,
        }
    }

    pub fn to_json(&self) -> Value {
        let places: Vec<Value> = self
            .places
            .iter()
            .map(|place| json!({"scope": place.scope, "type": place.type_name, "id": place.id, "rule": place.rule}))
            .collect();

        json!({"scopes": self.scopes, "rows": self.rows, "findings": self.findings, "first": places})
    }
}

// Where an audit finding is: its scope, and its row's type and id where it is about a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingPlace {
    scope: String,
    type_name: Option<String>,
    id: Option<String>,
    rule: &'static str,
}

impl FindingPlace {
    pub fn new(scope: &str, row: Option<(&str, &str)>, rule: &'static str) -> FindingPlace {
        FindingPlace {
            scope: scope.to_owned(),
            type_name: row.map(|(type_name, _)| type_name.to_owned()),
            id: row.map(|(_, id)| id.to_owned()),
            rule,
        }
    }
}

// The rows given to each of roadmap's own tables, and why the other tree_ops rows gave none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectedCounts {
    activity: usize,
    forks: usize,
    listings: usize,
    untold_ops: usize,
    treeless_ops: usize,
    skipped_ops: BTreeMap<SkippedOp, usize>,
}

impl ProjectedCounts {
    pub fn new() -> ProjectedCounts {
        ProjectedCounts::default()
    }

    pub fn with_activity(self) -> ProjectedCounts {
        ProjectedCounts {
            activity: self.activity + 1,
            ..self
        }
    }

    pub fn with_fork(self) -> ProjectedCounts {
        ProjectedCounts {
            forks: self.forks + 1,
            ..self
        }
    }

    pub fn with_listing(self) -> ProjectedCounts {
        ProjectedCounts {
            listings: self.listings + 1,
            ..self
        }
    }

    pub fn with_untold_op(self) -> ProjectedCounts {
        ProjectedCounts {
            untold_ops: self.untold_ops + 1,
            ..self
        }
    }

    pub fn with_treeless_op(self) -> ProjectedCounts {
        ProjectedCounts {
            treeless_ops: self.treeless_ops + 1,
            ..self
        }
    }

    pub fn with_skipped_op(mut self, skipped: SkippedOp) -> ProjectedCounts {
        *self.skipped_ops.entry(skipped).or_default() += 1;
        self
    }

    pub fn to_json(&self) -> Value {
        let mut skipped = Map::new();
        for (reason, ops) in &self.skipped_ops {
            skipped.insert(reason.code().to_owned(), json!(ops));
        }

        json!({
            "activity": self.activity,
            "forks": self.forks,
            "listings": self.listings,
            "untoldOps": self.untold_ops,
            "treelessOps": self.treeless_ops,
            "skippedOps": skipped,
        })
    }
}
