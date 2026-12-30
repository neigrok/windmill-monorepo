use std::collections::{BTreeMap, BTreeSet};

use sync_core::json::Json;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_replica::replica::Replica;
use sync_server::ports::store::Store;

use crate::corpus::Corpus;
use crate::errors::CorpusError;
use crate::families::state::server_states;
use crate::findings::Finding;
use crate::names::{CorpusPath, EntryName};
use crate::probe::{load_probe_door, load_probe_registry};
use crate::replica::client_steps::{StepHosts, StepRunner};
use crate::roles::{Role, RoleTable};
use crate::runner::{Answer, Run, Runner, StoreRunner, VectorFamily};
use crate::stores::CorpusStore;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Claimed(Runner),
    Served(StoreRunner),
    // A file of client steps, run by the step runner through each host of the replica's calls, but for the vectors the ledger's waiting list names.
    Stepped,
    Pending,
}

impl Standing {
    // The roles whose files it may hold: a family that needs no store runs what the core holds, a client's rule included.
    pub fn roles(self) -> Vec<Role> {
        match self {
            Self::Pending | Self::Stepped => vec![Role::Client],
            Self::Served(_) => Role::server_side().to_vec(),
            Self::Claimed(_) => vec![Role::All, Role::Server, Role::Client],
        }
    }
}

pub const LEDGER: Ledger = {
    use Standing::{Claimed, Pending, Served, Stepped};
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
        ("commit/acts.json", Stepped),
        ("commit/deltas.json", Stepped),
        ("commit/grouping.json", Stepped),
        ("commit/guards.json", Stepped),
        ("commit/ids.json", Stepped),
        ("commit/retire.json", Stepped),
        ("commit/supersede.json", Stepped),
        ("commit/throws.json", Stepped),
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
        ("hold/release.json", Stepped),
        ("hold/undo.json", Stepped),
        ("identity/seeded.json", Claimed(Runner::IdentitySeeded)),
        ("identity/table.json", Claimed(Runner::IdentityTable)),
        ("jcs/values.json", Claimed(Runner::Jcs)),
        ("join/born.json", Claimed(Runner::JoinBorn)),
        ("join/fww.json", Claimed(Runner::JoinFww)),
        ("join/life.json", Claimed(Runner::JoinLife)),
        ("join/lww.json", Claimed(Runner::JoinLww)),
        ("join/ranked.json", Claimed(Runner::JoinRanked)),
        ("join/record.json", Claimed(Runner::JoinRecord)),
        ("lineage/binding.json", Stepped),
        ("lineage/session.json", Stepped),
        ("lineage/signin.json", Stepped),
        ("lineage/signout-session.json", Stepped),
        ("lineage/signout.json", Stepped),
        ("lineage/start.json", Stepped),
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
        ("pull/pages.json", Stepped),
        ("pull/serve.json", Served(Vectors(Pull))),
        ("push/response-bound.json", Served(Vectors(Push))),
        ("push/serve.json", Served(Vectors(Push))),
        ("refs/traversal.json", Claimed(Runner::RefsTraversal)),
        ("refusal/base-unknown.json", Stepped),
        ("refusal/fold.json", Stepped),
        (
            "refusal/pull-faults.json",
            Claimed(Runner::RefusalPullFaults),
        ),
        ("refusal/restamp.json", Stepped),
        ("refusal/server-wait.json", Stepped),
        ("refusal/transport.json", Stepped),
        ("refusal/undecodable.json", Stepped),
        ("refusal/upgrade.json", Stepped),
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
        ("view/declared.json", Stepped),
        ("view/drawn.json", Claimed(Runner::ViewDrawn)),
        ("view/stored.json", Claimed(Runner::ViewStored)),
        ("write/map.json", Stepped),
        ("write/push-answers.json", Stepped),
        ("write/references.json", Stepped),
        ("write/scoped-predictions.json", Stepped),
    ])
    .with_waiting(include_str!("waiting_steps.json"))
};

pub struct Ledger {
    entries: &'static [(&'static str, Standing)],
    // The vectors of the stepped files that still wait for the piece that claims them, by file: a JSON object of lists of names.
    waiting: &'static str,
}

