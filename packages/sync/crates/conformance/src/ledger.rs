use std::collections::BTreeSet;

use crate::corpus::{Corpus, CorpusFile};
use crate::errors::CorpusError;
use crate::findings::Finding;
use crate::names::{CorpusPath, EntryName};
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
    Push,
    DoorsLive,
}

// A claimed file's vector a later node brings, named with what it waits for so nothing else hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingVector {
    path: &'static str,
    entry: &'static str,
    node: Node,
    reason: &'static str,
}

impl PendingVector {
    pub const fn new(
        path: &'static str,
        entry: &'static str,
        node: Node,
        reason: &'static str,
    ) -> Self {
        Self {
            path,
            entry,
            node,
            reason,
        }
    }

    pub fn path(&self) -> &'static str {
        self.path
    }

    pub fn entry(&self) -> &'static str {
        self.entry
    }

    pub fn node(&self) -> Node {
        self.node
    }

    pub fn reason(&self) -> &'static str {
        self.reason
    }
}

pub const LEDGER: Ledger = {
    use Node::{CommandsCalls, DoorsLive, Push};
    use Standing::{Claimed, Client, Pending, Product};

    Ledger::new(&[
        ("admit/access.json", Claimed(Runner::Admit)),
        ("admit/caps.json", Claimed(Runner::Admit)),
        ("admit/check.json", Claimed(Runner::Admit)),
        ("admit/commands.json", Pending(CommandsCalls)),
        ("admit/cross-scope.json", Claimed(Runner::Admit)),
        ("admit/guards.json", Claimed(Runner::Admit)),
        ("admit/identity.json", Claimed(Runner::Admit)),
        ("admit/lifecycle.json", Claimed(Runner::Admit)),
        ("admit/record-bound.json", Claimed(Runner::Admit)),
        ("admit/references.json", Claimed(Runner::Admit)),
        ("admit/requests.json", Claimed(Runner::Requests)),
        ("admit/restore.json", Pending(CommandsCalls)),
        ("admit/scoped-receipts.json", Pending(CommandsCalls)),
        ("admit/serial.json", Claimed(Runner::Admit)),
        ("admit/server-stamps.json", Claimed(Runner::Admit)),
        ("admit/shape.json", Claimed(Runner::Admit)),
        ("admit/text.json", Claimed(Runner::Admit)),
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
        ("envelope/bodies.json", Claimed(Runner::EnvelopeBodies)),
        ("envelope/credentials.json", Claimed(Runner::EnvelopeCredentials)),
        ("envelope/versions.json", Claimed(Runner::EnvelopeVersions)),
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
        ("identity/table.json", Claimed(Runner::IdentityTable)),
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
        ("machine/scope.json", Claimed(Runner::MachineScope)),
        ("protocol/hello.jsonl", Pending(Push)),
        ("protocol/join.jsonl", Pending(Push)),
        ("protocol/live.jsonl", Pending(DoorsLive)),
        ("protocol/pull.jsonl", Pending(Push)),
        ("protocol/push.jsonl", Pending(Push)),
        ("protocol/skew.jsonl", Pending(Push)),
        ("protocol/whole.jsonl", Pending(Push)),
        ("pull/hello.json", Claimed(Runner::PullHello)),
        ("pull/pages.json", Client),
        ("pull/serve.json", Claimed(Runner::PullServe)),
        ("push/conform.json", Client),
        ("push/serve.json", Pending(Push)),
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
    .with_pending(&[
        PendingVector::new(
            "admit/check.json",
            "a lap under a run the same intent creates is admitted",
            CommandsCalls,
            "probe.start creates the run its lap names",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a dead target rolls back origin and effects",
            CommandsCalls,
            "probe.tick writes the plan's command effects",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a declared scope created by this command accepts a later consequence",
            CommandsCalls,
            "probe.copy runs before the plan's check",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a foreign target rolls back every scope and the command receipt",
            CommandsCalls,
            "probe.copy writes the plan's command effects",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a generated check rejects NUL in its text base atomically",
            CommandsCalls,
            "probe.tick runs before the check effect it refuses",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a generated check rejects NUL in text atomically",
            CommandsCalls,
            "probe.tick runs before the check effect it refuses",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a generated command rejects NUL in its text base atomically",
            CommandsCalls,
            "probe.tick writes the generated text it refuses",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a generated command rejects NUL in text atomically",
            CommandsCalls,
            "probe.tick writes the generated text it refuses",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a local adapter spanning two relevant scopes is a technical contract fault",
            CommandsCalls,
            "probe.tick writes the plan's command effects before the contract fault",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a missing target without its governing create rolls back every scope",
            CommandsCalls,
            "probe.tick writes the plan's command effects",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a normalized replacement counts canonical generated bytes at budget 151",
            CommandsCalls,
            "probe.tick writes the plan's command effects, which EFFECT_MAX_BYTES bounds",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a normalized replacement counts canonical generated bytes at budget 187",
            CommandsCalls,
            "probe.tick writes the plan's command effects, which EFFECT_MAX_BYTES bounds",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a normalized replacement counts canonical generated bytes at budget 188",
            CommandsCalls,
            "probe.tick writes the plan's command effects, which EFFECT_MAX_BYTES bounds",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a raw replacement counts canonical generated bytes at budget 151",
            CommandsCalls,
            "probe.tick writes the plan's command effects, which EFFECT_MAX_BYTES bounds",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a raw replacement counts canonical generated bytes at budget 187",
            CommandsCalls,
            "probe.tick writes the plan's command effects, which EFFECT_MAX_BYTES bounds",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a raw replacement counts canonical generated bytes at budget 188",
            CommandsCalls,
            "probe.tick writes the plan's command effects, which EFFECT_MAX_BYTES bounds",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a replayed command with a declared existing target advances neither scope",
            CommandsCalls,
            "probe.copy replays by its stored receipt",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a target delta must belong to the target scope kind",
            CommandsCalls,
            "probe.tick writes the plan's command effects",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a target field domain is enforced before any writes",
            CommandsCalls,
            "probe.tick writes the plan's command effects",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a target no-op advances neither the origin nor the target",
            CommandsCalls,
            "probe.tick writes the plan's command effects",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a target parent refusal rolls back a command receipt and every scope",
            CommandsCalls,
            "probe.copy writes the plan's command effects",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "a target text resolves its own revision and keeps its own superseded head",
            CommandsCalls,
            "probe.tick writes the plan's command effects",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "an undeclared command target is a technical contract fault",
            CommandsCalls,
            "probe.tick writes the plan's command effects before the contract fault",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "an undeclared consequence target is a technical contract fault and rolls back the command",
            CommandsCalls,
            "probe.tick writes the plan's command effects before the contract fault",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "generated effects share their byte limit across targets independently of input size",
            CommandsCalls,
            "probe.tick writes the plan's command effects, which EFFECT_MAX_BYTES bounds",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "one command and its consequence coalesce origin and two owned targets at each own sequence and digest",
            CommandsCalls,
            "probe.tick writes the plan's command effects",
        ),
        PendingVector::new(
            "admit/cross-scope.json",
            "overlapping command effects join before the later consequence and advance once",
            CommandsCalls,
            "probe.tick writes the plan's command effects",
        ),
        PendingVector::new(
            "admit/guards.json",
            "a command resolved as a replay skips its guards",
            CommandsCalls,
            "probe.start's replay rule decides that its guards are skipped",
        ),
        PendingVector::new(
            "admit/guards.json",
            "a command that is not a replay checks its guards",
            CommandsCalls,
            "probe.end's replay rule decides that its guards are checked",
        ),
        PendingVector::new(
            "admit/lifecycle.json",
            "a command writing into a scope it creates (a copy of an empty tree) leaves the new scope at seq 0 with digest 0",
            CommandsCalls,
            "probe.copy creates the tree it writes into",
        ),
        PendingVector::new(
            "admit/record-bound.json",
            "a row a command writes into a scope the intent creates is measured too",
            CommandsCalls,
            "probe.copy writes the row the bound measures",
        ),
        PendingVector::new(
            "admit/references.json",
            "a proposed child that exists is id-taken",
            CommandsCalls,
            "probe.sprout creates the child board its creation leaf proposes",
        ),
        PendingVector::new(
            "admit/references.json",
            "a sprout creates its child board, owned by the step, at the server stamp",
            CommandsCalls,
            "probe.sprout creates the child board its creation leaf proposes",
        ),
        PendingVector::new(
            "admit/references.json",
            "a sprout of a step that owns a subtree answers that board",
            CommandsCalls,
            "probe.sprout creates the child board its creation leaf proposes",
        ),
        PendingVector::new(
            "admit/references.json",
            "a step in an absent tree is admitted: a reference requires no record",
            CommandsCalls,
            "probe.sprout creates the child board its creation leaf proposes",
        ),
        PendingVector::new(
            "admit/references.json",
            "adopt answers the tree's tag already labelled, a scope-local id map",
            CommandsCalls,
            "probe.adopt answers through its scope-local id map",
        ),
        PendingVector::new(
            "admit/references.json",
            "adopt creates its tag with its label",
            CommandsCalls,
            "probe.adopt answers through its scope-local id map",
        ),
        PendingVector::new(
            "admit/references.json",
            "adopt of a taken id is id-taken",
            CommandsCalls,
            "probe.adopt answers through its scope-local id map",
        ),
        PendingVector::new(
            "admit/references.json",
            "adopt reads only its own tree",
            CommandsCalls,
            "probe.adopt answers through its scope-local id map",
        ),
        PendingVector::new(
            "admit/references.json",
            "the same step id in another tree is another step",
            CommandsCalls,
            "probe.sprout creates the child board its creation leaf proposes",
        ),
        PendingVector::new(
            "admit/shape.json",
            "a time argument beyond the bound is clamped to serverNow",
            CommandsCalls,
            "probe.start's time argument is clamped as its call binds",
        ),
        PendingVector::new(
            "admit/shape.json",
            "an instant argument at the bound is admitted",
            CommandsCalls,
            "probe.end's instant argument is bounded as its call binds",
        ),
        PendingVector::new(
            "pull/serve.json",
            "beforePull: probe.tick ends a run started TICK_AFTER_MS ago before the page, and leaves a fresh one open",
            Push,
            "a pull runs probe.tick before its page once the push node binds commands to beforePull",
        ),
    ])
};

pub struct Ledger {
    entries: &'static [(&'static str, Standing)],
    pending: &'static [PendingVector],
}

