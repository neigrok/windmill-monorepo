use std::collections::{BTreeMap, BTreeSet};

use sync_core::json::{Json, Object, ObjectBuilder};

use crate::hooks::questions::RowValues;
use crate::model::references::RecordName;

// One result of a push as a product hears it, before it is applied: the command its entry carried, none where it carried none, the result as the server said it, and the epoch of the answer.
#[derive(Clone, Debug, PartialEq)]
pub struct HeardResult {
    command: Option<Json>,
    result: Json,
    epoch: Box<str>,
}

impl HeardResult {
    pub fn new(command: Option<Json>, result: Json, epoch: &str) -> Self {
        Self {
            command,
            result,
            epoch: epoch.into(),
        }
    }

    pub fn command(&self) -> Option<&Json> {
        self.command.as_ref()
    }

    pub fn result(&self) -> &Json {
        &self.result
    }

    pub fn epoch(&self) -> &str {
        &self.epoch
    }

    pub fn to_json(&self) -> Json {
        ObjectBuilder::new()
            .json("command", self.command.clone().unwrap_or(Json::Null))
            .str("epoch", &self.epoch)
            .json("result", self.result.clone())
            .object()
    }
}

// The next results of an answer, in the order they are applied, with what the product may change by them: its device rows of the kinds its hook reads, and what each notice nobody dismissed tells, by the notice's id. Each result is heard over what the one before it left.
#[derive(Clone, Debug, PartialEq)]
pub struct HeardResults {
    results: Vec<HeardResult>,
    rows: RowValues,
    notices: BTreeMap<Box<str>, Json>,
}

impl HeardResults {
    pub fn new(
        results: Vec<HeardResult>,
        rows: RowValues,
        notices: BTreeMap<Box<str>, Json>,
    ) -> Self {
        Self {
            results,
            rows,
            notices,
        }
    }

    pub fn results(&self) -> &[HeardResult] {
        &self.results
    }

    pub fn rows(&self) -> &RowValues {
        &self.rows
    }

    pub fn notices(&self) -> &BTreeMap<Box<str>, Json> {
        &self.notices
    }

    // The same once the product answered one of them: the next is heard over it.
    pub(crate) fn edited(mut self, edits: &ResultEdits) -> Self {
        let mut rows = self.rows.rows().clone();
        for (row_key, value) in &edits.rows {
            match value {
                Some(value) => rows.insert(row_key.clone(), value.clone()),
                None => rows.remove(row_key),
            };
        }
        self.rows = RowValues::new(rows);
        self.notices.retain(|id, _| !edits.dismissed.contains(id));
        self
    }

    pub fn to_json(&self) -> Json {
        let results = self.results.iter().map(HeardResult::to_json);
        ObjectBuilder::new()
            .json("notices", Json::Object(Object::new(self.notices.clone())))
            .json("results", Json::Array(results.collect()))
            .json("rows", self.rows.to_json())
            .object()
    }
}

// What a product does with one result: the rows it puts, those it drops, and the notices it dismisses, by their ids.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResultEdits {
    rows: BTreeMap<Box<str>, Option<Json>>,
    dismissed: BTreeSet<Box<str>>,
}

impl ResultEdits {
    pub fn with_row(mut self, row_key: &str, value: Json) -> Self {
        self.rows.insert(row_key.into(), Some(value));
        self
    }

    pub fn without_row(mut self, row_key: &str) -> Self {
        self.rows.insert(row_key.into(), None);
        self
    }

    pub fn dismissing(mut self, notice: &str) -> Self {
        self.dismissed.insert(notice.into());
        self
    }

    // Its form: `put`, the rows by their keys, `drop`, a list of keys, and `dismiss`, a list of ids. One it leaves out is none.
    pub fn decode(edits: &Json) -> Option<Self> {
        let edits = edits.as_object().filter(|it| it.holds_only(&["dismiss", "drop", "put"]))?;
        let named = |member: &str| match edits.get(member) {
            Some(named) => {
                let named = named.as_array()?.iter().map(|name| name.as_str().map(Box::from));
                named.collect::<Option<BTreeSet<Box<str>>>>()
            }
            None => Some(BTreeSet::new()),
        };

        let put = match edits.get("put") {
            Some(put) => RowValues::decode(put)?,
            None => RowValues::default(),
        };
        let put = put.rows().iter().map(|(row_key, value)| (row_key.clone(), Some(value.clone())));
        let dropped = named("drop")?.into_iter().map(|row_key| (row_key, None));

        Some(Self {
            rows: put.chain(dropped).collect(),
            dismissed: named("dismiss")?,
        })
    }