impl Ledger {
    pub const fn new(entries: &'static [(&'static str, Standing)]) -> Self {
        Self {
            entries,
            waiting: "{}",
        }
    }

    pub const fn with_waiting(self, waiting: &'static str) -> Self {
        Self {
            entries: self.entries,
            waiting,
        }
    }

    pub fn standing(&self, path: &CorpusPath) -> Option<Standing> {
        let entry = self.entries.iter().find(|(listed, _)| *listed == path.as_str());
        entry.map(|(_, standing)| *standing)
    }

    // The vectors that wait in each stepped file. A list for a file the ledger does not step, or one that is no list of names, is a ledger that says nothing clear, so it is refused whole.
    pub fn waiting(&self) -> Result<BTreeMap<CorpusPath, BTreeSet<EntryName>>, CorpusError> {
        let malformed = |reason| CorpusError::MalformedFile {
            path: CorpusPath::new("waiting_steps.json"),
            reason,
        };
        let document = Json::parse(self.waiting.as_bytes());
        let document = document.map_err(|_| malformed("is not JSON"))?;
        let files = document.as_object().ok_or(malformed("is no object of files"))?;

        let mut waiting = BTreeMap::new();
        for (path, names) in files.members() {
            let path = CorpusPath::new(path);
            if self.standing(&path) != Some(Standing::Stepped) {
                return Err(malformed("names a file the ledger does not step"));
            }

            let names = names.as_array().map(|names| names.iter().map(Json::as_str));
            let names = names.and_then(|names| names.collect::<Option<Vec<&str>>>());
            let names =
                names.ok_or(malformed("holds a file whose vectors are no list of names"))?;
            waiting.insert(path, names.into_iter().map(EntryName::new).collect());
        }

        Ok(waiting)
    }

    // Each file that still waits for the pull request that claims it, with how many vectors of it wait: never a pass.
    pub fn pending(&self, corpus: &Corpus) -> Result<Vec<(CorpusPath, usize)>, CorpusError> {
        let waiting = self.waiting()?;

        let mut pending = Vec::new();
        for &(path, standing) in self.entries {
            let path = CorpusPath::new(path);
            let vectors = match standing {
                Standing::Pending => corpus.read(&path)?.vectors()?.len(),
                Standing::Stepped => waiting.get(&path).map_or(0, BTreeSet::len),
                Standing::Claimed(_) | Standing::Served(_) => continue,
            };
            // A stepped file none of whose vectors wait is claimed whole.
            if vectors > 0 {
                pending.push((path, vectors));
            }
        }

        Ok(pending)
    }

    // Every file in its role and every family that needs no store run; one that needs a store is found out.
    pub fn audit(&self, corpus: &Corpus) -> Result<Vec<Finding>, CorpusError> {
        let files = corpus.files()?;
        let readme = corpus.readme()?;

        let roles = RoleTable::new(&readme)?;
        let mut findings = self.reconcile(&files, &roles);

        let waiting = self.waiting()?;

        for &(path, standing) in self.entries {
            let Some(corpus_path) = files.iter().find(|file| file.as_str() == path) else {
                continue;
            };

            match standing {
                Standing::Claimed(runner) => {
                    let file = corpus.read(corpus_path)?;
                    if !server_states(&file)?.is_empty() {
                        findings.push(Finding::ServedByNoStore {
                            path: corpus_path.clone(),
                        });
                    }

                    let run = runner.run(&file)?;
                    findings.extend(run.findings(&file)?);
                }
                Standing::Stepped => {
                    let file = corpus.read(corpus_path)?;
                    let expectations = file.expectations()?;
                    let waits = waiting.get(corpus_path).into_iter().flatten();
                    let unknown = waits.filter(|name| !expectations.contains_key(name));
                    findings.extend(unknown.map(|name| Finding::NotInFile {
                        path: corpus_path.clone(),
                        entry: name.clone(),
                    }));
                }
                Standing::Served(_) | Standing::Pending => {}
            }
        }

        // The steps are run by a host that makes the replica's calls themselves and by one that goes through the door. A host this crate does not hold runs them in its own.
        let by_calls = self.step(corpus, &Replica::new(load_probe_registry()?))?;
        let through_the_door = self.step(corpus, &load_probe_door()?)?;
        findings.extend(by_calls.findings);
        findings.extend(through_the_door.findings);

        Ok(findings)
    }

    // The vectors of client steps that wait for no claim, by file: what every kind of host runs.
    pub fn claimed_steps(
        &self,
        corpus: &Corpus,
    ) -> Result<BTreeMap<CorpusPath, BTreeSet<EntryName>>, CorpusError> {
        let mut waiting = self.waiting()?;

        let mut claimed = BTreeMap::new();
        for path in corpus.files()? {
            if self.standing(&path) != Some(Standing::Stepped) {
                continue;
            }
            let waits = waiting.remove(&path).unwrap_or_default();
            let file = corpus.read(&path)?;
            let vectors = file.vectors()?.iter().map(|vector| vector.name().clone());
            claimed.insert(path, vectors.filter(|name| !waits.contains(name)).collect());
        }

        Ok(claimed)
    }

    // Every stepped file, run through the hosts it is handed. A vector that waits is answered by nobody, which is what its place in the list says.
    pub fn step(&self, corpus: &Corpus, hosts: &dyn StepHosts) -> Result<Service, CorpusError> {
        let waiting = self.waiting()?;
        let none = BTreeSet::new();
        let runner = StepRunner::new(hosts);

        let mut service = Service::default();
        for path in corpus.files()? {
            if self.standing(&path) != Some(Standing::Stepped) {
                continue;
            }
            let file = corpus.read(&path)?;
            let waits = waiting.get(&path).unwrap_or(&none);

            let stepped = runner.stepped(&file, waits)?;
            let answers = stepped
                .iter()
                .map(|stepped| Answer::new(stepped.vector().clone(), stepped.answer().clone()));
            let run = Run::new(answers.collect());

            let found = run.findings(&file)?.into_iter().filter(|finding| {
                !matches!(finding, Finding::Unanswered { entry, .. } if waits.contains(entry))
            });
            service.findings.extend(found);
            service.runs.insert(path, run);
        }

        Ok(service)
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

// The files one store served, or one kind of host stepped: each one's run, and what they found.
#[derive(Default)]
pub struct Service {
    runs: BTreeMap<CorpusPath, Run>,
    findings: Vec<Finding>,
}

impl Service {
    pub fn runs(&self) -> &BTreeMap<CorpusPath, Run> {
        &self.runs
    }

    // The entries of each file that were answered at all.
    pub fn answered(&self) -> BTreeMap<CorpusPath, BTreeSet<EntryName>> {
        let runs = self.runs.iter().map(|(path, run)| (path.clone(), run.entries()));
        runs.collect()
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
