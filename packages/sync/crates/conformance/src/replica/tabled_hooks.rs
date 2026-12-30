use std::collections::BTreeSet;

use sync_core::id::ProductName;
use sync_core::json::Json;
use sync_replica::hooks::answered_push::{
    HeardResult, HeardResults, KeptRow, RenamedRecord, ResultEdits,
};
use sync_replica::hooks::questions::{Hook, Hooks, MetRows, ProductHooks, RowValues};

use crate::replica::probe_hooks::ProbeHooks;

// The probe's hooks in an answer, as a vector's two tables say them: `pushAnswers`, what it does with a result by the command its entry carried and how it ended, and `renameDeviceKeys`, where a row goes once a record has another name. A table a vector does not have is a hook the probe does not register. Every other hook is the probe's own.
#[derive(Clone, Debug)]
pub struct TabledHooks {
    push_answers: Option<Vec<Json>>,
    renamed_keys: Option<Vec<Json>>,
}

impl TabledHooks {
    // The tables of a vector's input; none where it has neither.
    pub fn new(input: &Json) -> Option<Self> {
        let table = |name: &str| input.get(name).and_then(Json::as_array).map(<[Json]>::to_vec);
        let push_answers = table("pushAnswers");
        let renamed_keys = table("renameDeviceKeys");
        let tabled = push_answers.is_some() || renamed_keys.is_some();

        tabled.then_some(Self {
            push_answers,
            renamed_keys,
        })
    }
}

impl ProductHooks for TabledHooks {
    fn hooks(&self) -> Hooks {
        let probe = || match ProductName::new("probe") {
            Ok(probe) => probe,
            Err(_) => unreachable!("the probe's name is a product's"),
        };
        let kinds = ["picture", "rack"];

        let mut hooks = ProbeHooks.hooks();
        if self.push_answers.is_some() {
            hooks = hooks.with_hook(Hook::PushResults, probe(), &kinds);
        }
        if self.renamed_keys.is_some() {
            hooks = hooks.with_hook(Hook::RenamedRows, probe(), &kinds);
        }
        hooks
    }

    fn pending_rows(&self, product: &ProductName, rows: &RowValues) -> BTreeSet<Box<str>> {
        ProbeHooks.pending_rows(product, rows)
    }

    fn adopted_rows(&self, product: &ProductName, met: &MetRows) -> RowValues {
        ProbeHooks.adopted_rows(product, met)
    }

    fn ending_rows(&self, product: &ProductName, rows: &RowValues) -> BTreeSet<Box<str>> {
        ProbeHooks.ending_rows(product, rows)
    }

    // The first line of the table for the command and how it ended says the rows, `{n}` in a key and `{epoch}` in a text for the result's own, and the command whose notices go.
    fn push_result(
        &self,
        _product: &ProductName,
        heard: &HeardResult,
        over: &HeardResults,
    ) -> ResultEdits {
        let command = heard.command().and_then(|command| command.get("name"));
        let command = command.unwrap_or(&Json::Null);
        let ended = heard.result().get("s");
        let mut table = self.push_answers.iter().flatten();
        let told =
            table.find(|told| told.get("command") == Some(command) && told.get("s") == ended);
        let Some(told) = told else {
            return ResultEdits::default();
        };

        let n = heard.result().get("n").and_then(Json::as_number);
        let n = n.and_then(|n| n.safe_count()).unwrap_or_default().to_string();
        let mut edits = ResultEdits::default();
        for row in told.get("rows").and_then(Json::as_array).unwrap_or_default() {
            let row_key = row.get("key").and_then(Json::as_str).unwrap_or_default();
            let row_key = row_key.replace("{n}", &n);
            edits = match row.get("value") {
                Some(Json::Null) | None => edits.without_row(&row_key),
                Some(Json::String(text)) => {
                    let text = text.replace("{epoch}", heard.epoch());
                    edits.with_row(&row_key, Json::String(text.into()))
                }
                Some(value) => edits.with_row(&row_key, value.clone()),
            };
        }

        if let Some(dismissed) = told.get("dismiss") {
            for (id, content) in over.notices() {
                if content.get("cmd").and_then(|cmd| cmd.get("name")) == Some(dismissed) {
                    edits = edits.dismissing(id);
                }
            }
        }
        edits
    }

    // The first line of the table for the record's type and the row's key says where the row goes, `{from}` and `{to}` for the two ids.
    fn renamed_row(
        &self,
        product: &ProductName,
        renamed: &RenamedRecord,
        row_key: &str,
        value: &Json,
    ) -> KeptRow {
        let from = renamed.from().id().text().unwrap_or_default();
        let to = renamed.to().id().text().unwrap_or_default();
        let spelled = |text: &str| text.replace("{from}", &from).replace("{to}", &to);

        let mut table = self.renamed_keys.iter().flatten();
        let told = table.find(|told| {
            let text = |member: &str| told.get(member).and_then(Json::as_str);
            text("product") == Some(product.as_str())
                && text("type") == Some(renamed.from().type_name())
                && text("key").map(spelled).as_deref() == Some(row_key)
        });
        match told {
            Some(told) => {
                let moved = told.get("to").and_then(Json::as_str).map(spelled);
                KeptRow::new(moved.as_deref(), value.clone())
            }
            None => KeptRow::new(Some(row_key), value.clone()),
        }
    }

    fn landed_row(
        &self,
        _product: &ProductName,
        _row_key: &str,
        _kept: &Json,
        _moved: &Json,
    ) -> Json {
        unreachable!("the corpus has no hook that merges rows, so none is registered")
    }
}
