use std::collections::{BTreeMap, BTreeSet};

use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_server::ports::store::Store;

use crate::corpus::Corpus;
use crate::errors::CorpusError;
use crate::families::state::server_states;
use crate::findings::Finding;
use crate::names::CorpusPath;
use crate::roles::{Role, RoleTable};
use crate::runner::{Run, Runner, StoreRunner, VectorFamily};
use crate::stores::CorpusStore;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Claimed(Runner),
    Served(StoreRunner),
    Pending,
}

impl Standing {
    // The roles whose files it may hold: a family that needs no store runs what the core holds, a client's rule included.
    pub fn roles(self) -> Vec<Role> {
        match self {
            Self::Pending => vec![Role::Client],
            Self::Served(_) => Role::server_side().to_vec(),
            Self::Claimed(_) => vec![Role::All, Role::Server, Role::Client],
        }
    }
}

pub const LEDGER: Ledger = {
    use Standing::{Claimed, Pending, Served};
    use StoreRunner::{Script, Vectors};
    use VectorFamily::{Admit, Death, Hello, Pull, Push, Requests};

    Ledger::new(&[
        ("admit/access.json", Served(Vectors(Admit))),
        ("admit/caps.json", Served(Vectors(Admit))),
        ("admit/check.json", Served(Vectors(Admit))),
        ("admit/commands.json", Served(Vectors(Admit))),
        ("admit/cross-scope.json", Served(Vectors(Admit))),
        ("admit/guards.json", Served(Vectors(Admit))),
        ("admit/identity.json", Served(Vectors(Admit))),
        ("admit/lifecycle.json", Served(Vectors(Admit))),
        ("admit/record-bound.json", Served(Vectors(Admit))),
        ("admit/references.json", Served(Vectors(Admit))),
        ("admit/replays.json", Served(Vectors(Admit))),
        ("admit/requests.json", Served(Vectors(Requests))),
        ("admit/restore.json", Served(Vectors(Admit))),
        ("admit/scoped-receipts.json", Served(Vectors(Admit))),
        ("admit/serial.json", Served(Vectors(Admit))),
        ("admit/server-stamps.json", Served(Vectors(Admit))),
        ("admit/shape.json", Served(Vectors(Admit))),
        ("admit/text.json", Served(Vectors(Admit))),
        ("commit/acts.json", Pending),
        ("commit/deltas.json", Pending),
        ("commit/grouping.json", Pending),
        ("commit/guards.json", Pending),
        ("commit/ids.json", Pending),
        ("commit/retire.json", Pending),
        ("commit/supersede.json", Pending),
        ("commit/throws.json", Pending),
        ("constants.json", Claimed(Runner::Constants)),
        ("derive/bounded.json", Claimed(Runner::DeriveIds)),
        ("derive/slug.json", Claimed(Runner::DeriveIds)),
        ("digest/row.json", Claimed(Runner::DigestRow)),
        ("digest/scope.json", Claimed(Runner::DigestScope)),
        ("envelope/bodies.json", Claimed(Runner::EnvelopeBodies)),
        (
            "envelope/credentials.json",
            Claimed(Runner::EnvelopeCredentials),
        ),
        ("envelope/versions.json", Claimed(Runner::EnvelopeVersions)),
        // A client's files, claimed here because the core holds the order key and its rule.
        ("fracindex/between.json", Claimed(Runner::FracindexBetween)),
        ("fracindex/drop.json", Claimed(Runner::FracindexDrop)),
        ("hlc/jump.json", Claimed(Runner::HlcJump)),
        ("hlc/observe.json", Claimed(Runner::Hlc)),
        ("hlc/offset.json", Claimed(Runner::HlcOffset)),
        ("hlc/tick.json", Claimed(Runner::Hlc)),
        ("hold/release.json", Pending),
        ("hold/undo.json", Pending),
        ("identity/seeded.json", Claimed(Runner::IdentitySeeded)),
        ("identity/table.json", Claimed(Runner::IdentityTable)),
        ("jcs/values.json", Claimed(Runner::Jcs)),
        ("join/born.json", Claimed(Runner::JoinBorn)),
        ("join/fww.json", Claimed(Runner::JoinFww)),
        ("join/life.json", Claimed(Runner::JoinLife)),
        ("join/lww.json", Claimed(Runner::JoinLww)),
        ("join/ranked.json", Claimed(Runner::JoinRanked)),
        ("join/record.json", Claimed(Runner::JoinRecord)),
        ("lineage/binding.json", Pending),
        ("lineage/session.json", Pending),
        ("lineage/signin.json", Pending),
        ("lineage/signout-session.json", Pending),
        ("lineage/signout.json", Pending),
        ("lineage/start.json", Pending),
        ("live/death.json", Served(Vectors(Death))),
        ("machine/intent.json", Claimed(Runner::MachineIntent)),
        ("machine/replica.json", Claimed(Runner::MachineReplica)),
        ("machine/scope.json", Claimed(Runner::MachineScope)),
        ("protocol/hello.jsonl", Served(Script)),
        ("protocol/join.jsonl", Served(Script)),
        ("protocol/live.jsonl", Served(Script)),
        ("protocol/pull.jsonl", Served(Script)),
        ("protocol/push.jsonl", Served(Script)),
        ("protocol/skew.jsonl", Served(Script)),
        ("protocol/whole.jsonl", Served(Script)),
        ("pull/hello.json", Served(Vectors(Hello))),
        ("pull/pages.json", Pending),
        ("pull/serve.json", Served(Vectors(Pull))),
        ("push/response-bound.json", Served(Vectors(Push))),
        ("push/serve.json", Served(Vectors(Push))),
        ("refs/traversal.json", Claimed(Runner::RefsTraversal)),
        ("refusal/base-unknown.json", Pending),
        ("refusal/fold.json", Pending),
        ("refusal/pull-faults.json", Pending),
        ("refusal/restamp.json", Pending),
        ("refusal/server-wait.json", Pending),
        ("refusal/transport.json", Pending),
        ("refusal/undecodable.json", Pending),
        ("refusal/upgrade.json", Pending),
        ("registry/ids.json", Claimed(Runner::RegistryIds)),
        (
            "registry/references.json",
            Claimed(Runner::RegistryReferences),
        ),
        ("registry/refusals.json", Claimed(Runner::RegistryRefusals)),
        ("stamp/codec.json", Claimed(Runner::StampCodec)),
        ("stamp/order.json", Claimed(Runner::StampOrder)),
        ("text/diff3.json", Claimed(Runner::TextDiff3)),
        ("text/merge.json", Claimed(Runner::TextMerge)),
        ("text/script.json", Claimed(Runner::TextScript)),
        ("text/tokens.json", Claimed(Runner::TextTokens)),
        ("undo/journal.json", Pending),
        ("undo/restore.json", Pending),
        ("view/declared.json", Pending),
        ("view/drawn.json", Claimed(Runner::ViewDrawn)),
        ("view/stored.json", Claimed(Runner::ViewStored)),
        ("write/map.json", Pending),
        ("write/push-answers.json", Pending),
        ("write/references.json", Pending),
        ("write/scoped-predictions.json", Pending),
    ])
};

