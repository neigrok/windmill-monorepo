use crate::id::{RecordId, ScopeRef};
use crate::json::{Json, ObjectBuilder};
use crate::record::Record;
use crate::row::Row;
use crate::seq::Seq;
use crate::versions::SlotVersion;

// What one admission did to a scope, as a receipt says it: its seq before and after, none while no scope stood, and the rows it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectReceipt {
    scope: ScopeRef,
    before_seq: Option<Seq>,
    seq: Option<Seq>,
    rows: Vec<RowReceipt>,
}

impl EffectReceipt {
    pub fn new(
        scope: ScopeRef,
        before_seq: Option<Seq>,
        seq: Option<Seq>,
        rows: Vec<RowReceipt>,
    ) -> Self {
        Self {
            scope,
            before_seq,
            seq,
            rows,
        }
    }

    pub fn to_json(&self) -> Json {
        let before_seq = self.before_seq.map_or(Json::Null, Seq::to_json);
        let seq = self.seq.map_or(Json::Null, Seq::to_json);
        let rows = self.rows.iter().map(RowReceipt::to_json).collect();

        let receipt = ObjectBuilder::new()
            .str("scope", &self.scope.to_string())
            .json("beforeSeq", before_seq)
            .json("seq", seq)
            .json("rows", Json::Array(rows));
        receipt.object()
    }
}

// One changed row's seqs, and the version of every slot the admission changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowReceipt {
    type_name: Box<str>,
    id: RecordId,
    before_row_seq: Option<Seq>,
    row_seq: Seq,
    slots: Vec<SlotVersion>,
}

impl RowReceipt {
    // Against the row as locked, its seq and its record: no slot for what it keeps, none for a serial, every slot when new.
    pub fn new(locked: Option<(Seq, &Record)>, after: &Row) -> Self {
        let before_row_seq = locked.map(|(seq, _)| seq);
        let before = locked.map(|(_, record)| record);

        Self {
            type_name: after.type_decl().name().into(),
            id: after.id().clone(),
            before_row_seq,
            row_seq: after.seq(),
            slots: SlotVersion::changed(before, after.record()),
        }
    }

    pub fn to_json(&self) -> Json {
        let before_row_seq = self.before_row_seq.map_or(Json::Null, Seq::to_json);
        let slots = self.slots.iter().map(SlotVersion::to_json).collect();

        let receipt = ObjectBuilder::new()
            .str("t", &self.type_name)
            .json("id", self.id.to_json())
            .json("beforeRowSeq", before_row_seq)
            .json("rowSeq", self.row_seq.to_json())
            .json("slots", Json::Array(slots));
        receipt.object()
    }
}
