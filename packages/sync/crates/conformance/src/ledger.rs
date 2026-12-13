use std::collections::BTreeSet;

use crate::corpus::Corpus;
use crate::errors::CorpusError;
use crate::findings::Finding;
use crate::names::CorpusPath;
use crate::roles::{Role, RoleTable};
use crate::runner::Runner;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Claimed(Runner),
    Pending(Node),
    Client,
    Product,
}

impl Standing {
    pub fn roles(self) -> Vec<Role> {
        match self {
            Self::Client => vec![Role::Client],
            Self::Claimed(_) | Self::Pending(_) | Self::Product => Role::server_side().to_vec(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Node {
    Admission,
    CommandsCalls,
    PushPullHello,
    DoorsLive,
}

pub const LEDGER: Ledger = {
    use Node::{Admission, CommandsCalls, DoorsLive, PushPullHello};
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
        ("derive/bounded.json", Claimed(Runner::DeriveIds)),
        ("derive/slug.json", Claimed(Runner::DeriveIds)),
        ("digest/row.json", Claimed(Runner::DigestRow)),
        ("digest/scope.json", Claimed(Runner::DigestScope)),
        ("envelope/credentials.json", Pending(DoorsLive)),
        ("fracindex/between.json", Client),
        ("fracindex/drop.json", Client),
        ("gym/admit.json", Product),
        ("hlc/jump.json", Client),
        ("hlc/observe.json", Claimed(Runner::Hlc)),
        ("hlc/offset.json", Client),
        ("hlc/tick.json", Claimed(Runner::Hlc)),
        ("hold/release.json", Client),
        ("hold/undo.json", Client),
        ("identity/seeded.json", Claimed(Runner::IdentitySeeded)),
        ("identity/table.json", Pending(Admission)),
        ("jcs/values.json", Claimed(Runner::Jcs)),
        ("join/born.json", Claimed(Runner::JoinBorn)),
        ("join/fww.json", Claimed(Runner::JoinFww)),
        ("join/life.json", Claimed(Runner::JoinLife)),
        ("join/lww.json", Claimed(Runner::JoinLww)),
        ("join/ranked.json", Claimed(Runner::JoinRanked)),
        ("join/record.json", Claimed(Runner::JoinRecord)),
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
        ("registry/ids.json", Claimed(Runner::RegistryIds)),
        (
            "registry/references.json",
            Claimed(Runner::RegistryReferences),
        ),
        ("registry/refusals.json", Claimed(Runner::RegistryRefusals)),
        ("roadmap/admit.json", Product),
        ("roadmap/client.json", Client),
        ("stamp/codec.json", Claimed(Runner::StampCodec)),
        ("stamp/order.json", Claimed(Runner::StampOrder)),
        ("text/diff3.json", Claimed(Runner::TextDiff3)),
        ("text/merge.json", Claimed(Runner::TextMerge)),
        ("text/script.json", Claimed(Runner::TextScript)),
        ("text/tokens.json", Claimed(Runner::TextTokens)),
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
            let run_findings = run.findings(&file)?;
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
            ("shared/two.json", Standing::Pending(Node::Admission)),
            ("shared/two.json", Standing::Client),
            ("shared/gone.json", Standing::Pending(Node::Admission)),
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