    pub fn rows(&self) -> &BTreeMap<Box<str>, Option<Json>> {
        &self.rows
    }

    pub fn dismissed(&self) -> &BTreeSet<Box<str>> {
        &self.dismissed
    }

    pub fn to_json(&self) -> Json {
        let put = self.rows.iter().filter_map(|(key, value)| Some((key.clone(), value.clone()?)));
        let dropped = self.rows.iter().filter(|(_, value)| value.is_none());
        let dropped = dropped.map(|(key, _)| Json::String(key.clone()));
        let dismissed = self.dismissed.iter().cloned().map(Json::String);

        ObjectBuilder::new()
            .json("dismiss", Json::Array(dismissed.collect()))
            .json("drop", Json::Array(dropped.collect()))
            .json("put", Json::Object(Object::new(put.collect())))
            .object()
    }
}

// A record the server knew under another name than a command called it by, and the product's rows, which may name it by the old one.
#[derive(Clone, Debug, PartialEq)]
pub struct RenamedRecord {
    from: RecordName,
    to: RecordName,
    rows: RowValues,
}

impl RenamedRecord {
    pub fn new(from: RecordName, to: RecordName, rows: RowValues) -> Self {
        Self { from, to, rows }
    }

    pub fn from(&self) -> &RecordName {
        &self.from
    }

    pub fn to(&self) -> &RecordName {
        &self.to
    }

    pub fn rows(&self) -> &RowValues {
        &self.rows
    }

    pub fn to_json(&self) -> Json {
        ObjectBuilder::new()
            .json("from", self.from.id().to_json())
            .json("rows", self.rows.to_json())
            .str("t", self.from.type_name())
            .json("to", self.to.id().to_json())
            .object()
    }
}

// A row once its product renamed the record in it: its value, and the key it is kept under, none where it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct KeptRow {
    row_key: Option<Box<str>>,
    value: Json,
}

impl KeptRow {
    pub fn new(row_key: Option<&str>, value: Json) -> Self {
        Self {
            row_key: row_key.map(Box::from),
            value,
        }
    }

    pub fn decode(kept: &Json) -> Option<Self> {
        let kept = kept.as_object().filter(|kept| kept.holds_only(&["key", "value"]))?;
        let row_key = match kept.get("key")? {
            Json::Null => None,
            Json::String(row_key) => Some(&**row_key),
            Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => return None,
        };
        Some(Self::new(row_key, kept.get("value")?.clone()))
    }

    pub fn row_key(&self) -> Option<&str> {
        self.row_key.as_deref()
    }

    pub fn value(&self) -> &Json {
        &self.value
    }

    pub fn to_json(&self) -> Json {
        let row_key = self.row_key.clone().map_or(Json::Null, Json::String);
        ObjectBuilder::new().json("key", row_key).json("value", self.value.clone()).object()
    }
}

// Rows that came to stand under one key: the one that holds it, and those that moved onto it, in the order they did.
#[derive(Clone, Debug, PartialEq)]
pub struct LandedRows {
    kept: Json,
    moved: Vec<Json>,
}

impl LandedRows {
    pub fn new(kept: Json) -> Self {
        Self {
            kept,
            moved: Vec::new(),
        }
    }

    pub fn with_moved(mut self, moved: Json) -> Self {
        self.moved.push(moved);
        self
    }

    pub fn kept(&self) -> &Json {
        &self.kept
    }

    pub fn moved(&self) -> &[Json] {
        &self.moved
    }

    pub fn to_json(&self) -> Json {
        ObjectBuilder::new()
            .json("kept", self.kept.clone())
            .json("moved", Json::Array(self.moved.clone().into()))
            .object()
    }
}
