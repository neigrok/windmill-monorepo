use std::collections::BTreeSet;

use sync_core::jcs::Canonical;

use crate::corpus::{Corpus, CorpusFile};
use crate::errors::CorpusError;
use crate::names::{CorpusPath, VectorName};
use crate::roles::{Role, RoleTable};
use crate::runner::{Run, Runner};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Claimed(Runner),
    Pending(Node),
    Client,
    Product,
}

impl Standing {
    pub fn fits(self, role: Role) -> bool {
        match self {
            Self::Client => role == Role::Client,
            Self::Claimed(_) | Self::Pending(_) | Self::Product => {
                Role::server_side().contains(&role)
            }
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
        let readme = corpus.readme()?;

        let roles = RoleTable::new(&readme)?;
        let mut findings = self.reconcile(&files, &roles);

        for &(path, standing) in self.entries {
            let Standing::Claimed(runner) = standing else {
                continue;
            };

            let Some(corpus_path) = files.iter().find(|file| file.as_str() == path) else {
                continue;
            };

            let file = corpus.read(corpus_path)?;
            let run = runner.run(&file)?;
            let run_findings = Self::judge(&run, &file)?;
            findings.extend(run_findings);
        }

        Ok(findings)
    }

    pub fn reconcile(&self, files: &[CorpusPath], roles: &RoleTable) -> Vec<Finding> {
        let on_disk: BTreeSet<&str> = files.iter().map(CorpusPath::as_str).collect();
        let mut listed = BTreeSet::new();
        let mut findings = Vec::new();

        for &(path, standing) in self.entries {
            if !listed.insert(path) {
                findings.push(Finding::Repeated {
                    path: CorpusPath::new(path),
                });
                continue;
            }

            if !on_disk.contains(path) {
                findings.push(Finding::Vanished {
                    path: CorpusPath::new(path),
                });
                continue;
            }

            let file_roles = roles.roles(path);
            let [role] = file_roles.as_slice() else {
                findings.push(Finding::UnclearRole {
                    path: CorpusPath::new(path),
                    roles: file_roles,
                });
                continue;
            };

            if !standing.fits(*role) {
                findings.push(Finding::OutOfRole {
                    path: CorpusPath::new(path),
                    role: *role,
                    standing,
                });
            }
        }

        let unlisted = on_disk.difference(&listed).map(|path| Finding::Unlisted {
            path: CorpusPath::new(path),
        });
        findings.extend(unlisted);

        findings
    }

    pub fn judge(run: &Run, file: &CorpusFile) -> Result<Vec<Finding>, CorpusError> {
        let expectations = file.expectations()?;
        let mut answered_vectors = BTreeSet::new();
        let mut findings = Vec::new();

        for (vector, answer) in run.answers() {
            if !answered_vectors.insert(vector) {
                findings.push(Finding::AnsweredTwice {
                    path: file.path().clone(),
                    vector: vector.clone(),
                });
                continue;
            }

            let Some(expectation) = expectations.get(vector) else {
                findings.push(Finding::NotInFile {
                    path: file.path().clone(),
                    vector: vector.clone(),
                });
                continue;
            };

            let expected = Canonical::new(expectation);
            let answered = Canonical::new(answer);
            if expected != answered {
                findings.push(Finding::Mismatch {
                    path: file.path().clone(),
                    vector: vector.clone(),
                    expected: expected.as_str().into(),
                    answered: answered.as_str().into(),
                });
            }
        }

        let unanswered = expectations
            .keys()
            .filter(|vector| !answered_vectors.contains(vector))
            .map(|vector| Finding::Unanswered {
                path: file.path().clone(),
                vector: vector.clone(),
            });
        findings.extend(unanswered);

        Ok(findings)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    Unlisted {
        path: CorpusPath,
    },
    Vanished {
        path: CorpusPath,
    },
    Repeated {
        path: CorpusPath,
    },
    UnclearRole {
        path: CorpusPath,
        roles: Vec<Role>,
    },
    OutOfRole {
        path: CorpusPath,
        role: Role,
        standing: Standing,
    },
    Unanswered {
        path: CorpusPath,
        vector: VectorName,
    },
    AnsweredTwice {
        path: CorpusPath,
        vector: VectorName,
    },
    NotInFile {
        path: CorpusPath,
        vector: VectorName,
    },
    Mismatch {
        path: CorpusPath,
        vector: VectorName,
        expected: String,
        answered: String,
    },
}

#[cfg(test)]
mod tests {
    use sync_core::json::Json;

    use super::*;
    use crate::corpus::Document;

    #[test]
    fn reconciling_finds_each_file_without_one_standing_that_fits_its_role() {
        let roles = RoleTable::new(
            "\
| Role | Files |
|---|---|
| all | `shared/` |
| server | `served/one.json` |
| client | `devices/` |
",
        )
        .unwrap();

        let ledger = Ledger::new(&[
            ("shared/one.json", Standing::Claimed(Runner::Jcs)),
            ("shared/two.json", Standing::Pending(Node::JoinDigest)),
            ("shared/two.json", Standing::Client),
            ("shared/gone.json", Standing::Pending(Node::StampsRegistry)),
            ("devices/one.json", Standing::Pending(Node::Admission)),
            ("served/one.json", Standing::Client),
            ("loose/one.json", Standing::Client),
        ]);

        let files = [
            "devices/one.json",
            "loose/one.json",
            "served/one.json",
            "shared/new.json",
            "shared/one.json",
            "shared/two.json",
        ]
        .map(CorpusPath::new);

        let findings = ledger.reconcile(&files, &roles);

        assert_eq!(
            findings,
            [
                Finding::Repeated {
                    path: CorpusPath::new("shared/two.json"),
                },
                Finding::Vanished {
                    path: CorpusPath::new("shared/gone.json"),
                },
                Finding::OutOfRole {
                    path: CorpusPath::new("devices/one.json"),
                    role: Role::Client,
                    standing: Standing::Pending(Node::Admission),
                },
                Finding::OutOfRole {
                    path: CorpusPath::new("served/one.json"),
                    role: Role::Server,
                    standing: Standing::Client,
                },
                Finding::UnclearRole {
                    path: CorpusPath::new("loose/one.json"),
                    roles: vec![],
                },
                Finding::Unlisted {
                    path: CorpusPath::new("shared/new.json"),
                },
            ]
        );
    }

    #[test]
    fn a_run_is_found_out_when_it_skips_repeats_invents_or_misses_a_vector() {
        let path = CorpusPath::new("family/file.json");
        let document = Document::new(
            &path,
            br#"[
                {"name": "first", "input": {}, "expect": {"ok": true}},
                {"name": "second", "input": {}, "expect": {"ok": true}},
                {"name": "third", "input": {}, "expect": {"ok": true}}
            ]"#,
        )
        .unwrap();
        let file = CorpusFile::new(path.clone(), document);

        let passed = Json::parse(br#"{"ok": true}"#).unwrap();
        let failed = Json::parse(br#"{"ok": false}"#).unwrap();

        let run = Run::new(vec![
            (VectorName::new("first"), passed.clone()),
            (VectorName::new("third"), failed),
            (VectorName::new("fourth"), passed.clone()),
            (VectorName::new("first"), passed),
        ]);
        let findings = Ledger::judge(&run, &file).unwrap();

        assert_eq!(
            findings,
            [
                Finding::Mismatch {
                    path: path.clone(),
                    vector: VectorName::new("third"),
                    expected: r#"{"ok":true}"#.into(),
                    answered: r#"{"ok":false}"#.into(),
                },
                Finding::NotInFile {
                    path: path.clone(),
                    vector: VectorName::new("fourth"),
                },
                Finding::AnsweredTwice {
                    path: path.clone(),
                    vector: VectorName::new("first"),
                },
                Finding::Unanswered {
                    path,
                    vector: VectorName::new("second"),
                },
            ]
        );
    }
}
