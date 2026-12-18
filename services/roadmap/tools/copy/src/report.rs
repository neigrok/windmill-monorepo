use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::activity::SkippedOp;
use crate::errors::{CopyError, CppRead};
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

// One copy's account of itself, in ids, counts, codes and field paths, never a record's value.
#[derive(Debug, PartialEq)]
pub struct CopyReport {
    mode: Mode,
    passed: Vec<Step>,
    stopped: Option<(Step, &'static str)>,
    counts: BTreeMap<String, BTreeMap<String, TypeCounts>>,
    proven: Vec<String>,
    audit: Option<AuditCounts>,
    projected: Option<ProjectedCounts>,
    held: BTreeMap<&'static str, usize>,
    compared: BTreeMap<CppRead, usize>,
    differences: Vec<(CppRead, String, String)>,
    departures: Vec<(CppRead, String, String, &'static str)>,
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
            held: BTreeMap::new(),
            compared: BTreeMap::new(),
            differences: Vec::new(),
            departures: Vec::new(),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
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

    // One answer of a read compared: the paths where the service's departs from the C++ server's.
    pub fn compare(&mut self, read: CppRead, key: &str, paths: Vec<String>) {
        *self.compared.entry(read).or_default() += 1;
        let differences = paths.into_iter().map(|path| (read, key.to_owned(), path));
        self.differences.extend(differences);
    }

    // A place where the C++ answer breaks the C++ server's own rule and the service keeps it, and why.
    pub fn depart(&mut self, read: CppRead, key: &str, path: &str, reason: &'static str) {
        self.departures.push((read, key.to_owned(), path.to_owned(), reason));
    }

    // Refused where the read compared no answer, or any answer departs from the C++ server's, by keys and places.
    pub fn check_compared(&self, read: CppRead) -> Result<(), CopyError> {
        if !self.compared.contains_key(&read) {
            return Err(CopyError::NothingCompared { read });
        }

        let differing: Vec<&(CppRead, String, String)> =
            self.differences.iter().filter(|(compared, _, _)| *compared == read).collect();
        if differing.is_empty() {
            return Ok(());
        }

        let keys: BTreeSet<&str> = differing.iter().map(|(_, key, _)| key.as_str()).collect();
        Err(CopyError::AnswersDiffer {
            read,
            keys: keys.len(),
            differences: differing.len(),
        })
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

        let mut compared = Map::new();
        for (read, answers) in &self.compared {
            compared.insert(read.name().to_owned(), json!(answers));
        }
        let differences: Vec<Value> = self
            .differences
            .iter()
            .map(|(read, key, path)| json!({"read": read.name(), "key": key, "path": path}))
            .collect();

        let departures: Vec<Value> = self
            .departures
            .iter()
            .map(|(read, key, path, reason)| json!({"read": read.name(), "key": key, "path": path, "reason": reason}))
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
            "audit": self.audit.as_ref().map(AuditCounts::to_json),
            "projected": self.projected.as_ref().map(ProjectedCounts::to_json),
            "held": self.held,
            "compared": compared,
            "differences": differences,
            "departures": departures,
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

#[cfg(test)]
mod tests {
    use super::*;

    // A read passes only where it compared some answer and none differed; one that compared nothing proves nothing.
    #[test]
    fn a_read_is_proven_only_by_answers_compared_alike() {
        let mut report = CopyReport::new(Mode::Copy);
        report.compare(CppRead::GetTree, "t_00000000000000a1", Vec::new());
        report.compare(
            CppRead::Activity,
            "t_00000000000000a1",
            vec!["/7/label".to_owned()],
        );

        let checked: Vec<String> = [CppRead::GetTree, CppRead::ListTrees, CppRead::Activity]
            .into_iter()
            .map(|read| match report.check_compared(read) {
                Ok(()) => "proven".to_owned(),
                Err(refused) => refused.to_string(),
            })
            .collect();

        assert_eq!(
            checked,
            [
                "proven",
                "the service's list_trees was compared with no C++ answer, so it proves nothing",
                "the service's activity differs from the C++ server's for 1 keys, at 1 field paths",
            ]
        );
    }
}