pub struct Ledger {
    entries: &'static [(&'static str, Standing)],
}

impl Ledger {
    pub const fn new(entries: &'static [(&'static str, Standing)]) -> Self {
        Self { entries }
    }

    pub fn standing(&self, path: &CorpusPath) -> Option<Standing> {
        let entry = self.entries.iter().find(|(listed, _)| *listed == path.as_str());
        entry.map(|(_, standing)| *standing)
    }

    // Each file that still waits for the pull request that claims it, with how many vectors it holds: never a pass.
    pub fn pending(&self, corpus: &Corpus) -> Result<Vec<(CorpusPath, usize)>, CorpusError> {
        let mut pending = Vec::new();
        for &(path, standing) in self.entries {
            match standing {
                Standing::Pending => {}
                Standing::Claimed(_) | Standing::Served(_) => continue,
            }

            let path = CorpusPath::new(path);
            let vectors = corpus.read(&path)?.vectors()?.len();
            pending.push((path, vectors));
        }

        Ok(pending)
    }

    // Every file in its role and every family that needs no store run; one that needs a store is found out.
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
            if !server_states(&file)?.is_empty() {
                findings.push(Finding::ServedByNoStore {
                    path: corpus_path.clone(),
                });
            }

            let run = runner.run(&file)?;
            findings.extend(run.findings(&file)?);
        }

        Ok(findings)
    }

    // Every file that holds server states, served over one of the stores.
    pub async fn serve<C>(&self, corpus: &Corpus, stores: &C) -> Result<Service, CorpusError>
    where
        C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
    {
        let mut service = Service::default();
        for &(path, standing) in self.entries {
            let Standing::Served(runner) = standing else {
                continue;
            };

            let file = corpus.read(&CorpusPath::new(path))?;
            let run = runner.run(&file, stores).await?;

            service.findings.extend(run.findings(&file)?);
            service.runs.insert(file.path().clone(), run);
        }
        Ok(service)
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

            let standing_roles = standing.roles();
            if !standing_roles.contains(role) {
                findings.push(Finding::OutOfRole {
                    path: CorpusPath::new(path),
                    role: *role,
                    standing_roles,
                });
            }
        }

        let unlisted = on_disk.difference(&listed).map(|path| Finding::Unlisted {
            path: CorpusPath::new(path),
        });
        findings.extend(unlisted);

        findings
    }
}

// The files one store served: each one's run, and what they found.
#[derive(Default)]
pub struct Service {
    runs: BTreeMap<CorpusPath, Run>,
    findings: Vec<Finding>,
}

impl Service {
    pub fn runs(&self) -> &BTreeMap<CorpusPath, Run> {
        &self.runs
    }

    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            ("shared/two.json", Standing::Served(StoreRunner::Script)),
            ("shared/two.json", Standing::Pending),
            ("shared/gone.json", Standing::Served(StoreRunner::Script)),
            ("devices/one.json", Standing::Served(StoreRunner::Script)),
            ("devices/two.json", Standing::Claimed(Runner::FracindexDrop)),
            ("served/one.json", Standing::Pending),
            ("loose/one.json", Standing::Pending),
        ]);

        let files = [
            "devices/one.json",
            "devices/two.json",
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
                    standing_roles: vec![Role::All, Role::Server],
                },
                Finding::OutOfRole {
                    path: CorpusPath::new("served/one.json"),
                    role: Role::Server,
                    standing_roles: vec![Role::Client],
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
}
