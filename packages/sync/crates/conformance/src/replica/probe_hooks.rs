use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::ProductName;
use sync_core::json::Json;
use sync_replica::hooks::answered_push::{
    HeardResult, HeardResults, KeptRow, RenamedRecord, ResultEdits,
};
use sync_replica::hooks::questions::{Hook, Hooks, MetRows, ProductHooks, RowValues};

// The probe's hooks, which every host of the proof answers with: a question comes only where its replica registered them. What a row says of itself decides, so the reference's own hooks are written the same way. A row holds work where its value says `work`, and ends with a sign-out where it says `ends`. Two racks that meet become one with the members of both, the account's where both have one; a picture is no hook's to merge.
pub struct ProbeHooks;

impl ProbeHooks {
    fn rows_that_say(rows: &RowValues, word: &str) -> BTreeSet<Box<str>> {
        let rows = rows.rows().iter();
        let said = rows.filter(|(_, value)| value.get(word) == Some(&Json::Bool(true)));
        said.map(|(row_key, _)| row_key.clone()).collect()
    }
}

impl ProductHooks for ProbeHooks {
    fn hooks(&self) -> Hooks {
        let probe = || match ProductName::new("probe") {
            Ok(probe) => probe,
            Err(_) => unreachable!("the probe's name is a product's"),
        };
        Hooks::default()
            .with_hook(Hook::PendingRows, probe(), &["rack", "picture"])
            .with_hook(Hook::AdoptedRows, probe(), &["rack"])
            .with_hook(Hook::EndingRows, probe(), &["picture"])
    }

    fn pending_rows(&self, _product: &ProductName, rows: &RowValues) -> BTreeSet<Box<str>> {
        Self::rows_that_say(rows, "work")
    }

    fn adopted_rows(&self, _product: &ProductName, met: &MetRows) -> RowValues {
        let mut adopted: BTreeMap<Box<str>, Json> = met.incoming().rows().clone();
        for (row_key, kept) in met.kept().rows() {
            let merged = match (
                adopted.get(row_key).and_then(Json::as_object),
                kept.as_object(),
            ) {
                (Some(incoming), Some(own)) => {
                    let members = incoming.members().iter().chain(own.members()).cloned();
                    RowValues::new(members.collect()).to_json()
                }
                (Some(_), None) | (None, Some(_)) | (None, None) => kept.clone(),
            };
            adopted.insert(row_key.clone(), merged);
        }
        RowValues::new(adopted)
    }

    fn ending_rows(&self, _product: &ProductName, rows: &RowValues) -> BTreeSet<Box<str>> {
        Self::rows_that_say(rows, "ends")
    }

    fn push_result(
        &self,
        _product: &ProductName,
        _result: &HeardResult,
        _over: &HeardResults,
    ) -> ResultEdits {
        unreachable!("the probe hears a result by a vector's table alone")
    }

    fn renamed_row(
        &self,
        _product: &ProductName,
        _renamed: &RenamedRecord,
        _row_key: &str,
        _value: &Json,
    ) -> KeptRow {
        unreachable!("the probe renames a row by a vector's table alone")
    }

    fn landed_row(
        &self,
        _product: &ProductName,
        _row_key: &str,
        _kept: &Json,
        _moved: &Json,
    ) -> Json {
        unreachable!("the corpus has no hook that merges rows")
    }
}