impl Ledger {
    pub const fn new(entries: &'static [(&'static str, Standing)]) -> Self {
        Self {
            entries,
            pending: &[],
        }
    }

    pub const fn with_pending(self, pending: &'static [PendingVector]) -> Self {
        Self {
            entries: self.entries,
            pending,
        }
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
            findings.extend(self.excuse(&file, run_findings)?);
        }

        Ok(findings)
    }

    // A claimed file's findings without its pending vectors'; one passing or absent is a finding.
    pub fn excuse(
        &self,
        file: &CorpusFile,
        findings: Vec<Finding>,
    ) -> Result<Vec<Finding>, CorpusError> {
        let pending: Vec<&PendingVector> =
            self.pending.iter().filter(|pending| pending.path == file.path().as_str()).collect();
        let is_pending =
            |entry: &EntryName| pending.iter().any(|pending| pending.entry == entry.as_str());

        let mut kept = Vec::new();
        let mut failing = BTreeSet::new();
        for finding in findings {
            match &finding {
                Finding::Mismatch { entry, .. } | Finding::Unanswered { entry, .. }
                    if is_pending(entry) =>
                {
                    failing.insert(entry.clone());
                }
                Finding::Unlisted { .. }
                | Finding::Vanished { .. }
                | Finding::Repeated { .. }
                | Finding::UnclearRole { .. }
                | Finding::OutOfRole { .. }
                | Finding::Unanswered { .. }
                | Finding::AnsweredTwice { .. }
                | Finding::NotInFile { .. }
                | Finding::Mismatch { .. }
                | Finding::PendingPasses { .. } => kept.push(finding),
            }
        }

        let expectations = file.expectations()?;
        for pending in pending {
            let entry = EntryName::new(pending.entry);
            if !expectations.contains_key(&entry) {
                kept.push(Finding::NotInFile {
                    path: file.path().clone(),
                    entry,
                });
                continue;
            }
            if !failing.contains(&entry) {
                kept.push(Finding::PendingPasses {
                    path: file.path().clone(),
                    entry,
                    node: pending.node,
                });
            }
        }
        Ok(kept)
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
