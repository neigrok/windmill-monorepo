use std::collections::BTreeSet;

use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::corpus::{Corpus, CorpusError, CorpusFile};
use crate::families;
use crate::roles::{Role, RoleTable};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    // A runner of this crate answers every vector of the file.
    Claimed(Runner),
    // The build node that claims the file when it lands.
    Pending(Node),
    // A client-role file, which no server runs.
    Client,
    // A product's server rules: that product's own server runs them, never the library.
    Product,
}

impl Standing {
    pub fn fits(self, role: Role) -> bool {
        match (self, role) {
            (Self::Client, Role::Client) => true,
            (Self::Client, Role::All | Role::Server) => false,
            (Self::Claimed(_) | Self::Pending(_) | Self::Product, Role::All | Role::Server) => true,
            (Self::Claimed(_) | Self::Pending(_) | Self::Product, Role::Client) => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    Constants,
    Jcs,
}

impl Runner {
    pub fn run(self, file: &CorpusFile) -> Result<Run<'_>, CorpusError> {
        match self {
            Self::Constants => Ok(Run::new(families::constants::answers())),
            Self::Jcs => Ok(Run::new(families::jcs::answers(file)?)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Node {
    StampsRegistry,
    JoinDigest,
    Admission,
    CommandsCalls,
    PushPullHello,
    DoorsLive,
}

pub const LEDGER: Ledger = {
    use Node::{Admission, CommandsCalls, DoorsLive, JoinDigest, PushPullHello, StampsRegistry};
    use Standing::{Claimed, Client, Pending, Product};

    Ledger::new(&[
        ("admit/access.json", Pending(Admission)),
        ("admit/caps.json", Pending(Admission)),
        ("admit/check.json", Pending(Admission)),
        ("admit/commands.json", Pending(CommandsCalls)),
        ("admit/cross-scope.json", Pending(CommandsCalls)),
        ("admit/guards.json", Pending(Admission)),
        ("admit/identity.json", Pending(Admission)),
        ("admit/lifecycle.json", Pending(Admission)),
        ("admit/record-bound.json", Pending(Admission)),
        ("admit/references.json", Pending(CommandsCalls)),
        ("admit/requests.json", Pending(CommandsCalls)),
        ("admit/restore.json", Pending(CommandsCalls)),
        ("admit/scoped-receipts.json", Pending(CommandsCalls)),
        ("admit/serial.json", Pending(Admission)),
        ("admit/server-stamps.json", Pending(Admission)),
        ("admit/shape.json", Pending(Admission)),
        ("admit/text.json", Pending(Admission)),
        ("commit/acts.json", Client),
        ("commit/deltas.json", Client),
        ("commit/grouping.json", Client),
        ("commit/guards.json", Client),
        ("commit/ids.json", Client),
        ("commit/retire.json", Client),
        ("commit/supersede.json", Client),
        ("commit/throws.json", Client),
        ("constants.json", Claimed(Runner::Constants)),
        ("derive/bounded.json", Pending(StampsRegistry)),
        ("derive/slug.json", Pending(StampsRegistry)),
        ("digest/row.json", Pending(JoinDigest)),
        ("digest/scope.json", Pending(JoinDigest)),
        ("envelope/credentials.json", Pending(DoorsLive)),
        ("fracindex/between.json", Client),
        ("fracindex/drop.json", Client),
        ("gym/admit.json", Product),
        ("hlc/jump.json", Client),
        ("hlc/observe.json", Pending(StampsRegistry)),
        ("hlc/offset.json", Client),
        ("hlc/tick.json", Pending(StampsRegistry)),
        ("hold/release.json", Client),
        ("hold/undo.json", Client),
        ("identity/seeded.json", Pending(StampsRegistry)),
        ("identity/table.json", Pending(Admission)),
        ("jcs/values.json", Claimed(Runner::Jcs)),
        ("join/born.json", Pending(JoinDigest)),
        ("join/fww.json", Pending(JoinDigest)),
        ("join/life.json", Pending(JoinDigest)),
        ("join/lww.json", Pending(JoinDigest)),
        ("join/ranked.json", Pending(JoinDigest)),
        ("join/record.json", Pending(JoinDigest)),
        ("journal/admit.json", Product),
        ("journal/claim-edit.json", Client),
        ("journal/client.json", Client),
        ("journal/content-clock.json", Client),
        ("journal/revisions.json", Product),
        ("lineage/signin.json", Client),
        ("lineage/signout.json", Client),
        ("lineage/start.json", Client),
        ("live/death.json", Pending(DoorsLive)),
        ("machine/intent.json", Client),
        ("machine/replica.json", Client),
        ("machine/scope.json", Pending(Admission)),
        ("protocol/hello.jsonl", Pending(PushPullHello)),
        ("protocol/join.jsonl", Pending(PushPullHello)),
        ("protocol/live.jsonl", Pending(DoorsLive)),
        ("protocol/pull.jsonl", Pending(PushPullHello)),
        ("protocol/push.jsonl", Pending(PushPullHello)),
        ("protocol/skew.jsonl", Pending(PushPullHello)),
        ("protocol/whole.jsonl", Pending(PushPullHello)),
        ("pull/hello.json", Pending(PushPullHello)),
        ("pull/pages.json", Client),
        ("pull/serve.json", Pending(PushPullHello)),
        ("push/conform.json", Client),
        ("push/serve.json", Pending(PushPullHello)),
        ("refs/traversal.json", Client),
        ("refusal/base-unknown.json", Client),
        ("refusal/fold.json", Client),
        ("refusal/pull-faults.json", Client),
        ("refusal/restamp.json", Client),
        ("refusal/transport.json", Client),
        ("registry/ids.json", Pending(StampsRegistry)),
        ("registry/references.json", Pending(StampsRegistry)),
        ("registry/refusals.json", Pending(StampsRegistry)),
        ("roadmap/admit.json", Product),
        ("roadmap/client.json", Client),
        ("stamp/codec.json", Pending(StampsRegistry)),
        ("stamp/order.json", Pending(StampsRegistry)),
        ("text/diff3.json", Pending(JoinDigest)),
        ("text/merge.json", Pending(JoinDigest)),
        ("text/script.json", Pending(JoinDigest)),
        ("text/tokens.json", Pending(JoinDigest)),
        ("undo/journal.json", Client),
        ("undo/restore.json", Client),
        ("view/drawn.json", Client),
        ("view/stored.json", Client),
        ("write/map.json", Client),
        ("write/references.json", Client),
        ("write/scoped-predictions.json", Client),
    ])
};

pub struct Ledger {
    entries: &'static [(&'static str, Standing)],
}

impl Ledger {
    pub const fn new(entries: &'static [(&'static str, Standing)]) -> Self {
        Self { entries }
    }

    pub fn audit(&self, corpus: &Corpus) -> Result<Vec<Finding>, CorpusError> {
        let files = corpus.files()?;
        let roles = RoleTable::parse(&corpus.readme()?)?;
        let mut findings = self.reconcile(&files, &roles);

        for &(path, standing) in self.entries {
            let runner = match standing {
                Standing::Claimed(runner) => runner,
                Standing::Pending(_) | Standing::Client | Standing::Product => continue,
            };
            if !files.iter().any(|file| file == path) {
                continue;
            }

            let file = corpus.read(path)?;
            let run = runner.run(&file)?;
            findings.extend(run.findings(&file)?);
        }

        Ok(findings)
    }

    pub fn reconcile(&self, files: &[String], roles: &RoleTable) -> Vec<Finding> {
        let on_disk: BTreeSet<&str> = files.iter().map(String::as_str).collect();
        let mut listed = BTreeSet::new();
        let mut findings = Vec::new();

        for &(path, standing) in self.entries {
            if !listed.insert(path) {
                findings.push(Finding::Repeated { path: path.into() });
                continue;
            }

            if !on_disk.contains(path) {
                findings.push(Finding::Vanished { path: path.into() });
                continue;
            }

            let file_roles = roles.roles(path);
            let [role] = file_roles.as_slice() else {
                findings.push(Finding::UnclearRole {
                    path: path.into(),
                    roles: file_roles,
                });
                continue;
            };
            if !standing.fits(*role) {
                findings.push(Finding::OutOfRole {
                    path: path.into(),
                    role: *role,
                    standing,
                });
            }
        }

        let unlisted = on_disk.difference(&listed).map(|path| Finding::Unlisted {
            path: (*path).into(),
        });
        findings.extend(unlisted);

        findings
    }
}

pub struct Run<'a> {
    answers: Vec<(&'a str, Json)>,
}

impl<'a> Run<'a> {
    pub fn new(answers: Vec<(&'a str, Json)>) -> Self {
        Self { answers }
    }

    pub fn findings(&self, file: &CorpusFile) -> Result<Vec<Finding>, CorpusError> {
        let expectations = file.expectations()?;
        let mut answered = BTreeSet::new();
        let mut findings = Vec::new();

        for &(vector, ref answer) in &self.answers {
            if !answered.insert(vector) {
                findings.push(Finding::AnsweredTwice {
                    path: file.path().into(),
                    vector: vector.into(),
                });
                continue;
            }

            let Some(expectation) = expectations.get(vector) else {
                findings.push(Finding::NotInFile {
                    path: file.path().into(),
                    vector: vector.into(),
                });
                continue;
            };

            let expected = Canonical::new(expectation);
            let given = Canonical::new(answer);
            if expected != given {
                findings.push(Finding::Mismatch {
                    path: file.path().into(),
                    vector: vector.into(),
                    expected: String::from_utf8_lossy(expected.as_bytes()).into(),
                    answered: String::from_utf8_lossy(given.as_bytes()).into(),
                });
            }
        }

        let unanswered = expectations.keys().filter(|vector| !answered.contains(*vector));
        let unanswered = unanswered.map(|vector| Finding::Unanswered {
            path: file.path().into(),
            vector: (*vector).into(),
        });
        findings.extend(unanswered);

        Ok(findings)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    Unlisted {
        path: String,
    },
    Vanished {
        path: String,
    },
    Repeated {
        path: String,
    },
    UnclearRole {
        path: String,
        roles: Vec<Role>,
    },
    OutOfRole {
        path: String,
        role: Role,
        standing: Standing,
    },
    Unanswered {
        path: String,
        vector: String,
    },
    AnsweredTwice {
        path: String,
        vector: String,
    },
    NotInFile {
        path: String,
        vector: String,
    },
    Mismatch {
        path: String,
        vector: String,
        expected: String,
        answered: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconciling_finds_each_file_without_one_standing_that_fits_its_role() {
        let roles = RoleTable::parse(
            "\
| Role | Files |
|---|---|
| all | `jcs/`, `join/` |
| server | `push/serve.json` |
| client | `undo/` |
",
        )
        .unwrap();

        let ledger = Ledger::new(&[
            ("jcs/values.json", Standing::Claimed(Runner::Jcs)),
            ("join/lww.json", Standing::Pending(Node::JoinDigest)),
            ("join/lww.json", Standing::Client),
            ("stamp/order.json", Standing::Pending(Node::StampsRegistry)),
            ("undo/journal.json", Standing::Pending(Node::Admission)),
            ("push/serve.json", Standing::Client),
            ("hold/release.json", Standing::Client),
        ]);

        let files = [
            "hold/release.json",
            "jcs/values.json",
            "join/lww.json",
            "push/serve.json",
            "text/new.json",
            "undo/journal.json",
        ]
        .map(String::from);

        let findings = ledger.reconcile(&files, &roles);

        assert_eq!(
            findings,
            [
                Finding::Repeated {
                    path: "join/lww.json".into(),
                },
                Finding::Vanished {
                    path: "stamp/order.json".into(),
                },
                Finding::OutOfRole {
                    path: "undo/journal.json".into(),
                    role: Role::Client,
                    standing: Standing::Pending(Node::Admission),
                },
                Finding::OutOfRole {
                    path: "push/serve.json".into(),
                    role: Role::Server,
                    standing: Standing::Client,
                },
                Finding::UnclearRole {
                    path: "hold/release.json".into(),
                    roles: vec![],
                },
                Finding::Unlisted {
                    path: "text/new.json".into(),
                },
            ]
        );
    }

    #[test]
    fn a_run_is_found_out_when_it_skips_repeats_invents_or_misses_a_vector() {
        let document = Json::parse(
            br#"[
                {"name": "first", "input": {}, "expect": {"ok": true}},
                {"name": "second", "input": {}, "expect": {"ok": true}},
                {"name": "third", "input": {}, "expect": {"ok": true}}
            ]"#,
        )
        .unwrap();
        let file = CorpusFile::new("family/file.json", document);

        let passed = Json::parse(br#"{"ok": true}"#).unwrap();
        let failed = Json::parse(br#"{"ok": false}"#).unwrap();

        let run = Run::new(vec![
            ("first", passed.clone()),
            ("third", failed),
            ("fourth", passed.clone()),
            ("first", passed),
        ]);
        let findings = run.findings(&file).unwrap();

        assert_eq!(
            findings,
            [
                Finding::Mismatch {
                    path: "family/file.json".into(),
                    vector: "third".into(),
                    expected: r#"{"ok":true}"#.into(),
                    answered: r#"{"ok":false}"#.into(),
                },
                Finding::NotInFile {
                    path: "family/file.json".into(),
                    vector: "fourth".into(),
                },
                Finding::AnsweredTwice {
                    path: "family/file.json".into(),
                    vector: "first".into(),
                },
                Finding::Unanswered {
                    path: "family/file.json".into(),
                    vector: "second".into(),
                },
            ]
        );
    }
}
