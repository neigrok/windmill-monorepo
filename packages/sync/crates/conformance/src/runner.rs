use std::collections::BTreeSet;

use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_replica::views::view::ViewKind;
use sync_server::ports::store::Store;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::families;
use crate::families::join::RegisterFamily;
use crate::findings::Finding;
use crate::names::EntryName;
use crate::stores::CorpusStore;

// A family that needs no store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    Constants,
    Jcs,
    StampCodec,
    StampOrder,
    Hlc,
    HlcOffset,
    HlcJump,
    DeriveIds,
    RegistryRefusals,
    RegistryIds,
    RegistryReferences,
    IdentitySeeded,
    JoinLww,
    JoinFww,
    JoinRanked,
    JoinLife,
    JoinBorn,
    JoinRecord,
    DigestRow,
    DigestScope,
    TextTokens,
    TextScript,
    TextDiff3,
    TextMerge,
    IdentityTable,
    MachineScope,
    MachineIntent,
    MachineReplica,
    EnvelopeCredentials,
    EnvelopeBodies,
    EnvelopeVersions,
    FracindexBetween,
    FracindexDrop,
    ViewDrawn,
    ViewStored,
    RefsTraversal,
    RefusalPullFaults,
    AccountChange,
}

impl Runner {
    pub fn run(self, file: &CorpusFile) -> Result<Run, CorpusError> {
        let answers = match self {
            Self::Constants => families::constants::answers(),
            Self::Jcs => families::jcs::answers(file)?,
            Self::StampCodec => families::stamp::codec(file)?,
            Self::StampOrder => families::stamp::order(file)?,
            Self::Hlc => families::hlc::operations(file)?,
            Self::HlcOffset => families::hlc::offsets(file)?,
            Self::HlcJump => families::hlc::jumps(file)?,
            Self::DeriveIds => families::derive::ids(file)?,
            Self::RegistryRefusals => families::registry::refusals(file)?,
            Self::RegistryIds => families::registry::ids(file)?,
            Self::RegistryReferences => families::registry::references(file)?,
            Self::IdentitySeeded => families::identity::seeded(file)?,
            Self::JoinLww => families::join::registers(file, RegisterFamily::Lww)?,
            Self::JoinFww => families::join::registers(file, RegisterFamily::Fww)?,
            Self::JoinRanked => families::join::registers(file, RegisterFamily::Ranked)?,
            Self::JoinLife => families::join::lives(file)?,
            Self::JoinBorn => families::join::borns(file)?,
            Self::JoinRecord => families::join::records(file)?,
            Self::DigestRow => families::digest::rows(file)?,
            Self::DigestScope => families::digest::scopes(file)?,
            Self::TextTokens => families::text::tokens(file)?,
            Self::TextScript => families::text::scripts(file)?,
            Self::TextDiff3 => families::text::diff3(file)?,
            Self::TextMerge => families::text::merges(file)?,
            Self::IdentityTable => families::identity::table(file)?,
            Self::MachineScope => families::machine::scope_moves(file)?,
            Self::MachineIntent => families::machine::intent_moves(file)?,
            Self::MachineReplica => families::machine::replica_moves(file)?,
            Self::EnvelopeCredentials => families::envelope::credentials(file)?,
            Self::EnvelopeBodies => families::envelope::bodies(file)?,
            Self::EnvelopeVersions => families::envelope::versions(file)?,
            Self::FracindexBetween => families::fracindex::between(file)?,
            Self::FracindexDrop => families::fracindex::drops(file)?,
            Self::ViewDrawn => families::view::views(file, ViewKind::Drawn)?,
            Self::ViewStored => families::view::views(file, ViewKind::Stored)?,
            Self::RefsTraversal => families::references::traversal(file)?,
            Self::RefusalPullFaults => families::pull_faults::runs(file)?,
            Self::AccountChange => families::account_change::next_steps(file)?,
        };

        let answers = answers.into_iter().map(|(entry, json)| Answer::new(entry, json));
        Ok(Run::new(answers.collect()))
    }
}

// A family that serves states held in a store: each vector over its own, or a script over one server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreRunner {
    Vectors(VectorFamily),
    Script,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VectorFamily {
    Admit,
    Requests,
    Pull,
    Hello,
    Push,
    Death,
}

