use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::errors::CopyError;
use crate::source::TypeCounts;

// The steps of a copy, in the order it takes them (roadmap-service.md §9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Refuse,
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
            Step::Refuse,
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
            Step::Refuse => "refuse",
            Step::Read => "read",
            Step::Prove => "prove",
            Step::Map => "map",
            Step::Write => "write",
            Step::Verify => "verify",
            Step::Commit => "commit",
        }
    }
}

// Whether a copy keeps what it wrote, or rolls it back once every check has passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Copy,
    Rehearsal,
}

// One copy's account of itself: each step's outcome, the counts by scope and type, the scopes proven, the audit,
// the projections and every get_tree difference by tree and field path. Ids, counts and codes only.
#[derive(Debug, PartialEq)]
pub struct CopyReport {
    mode: Mode,
    passed: Vec<Step>,
    stopped: Option<(Step, &'static str)>,
    counts: BTreeMap<String, BTreeMap<String, TypeCounts>>,
    proven: Vec<String>,
    audit: Option<AuditCounts>,
    projected: Option<ProjectedCounts>,
    compared_trees: usize,
    differences: Vec<(String, String)>,
}

impl CopyReport {
    pub fn new(mode: Mode) -> CopyReport {
        CopyReport {
            mode,
            passed: Vec::new(),
            stopped: None,
            counts: BTreeMap::new(),
            proven: Vec::new(),
            audit: None,
            projected: None,
            compared_trees: 0,
            differences: Vec::new(),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn pass(&mut self, step: Step) {
        self.passed.push(step);
    }

    pub fn stop(&mut self, error: &CopyError) {
        self.stopped = Some((error.step(), error.code()));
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

    pub fn compare(&mut self, tree: &str, paths: Vec<String>) {
        self.compared_trees += 1;
        let differences = paths.into_iter().map(|path| (tree.to_owned(), path));
        self.differences.extend(differences);
    }

    pub fn differences(&self) -> &[(String, String)] {
        &self.differences
    }

    pub fn compared_trees(&self) -> usize {
        self.compared_trees
    }

    // Committed once every step passed, rehearsed when a rehearsal rolled it all back, stopped otherwise.
    pub fn outcome(&self) -> &'static str {
        if self.stopped.is_some() {
            return "stopped";
        }
        if !self.passed.contains(&Step::Commit) {
            return "unfinished";
        }

        match self.mode {
            Mode::Copy => "committed",
            Mode::Rehearsal => "rehearsed",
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

        let differences: Vec<Value> = self
            .differences
            .iter()
            .map(|(tree, path)| json!({"tree": tree, "path": path}))
            .collect();

        json!({
            "mode": match self.mode {
                Mode::Copy => "copy",
                Mode::Rehearsal => "rehearsal",
            },
            "outcome": self.outcome(),
            "steps": steps,
            "counts": counts,
            "proven": self.proven,
            "audit": self.audit.map(|audit| json!({
                "scopes": audit.scopes,
                "rows": audit.rows,
                "findings": audit.findings,
            })),
            "projected": self.projected.map(|projected| json!({
                "activity": projected.activity,
                "droppedOps": projected.dropped_ops,
                "forks": projected.forks,
                "listings": projected.listings,
            })),
            "getTree": {
                "compared": self.compared_trees,
                "differences": differences,
            },
        })
    }
}

// What the digest audit of the written store read and found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditCounts {
    scopes: usize,
    rows: usize,
    findings: usize,
}

impl AuditCounts {
    pub fn new(scopes: usize, rows: usize, findings: usize) -> AuditCounts {
        AuditCounts {
            scopes,
            rows,
            findings,
        }
    }
}

// How many rows each of roadmap's own tables was given, and how many tree_ops rows became none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectedCounts {
    activity: usize,
    dropped_ops: usize,
    forks: usize,
    listings: usize,
}

impl ProjectedCounts {
    pub fn new(
        activity: usize,
        dropped_ops: usize,
        forks: usize,
        listings: usize,
    ) -> ProjectedCounts {
        ProjectedCounts {
            activity,
            dropped_ops,
            forks,
            listings,
        }
    }
}
