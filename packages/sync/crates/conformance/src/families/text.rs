use std::collections::BTreeMap;

use sync_core::delta::{TextBase, TextWrite};
use sync_core::errors::MergeError;
use sync_core::json::{Json, Object};
use sync_core::record::Text;
use sync_core::seq::Seq;
use sync_core::text::diff3::Diff3;
use sync_core::text::merge::MergedText;
use sync_core::text::script::{EditScript, ScriptWork};
use sync_core::text::tokens::Tokens;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;

// text/tokens: a text's tokens.
pub fn tokens(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let Some(text) = vector.input().get("text").and_then(Json::as_str) else {
            return Err(file.malformed(vector, "text is not a string"));
        };

        let tokens = Tokens::new(text);
        let tokens = tokens.tokens().iter().map(|token| Json::String(token.text().into()));

        let members = BTreeMap::from([(Box::from("tokens"), Json::Array(tokens.collect()))]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

// text/script: the edit script from a's tokens to b's.
pub fn scripts(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let input = vector.input();
        let a = input.get("a").and_then(Json::as_str);
        let b = input.get("b").and_then(Json::as_str);
        let (Some(a), Some(b)) = (a, b) else {
            return Err(file.malformed(vector, "a and b are not strings"));
        };

        let from = Tokens::new(a);
        let to = Tokens::new(b);
        let work = ScriptWork::new(&from, &to)
            .map_err(|_| file.malformed(vector, "the script is over MERGE_WORK_CELLS"))?;
        let script = EditScript::new(work);
        let steps = script.steps().map(|step| {
            let op = Json::String(step.op().name().into());
            let token = Json::String(step.token().text().into());
            Json::Array(Box::new([op, token]))
        });

        let members = BTreeMap::from([(Box::from("script"), Json::Array(steps.collect()))]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

// text/diff3: the merge of head and mine over base.
pub fn diff3(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let input = vector.input();
        let base = input.get("base").and_then(Json::as_str);
        let head = input.get("head").and_then(Json::as_str);
        let mine = input.get("mine").and_then(Json::as_str);
        let (Some(base), Some(head), Some(mine)) = (base, head, mine) else {
            return Err(file.malformed(vector, "base, head and mine are not strings"));
        };

        let diff3 = Diff3::new(&Tokens::new(base), &Tokens::new(head), &Tokens::new(mine));

        let members = BTreeMap::from([
            (Box::from("text"), Json::String(diff3.text().into())),
            (Box::from("conflict"), Json::Bool(diff3.conflict())),
        ]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

// text/merge: a text write merged into the stored text, or refused.
pub fn merges(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let input = vector.input();
        let stored = input.get("stored").and_then(|stored| Text::decode(stored).ok());
        let Some(stored) = stored else {
            return Err(file.malformed(vector, "stored is not a text value"));
        };

        let mine = input.get("mine").unwrap_or(&Json::Null);
        let base = input.get("base").unwrap_or(&Json::Null);
        let write = BTreeMap::from([
            (Box::from("text"), mine.clone()),
            (Box::from("base"), base.clone()),
        ]);
        let write = TextWrite::decode(&Json::Object(Object::new(write)));
        let Ok(write) = write else {
            return Err(file.malformed(vector, "mine and base are not a text write"));
        };

        let revisions = input.get("revisions").and_then(Json::as_array);
        let Some(revisions) = revisions else {
            return Err(file.malformed(vector, "revisions is not a list"));
        };
        let kept: Option<BTreeMap<Seq, &str>> = revisions
            .iter()
            .map(|revision| {
                let rev = revision.get("rev").and_then(Seq::parse)?;
                let text = revision.get("text").and_then(Json::as_str)?;
                Some((rev, text))
            })
            .collect();
        let Some(kept) = kept else {
            return Err(file.malformed(vector, "a revision is not {rev, text}"));
        };
        let base_revision = match write.base() {
            TextBase::Rev(rev) => kept.get(rev).copied(),
            TextBase::Text(_) => None,
        };

        let members = match MergedText::new(&stored, &write, base_revision) {
            Ok(merged) => BTreeMap::from([
                (Box::from("text"), Json::String(merged.text().into())),
                (Box::from("conflict"), Json::Bool(merged.conflict())),
                (Box::from("merged"), Json::Bool(merged.merged())),
                (
                    Box::from("baseText"),
                    Json::String(merged.base_text().into()),
                ),
            ]),
            Err(MergeError::BaseUnknown { .. }) => {
                BTreeMap::from([(Box::from("refuse"), Json::String("base-unknown".into()))])
            }
        };
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}