impl StoreRunner {
    pub async fn run<C>(self, file: &CorpusFile, stores: &C) -> Result<Run, CorpusError>
    where
        C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
    {
        let Self::Vectors(family) = self else {
            return families::protocol::transcript(file, stores).await;
        };

        let mut answers = Vec::new();
        for vector in file.vectors()? {
            let json = match family {
                VectorFamily::Admit => families::admit::admission(file, vector, stores).await?,
                VectorFamily::Requests => families::requests::calls(file, vector, stores).await?,
                VectorFamily::Pull => families::pull::served(file, vector, stores).await?,
                VectorFamily::Hello => families::pull::greeted(file, vector, stores).await?,
                VectorFamily::Push => families::push::served(file, vector, stores).await?,
                VectorFamily::Death => families::live::death(file, vector, stores).await?,
            };

            let statements = stores.take_statements().await?;
            let answer = Answer::new(vector.name().clone(), json);
            answers.push(answer.with_statements(statements));
        }
        Ok(Run::new(answers))
    }
}

// What a family answers at one entry of a file, and the statements its store sent for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    entry: EntryName,
    json: Json,
    statements: usize,
}

impl Answer {
    pub fn new(entry: EntryName, json: Json) -> Self {
        Self {
            entry,
            json,
            statements: 0,
        }
    }

    pub fn with_statements(self, statements: usize) -> Self {
        Self { statements, ..self }
    }

    pub fn entry(&self) -> &EntryName {
        &self.entry
    }

    pub fn statements(&self) -> usize {
        self.statements
    }
}

pub struct Run {
    answers: Vec<Answer>,
}

impl Run {
    pub fn new(answers: Vec<Answer>) -> Self {
        Self { answers }
    }

    pub fn entries(&self) -> BTreeSet<EntryName> {
        self.answers.iter().map(|answer| answer.entry().clone()).collect()
    }

    pub fn answer(&self, entry: &EntryName) -> Option<&Answer> {
        self.answers.iter().find(|answer| answer.entry() == entry)
    }

    pub fn statements(&self) -> usize {
        self.answers.iter().map(Answer::statements).sum()
    }

    pub fn findings(&self, file: &CorpusFile) -> Result<Vec<Finding>, CorpusError> {
        let expectations = file.expectations()?;
        let mut answered_entries = BTreeSet::new();
        let mut findings = Vec::new();

        for answer in &self.answers {
            let entry = &answer.entry;
            if !answered_entries.insert(entry) {
                findings.push(Finding::AnsweredTwice {
                    path: file.path().clone(),
                    entry: entry.clone(),
                });
                continue;
            }

            let Some(expectation) = expectations.get(entry) else {
                findings.push(Finding::NotInFile {
                    path: file.path().clone(),
                    entry: entry.clone(),
                });
                continue;
            };

            let expected = Canonical::new(expectation);
            let answered = Canonical::new(&answer.json);
            if expected != answered {
                findings.push(Finding::Mismatch {
                    path: file.path().clone(),
                    entry: entry.clone(),
                    expected: expected.as_str().into(),
                    answered: answered.as_str().into(),
                });
            }
        }

        let unanswered =
            expectations.keys().filter(|entry| !answered_entries.contains(entry)).map(|entry| {
                Finding::Unanswered {
                    path: file.path().clone(),
                    entry: entry.clone(),
                }
            });
        findings.extend(unanswered);

        Ok(findings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::Document;
    use crate::names::CorpusPath;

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
            Answer::new(EntryName::new("first"), passed.clone()),
            Answer::new(EntryName::new("third"), failed),
            Answer::new(EntryName::new("fourth"), passed.clone()),
            Answer::new(EntryName::new("first"), passed),
        ]);

        let findings = run.findings(&file).unwrap();

        assert_eq!(
            findings,
            [
                Finding::Mismatch {
                    path: path.clone(),
                    entry: EntryName::new("third"),
                    expected: r#"{"ok":true}"#.into(),
                    answered: r#"{"ok":false}"#.into(),
                },
                Finding::NotInFile {
                    path: path.clone(),
                    entry: EntryName::new("fourth"),
                },
                Finding::AnsweredTwice {
                    path: path.clone(),
                    entry: EntryName::new("first"),
                },
                Finding::Unanswered {
                    path,
                    entry: EntryName::new("second"),
                },
            ]
        );
    }
}
