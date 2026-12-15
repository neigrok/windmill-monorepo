use std::collections::BTreeSet;

use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::families;
use crate::families::join::RegisterFamily;
use crate::findings::Finding;
use crate::names::EntryName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    Constants,
    Jcs,
    StampCodec,
    StampOrder,
    Hlc,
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
    Admit,
    Requests,
    PullServe,
    PullHello,
    PushServe,
    Protocol,
    EnvelopeCredentials,
    EnvelopeBodies,
    EnvelopeVersions,
}

impl Runner {
    pub fn run(self, file: &CorpusFile) -> Result<Run, CorpusError> {
        let answers = match self {
            Self::Constants => families::constants::answers(),
            Self::Jcs => families::jcs::answers(file)?,
            Self::StampCodec => families::stamp::codec(file)?,
            Self::StampOrder => families::stamp::order(file)?,
            Self::Hlc => families::hlc::operations(file)?,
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
            Self::Admit => families::admit::admissions(file)?,
            Self::Requests => families::requests::calls(file)?,
            Self::PullServe => families::pull::serves(file)?,
            Self::PullHello => families::pull::hellos(file)?,
            Self::PushServe => families::push::serves(file)?,
            Self::Protocol => families::protocol::transcripts(file)?,
            Self::EnvelopeCredentials => families::envelope::credentials(file)?,
            Self::EnvelopeBodies => families::envelope::bodies(file)?,
            Self::EnvelopeVersions => families::envelope::versions(file)?,
        };

        Ok(Run::new(answers))
    }
}

pub struct Run {
    answers: Vec<(EntryName, Json)>,
}

impl Run {
    pub fn new(answers: Vec<(EntryName, Json)>) -> Self {
        Self { answers }
    }

    pub fn findings(&self, file: &CorpusFile) -> Result<Vec<Finding>, CorpusError> {
        let expectations = file.expectations()?;
        let mut answered_entries = BTreeSet::new();
        let mut findings = Vec::new();

        for (entry, answer) in &self.answers {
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
            let answered = Canonical::new(answer);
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
            (EntryName::new("first"), passed.clone()),
            (EntryName::new("third"), failed),
            (EntryName::new("fourth"), passed.clone()),
            (EntryName::new("first"), passed),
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
