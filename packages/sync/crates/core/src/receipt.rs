use crate::id::{RecordId, ScopeRef};
use crate::json::{Json, ObjectBuilder};
use crate::record::{ObjectMembers, Record};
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

    // A receipt as the wire carries it: its four members, each of its kind, and no other.
    pub fn parse(receipt: &Json) -> Option<Self> {
        let members = ObjectMembers::new(receipt, &["scope", "beforeSeq", "seq", "rows"]).ok()?;
        let rows = members.get("rows")?.as_array()?.iter().map(RowReceipt::parse);

        Some(Self {
            scope: ScopeRef::new(members.get("scope")?.as_str()?).ok()?,
            before_seq: Seq::parse_nullable(members.get("beforeSeq")?)?,
            seq: Seq::parse_nullable(members.get("seq")?)?,
            rows: rows.collect::<Option<Vec<RowReceipt>>>()?,
        })
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn rows(&self) -> &[RowReceipt] {
        &self.rows
    }

    pub fn before_seq(&self) -> Option<Seq> {
        self.before_seq
    }

    // The scope's seq once the admission was through; none where no scope stood and none was made.
    pub fn seq(&self) -> Option<Seq> {
        self.seq
    }

    // What the receipt says of a record; none where the admission left it alone.
    pub fn row(&self, type_name: &str, id: &RecordId) -> Option<&RowReceipt> {
        self.rows.iter().find(|row| *row.type_name == *type_name && row.id == *id)
    }

    // The receipt under the names its scope and its records go by once a command's answer renamed them.
    pub fn renamed(self, scope: ScopeRef, rows: Vec<RowReceipt>) -> Self {
        Self {
            scope,
            rows,
            ..self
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

    // A row's receipt as the wire carries it: its five members and no other, each slot with a version of its kind.
    pub fn parse(row: &Json) -> Option<Self> {
        let names = ["t", "id", "beforeRowSeq", "rowSeq", "slots"];
        let members = ObjectMembers::new(row, &names).ok()?;

        let slots = members.get("slots")?.as_array()?.iter().map(|slot| {
            let members = ObjectMembers::new(slot, &["slot", "version"]).ok()?;
            SlotVersion::parse(members.get("slot")?, members.get("version")?)
        });

        Some(Self {
            type_name: members.get("t")?.as_str()?.into(),
            id: RecordId::new(members.get("id")?).ok()?,
            before_row_seq: Seq::parse_nullable(members.get("beforeRowSeq")?)?,
            row_seq: Seq::parse(members.get("rowSeq")?)?,
            slots: slots.collect::<Option<Vec<SlotVersion>>>()?,
        })
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    pub fn slots(&self) -> &[SlotVersion] {
        &self.slots
    }

    pub fn before_row_seq(&self) -> Option<Seq> {
        self.before_row_seq
    }

    pub fn row_seq(&self) -> Seq {
        self.row_seq
    }

    pub fn with_id(self, id: RecordId) -> Self {
        Self { id, ..self }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> Json {
        Json::parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn a_receipt_reads_as_the_wire_carries_it_and_writes_the_same_bytes() {
        let created = json(
            r#"{"scope": "tree/b_00000001", "beforeSeq": null, "seq": 2, "rows": [
                {"t": "tag", "id": ["oak", "elm"], "beforeRowSeq": null, "rowSeq": 2, "slots": [
                    {"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000:0:r_aaaaaaaaaaaa"}},
                    {"slot": {"kind": "life"}, "version": {"kind": "stamp", "stamp": "1000:0:r_aaaaaaaaaaaa"}},
                    {"slot": {"kind": "field", "name": "label"}, "version": {"kind": "stamp", "stamp": "2000:0:r_aaaaaaaaaaaa"}},
                    {"slot": {"kind": "text", "name": "memo"}, "version": {"kind": "text", "revision": 2}}]}]}"#,
        );
        let left_alone =
            json(r#"{"scope": "self/probe", "beforeSeq": null, "seq": null, "rows": []}"#);

        let read: Vec<Json> = [&created, &left_alone]
            .map(|receipt| EffectReceipt::parse(receipt).unwrap().to_json())
            .to_vec();

        assert_eq!(read, [created, left_alone]);
    }

    #[test]
    fn a_receipt_that_holds_another_member_or_a_version_of_the_wrong_kind_is_none() {
        let receipt = |scope: &str, row: &str, slot: &str| {
            json(&format!(
                r#"{{"scope": "self/probe", "beforeSeq": 1, "seq": 2{scope}, "rows": [
                    {{"t": "card", "id": "card0001", "beforeRowSeq": 1, "rowSeq": 2{row}, "slots": [
                        {{"slot": {{"kind": "field", "name": "title"}}, "version": {slot}}}]}}]}}"#
            ))
        };
        let stamp = r#"{"kind": "stamp", "stamp": "2000:0:r_aaaaaaaaaaaa"}"#;

        let read = [
            receipt("", "", stamp),
            receipt(r#", "later": 1"#, "", stamp),
            receipt("", r#", "later": 1"#, stamp),
            receipt(
                "",
                "",
                r#"{"kind": "stamp", "stamp": "2000:0:r_aaaaaaaaaaaa", "later": 1}"#,
            ),
            receipt("", "", r#"{"kind": "text", "revision": 2}"#),
            receipt("", "", r#"{"kind": "stamp", "stamp": "0:0:"}"#),
        ]
        .map(|receipt| EffectReceipt::parse(&receipt).is_some());

        assert_eq!(read, [true, false, false, false, false, false]);
    }

    #[test]
    fn a_receipt_without_one_of_its_members_is_none() {
        let whole = r#"{"scope": "self/probe", "beforeSeq": 1, "seq": 2, "rows": []}"#;
        let without = |member: &str| {
            let receipt = json(whole);
            let kept = receipt.as_object().unwrap().members().iter();
            let kept = kept.filter(|(name, _)| &**name != member).cloned().collect();
            Json::Object(crate::json::Object::new(kept))
        };

        let read = ["none", "scope", "beforeSeq", "seq", "rows"]
            .map(|member| EffectReceipt::parse(&without(member)).is_some());

        assert_eq!(read, [true, false, false, false, false]);
    }
}
