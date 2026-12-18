use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sync_core::clock::SkewBound;
use sync_core::declarations::commands::CommandDecl;
use sync_core::declarations::fields::{FieldDecl, FieldKind, Writer};
use sync_core::declarations::identity::IdentityKind;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{FieldId, RecordId, RecordKey};
use sync_core::json::Json;
use sync_core::record::{Born, LifeState, ObjectMembers, Record};
use sync_core::stamp::Stamp;
use sync_core::versions::{Footprint, Slot, SlotVersion};

use crate::ports::store::ExpectedEpoch;

// §6.4: what an engine restore asks for, typed at step 2. A restore the law calls `invalid` is none.
#[derive(Clone, Debug, PartialEq)]
pub struct Restore {
    expected_epoch: ExpectedEpoch,
    operations: Vec<Operation>,
    slots: Vec<(RecordKey, Slot)>,
}

// One operation on one record of the command's scope.
#[derive(Clone, Debug, PartialEq)]
pub struct Operation {
    type_decl: Arc<TypeDecl>,
    id: RecordId,
    kind: OperationKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum OperationKind {
    Slot {
        expected: ExpectedSlot,
        before: Preimage,
    },
    CreatedRecord(Footprint),
    CreateRecord(Values),
}

// What the slot must still hold: the version its act wrote, or nothing, in the record of that birth.
#[derive(Clone, Debug, PartialEq)]
pub enum ExpectedSlot {
    At(SlotVersion),
    Unset { slot: Slot, born: Option<Stamp> },
}

// What an operation writes back into its slot. A life brings its record's values back where its death
// kept none.
#[derive(Clone, Debug, PartialEq)]
pub enum Preimage {
    Life { state: LifeState, values: Values },
    Register { field: FieldId, value: Json },
    Text { field: FieldId, text: Box<str> },
}

// The client values of one record, each on its field's domain.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values {
    registers: BTreeMap<FieldId, Json>,
    texts: BTreeMap<FieldId, Box<str>>,
}

impl Restore {
    const MEMBERS: [&str; 2] = ["expectedEpoch", "operations"];

    // At least one operation, each on a type the command predicts, and one at most writing back a slot.
    pub fn parse(
        registry: &Registry,
        declared: &CommandDecl,
        args: &Json,
        skew: &SkewBound,
    ) -> Option<Self> {
        let members = ObjectMembers::new(args, &Self::MEMBERS).ok()?;
        let expected_epoch = ExpectedEpoch::parse(members.get("expectedEpoch")?)?;

        let mut operations = Vec::new();
        let mut written_back = BTreeSet::new();
        for operation in members.get("operations")?.as_array()? {
            let operation = Operation::parse(registry, declared, operation, skew)?;
            if let OperationKind::Slot { expected, .. } = operation.kind() {
                let is_first = written_back.insert((operation.key(), expected.slot()));
                if !is_first {
                    return None;
                }
            }
            operations.push(operation);
        }

        let slots =
            operations.iter().map(|operation| (operation.key(), operation.slot())).collect();
        (!operations.is_empty()).then_some(Self {
            expected_epoch,
            operations,
            slots,
        })
    }

    pub fn expected_epoch(&self) -> &ExpectedEpoch {
        &self.expected_epoch
    }

    pub fn operations(&self) -> &[Operation] {
        &self.operations
    }

    // The slot each operation writes where it holds.
    pub fn slots(&self) -> &[(RecordKey, Slot)] {
        &self.slots
    }
}

impl Operation {
    pub fn parse(
        registry: &Registry,
        declared: &CommandDecl,
        operation: &Json,
        skew: &SkewBound,
    ) -> Option<Self> {
        let type_decl = registry.type_decl(operation.get("t")?.as_str()?)?;
        if !declared.predicts().contains(&type_decl.id()) {
            return None;
        }

        let id = operation.get("id")?;
        registry.check_id(type_decl, id).ok()?;
        let id = RecordId::new(id).ok()?;

        Some(Self {
            type_decl: Arc::clone(type_decl),
            id,
            kind: OperationKind::parse(registry, type_decl, operation, skew)?,
        })
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    pub fn kind(&self) -> &OperationKind {
        &self.kind
    }

    pub fn key(&self) -> RecordKey {
        RecordKey::new(self.type_decl.id(), self.id.clone())
    }

    // The slot it writes where it holds, a record created or taken back being written at its life.
    pub fn slot(&self) -> Slot {
        match &self.kind {
            OperationKind::Slot { expected, .. } => expected.slot(),
            OperationKind::CreatedRecord(_) | OperationKind::CreateRecord(_) => Slot::Life,
        }
    }

    // The declaration of a field its values name.
    pub fn field(&self, id: FieldId) -> &FieldDecl {
        let Some(field) = self.type_decl.field_by_id(id) else {
            unreachable!("an operation names its own type's fields alone");
        };
        field
    }
}

impl OperationKind {
    const SLOT_MEMBERS: [&str; 7] = ["before", "expected", "id", "kind", "slot", "t", "values"];
    const CREATED_RECORD_MEMBERS: [&str; 5] = ["footprint", "id", "kind", "rowSeq", "t"];
    const CREATE_RECORD_MEMBERS: [&str; 4] = ["id", "kind", "t", "values"];

    pub fn parse(
        registry: &Registry,
        type_decl: &TypeDecl,
        operation: &Json,
        skew: &SkewBound,
    ) -> Option<Self> {
        match operation.get("kind")?.as_str()? {
            "field" => {
                let members = ObjectMembers::new(operation, &Self::SLOT_MEMBERS).ok()?;
                let slot = members.get("slot")?;
                let before = members.get("before")?;
                let values = members.get("values");

                Some(Self::Slot {
                    expected: ExpectedSlot::parse(type_decl, slot, members.get("expected")?)?,
                    before: Preimage::parse(registry, type_decl, slot, before, values, skew)?,
                })
            }
            "createdRecord" if type_decl.life() => {
                let members = ObjectMembers::new(operation, &Self::CREATED_RECORD_MEMBERS).ok()?;
                let row_seq = members.get("rowSeq")?;
                let footprint = members.get("footprint")?;
                Footprint::parse(type_decl, row_seq, footprint).map(Self::CreatedRecord)
            }
            "createRecord" if type_decl.life() => {
                let members = ObjectMembers::new(operation, &Self::CREATE_RECORD_MEMBERS).ok()?;
                let values = members.get("values")?;
                Values::parse(registry, type_decl, values, skew).map(Self::CreateRecord)
            }
            _ => None,
        }
    }
}

impl ExpectedSlot {
    // `absent` names the record's birth, null for a type with none, and never a life: no record lacks it.
    pub fn parse(type_decl: &TypeDecl, slot: &Json, expected: &Json) -> Option<Self> {
        if expected.get("kind")?.as_str() != Some("absent") {
            return SlotVersion::parse(slot, expected).map(Self::At);
        }

        let slot = Slot::parse(slot)?;
        if slot == Slot::Life {
            return None;
        }

        let members = ObjectMembers::new(expected, &["born", "kind"]).ok()?;
        let born = members.get("born")?;
        if !type_decl.identity().is_born() {
            let unborn = matches!(born, Json::Null);
            return unborn.then_some(Self::Unset { slot, born: None });
        }

        let born = Stamp::decode(born).ok().filter(|born| !born.is_unset())?;
        Some(Self::Unset {
            slot,
            born: Some(born),
        })
    }

    pub fn slot(&self) -> Slot {
        match self {
            Self::At(version) => version.slot(),
            Self::Unset { slot, .. } => slot.clone(),
        }
    }

    pub fn is_met(&self, record: &Record) -> bool {
        match self {
            Self::At(version) => version.is_held(record),
            Self::Unset { slot, born } => {
                let current = record.lattices().born().copied().map(Born::stamp);
                current == *born && slot.version(record).is_none()
            }
        }
    }
}

impl Preimage {
    // A life some write can bring back, a client's `lww` register or a client's text. Never a born.
    pub fn parse(
        registry: &Registry,
        type_decl: &TypeDecl,
        slot: &Json,
        before: &Json,
        values: Option<&Json>,
        skew: &SkewBound,
    ) -> Option<Self> {
        match (Slot::parse(slot)?, values) {
            (Slot::Life, values) => {
                if !type_decl.may_return() {
                    return None;
                }

                let is_keyed = type_decl.identity().kind() == IdentityKind::Keyed;
                let state = LifeState::decode(before).ok()?;
                let values = match values {
                    Some(values) if is_keyed && state == LifeState::Alive => {
                        Values::parse(registry, type_decl, values, skew)?
                    }
                    Some(_) => return None,
                    None => Values::default(),
                };
                Some(Self::Life { state, values })
            }
            (Slot::Field(name), None) => {
                let field = type_decl.field(&name)?;
                let is_client = field.writer() == Writer::Client;
                if !is_client || !matches!(field.kind(), FieldKind::Lww) {
                    return None;
                }

                registry.check_field_value(field, before).ok()?;
                Some(Self::Register {
                    field: field.id(),
                    value: before.clone(),
                })
            }
            (Slot::Text(name), None) => {
                let field = type_decl.field(&name)?;
                Some(Self::Text {
                    field: field.id(),
                    text: Values::parse_text(field, before)?,
                })
            }
            (Slot::Born, _) | (Slot::Field(_) | Slot::Text(_), Some(_)) => None,
        }
    }
}

impl Values {
    const MEMBERS: [&str; 2] = ["f", "x"];

    // Each time past the skew bound is clamped, as an intent's own is (§6.4).
    pub fn parse(
        registry: &Registry,
        type_decl: &TypeDecl,
        values: &Json,
        skew: &SkewBound,
    ) -> Option<Self> {
        let members = ObjectMembers::new(values, &Self::MEMBERS).ok()?;

        let mut registers = BTreeMap::new();
        if let Some(written) = members.get("f") {
            for (name, value) in written.as_object()?.members() {
                let field = type_decl.field(name)?;
                let written = match field.kind() {
                    FieldKind::Lww | FieldKind::Fww | FieldKind::Const => value.clone(),
                    FieldKind::Time => skew.clamped(value).unwrap_or_else(|| value.clone()),
                    FieldKind::Ranked(_) | FieldKind::Text | FieldKind::Serial(_) => return None,
                };
                if field.writer() != Writer::Client {
                    return None;
                }

                registry.check_field_value(field, value).ok()?;
                registers.insert(field.id(), written);
            }
        }

        let mut texts = BTreeMap::new();
        if let Some(written) = members.get("x") {
            for (name, text) in written.as_object()?.members() {
                let field = type_decl.field(name)?;
                texts.insert(field.id(), Self::parse_text(field, text)?);
            }
        }

        Some(Self { registers, texts })
    }

    // A client's text within its bound.
    pub fn parse_text(field: &FieldDecl, text: &Json) -> Option<Box<str>> {
        let is_client = field.writer() == Writer::Client;
        if !is_client || !matches!(field.kind(), FieldKind::Text) {
            return None;
        }

        let text = text.as_str()?;
        let is_wide = field.bounds().is_some_and(|bounds| bounds.is_exceeded_by(text));
        (!is_wide).then(|| text.into())
    }

    pub fn registers(&self) -> &BTreeMap<FieldId, Json> {
        &self.registers
    }

    pub fn texts(&self) -> &BTreeMap<FieldId, Box<str>> {
        &self.texts
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;

    use super::*;

    // Those of these operations, named by what they ask, that a restore command of the probe takes.
    fn taken<'n>(command: &str, kind: &str, operations: &[(&'n str, String)]) -> Vec<&'n str> {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let declared = registry.command(registry.command_id(command).unwrap());
        let skew = SkewBound::new(EpochMs::new(1_000_000).unwrap());
        let is_taken = |operation: &str| {
            let args = format!(
                r#"{{"expectedEpoch": "ep-1", "operations": [{{"kind": "{kind}", {operation}}}]}}"#
            );
            let args = Json::parse(args.as_bytes()).unwrap();
            Restore::parse(&registry, declared, &args, &skew).is_some()
        };
        let taken = operations.iter().filter(|(_, operation)| is_taken(operation));
        taken.map(|(name, _)| *name).collect()
    }

    #[test]
    fn a_slot_is_restored_where_a_client_writes_it_to_a_value_of_its_domain() {
        let field = |t: &str, id: &str, name: &str, before: &str| {
            format!(
                r#""t": "{t}", "id": "{id}", "slot": {{"kind": "field", "name": "{name}"}},
                    "expected": {{"kind": "stamp", "stamp": "1000:0:srv"}}, "before": {before}"#
            )
        };
        let life = |t: &str, id: &str, slot: &str, before: &str| {
            format!(
                r#""t": "{t}", "id": "{id}", "slot": {{"kind": {slot}}},
                    "expected": {{"kind": "stamp", "stamp": "1000:0:srv"}}, "before": {before}"#
            )
        };
        let text = |t: &str, id: &str, name: &str, expected: &str, before: &str| {
            format!(
                r#""t": "{t}", "id": "{id}", "slot": {{"kind": "text", "name": "{name}"}},
                    "expected": {{"kind": {expected}}}, "before": "{before}""#
            )
        };
        let revived = r#""alive", "values": {"f": {"score": 5}}"#;
        let relabelled = r#""alive", "values": {"f": {"label": "Oak"}}"#;
        let killed = r#""dead", "values": {"f": {"score": 5}}"#;
        let first_rev = r#""text", "revision": 1"#;
        let wide = "a".repeat(41);

        let of_a_product = [
            (
                "a client's register",
                field("card", "card0001", "title", r#""Big task""#),
            ),
            (
                "a value off its domain",
                field("card", "card0001", "title", "5"),
            ),
            (
                "an id off its pattern",
                field("card", "card", "title", r#""Big task""#),
            ),
            (
                "a first write's register",
                field("card", "card0001", "claim", r#""John Doe""#),
            ),
            (
                "a server's register",
                field("run", "run00001", "endedAt", "5"),
            ),
            (
                "a register as a text",
                text("card", "card0001", "title", first_rev, "Big task"),
            ),
            (
                "a birth",
                life("card", "card0001", r#""born""#, r#""alive""#),
            ),
            (
                "a life by a name",
                life("day", "2000-01-01", r#""life", "name": "life""#, revived),
            ),
            (
                "a keyed life taken away",
                life("day", "2000-01-01", r#""life""#, r#""dead""#),
            ),
            (
                "a keyed life taken away with values",
                life("day", "2000-01-01", r#""life""#, killed),
            ),
            (
                "a keyed life with its values",
                life("day", "2000-01-01", r#""life""#, revived),
            ),
            (
                "a life nothing brings back",
                life("card", "card0001", r#""life""#, r#""dead""#),
            ),
        ];
        let of_a_tree = [
            (
                "a revivable life",
                life("tag", "oak", r#""life""#, r#""alive""#),
            ),
            (
                "a revivable life with values",
                life("tag", "oak", r#""life""#, relabelled),
            ),
            (
                "a life its type has none of",
                life("meta", "meta", r#""life""#, r#""alive""#),
            ),
            (
                "a record of another scope",
                field("card", "card0001", "title", r#""Big task""#),
            ),
        ];
        let of_an_overlay = [
            (
                "a text",
                text("mark", "oak", "memo", first_rev, "Earlier memo"),
            ),
            (
                "a keyed life its type has none of",
                life("mark", "oak", r#""life""#, r#""alive""#),
            ),
            (
                "a text past its bound",
                text("mark", "oak", "memo", first_rev, &wide),
            ),
            (
                "a text at no rev",
                text("mark", "oak", "memo", r#""text", "revision": 0"#, ""),
            ),
            (
                "a text at a stamp",
                text(
                    "mark",
                    "oak",
                    "memo",
                    r#""stamp", "stamp": "1000:0:srv""#,
                    "",
                ),
            ),
        ];

        assert_eq!(
            [
                taken("probe.restore", "field", &of_a_product),
                taken("probe.restoreTree", "field", &of_a_tree),
                taken("probe.restoreOverlay", "field", &of_an_overlay),
            ]
            .concat(),
            [
                "a client's register",
                "a keyed life taken away",
                "a keyed life with its values",
                "a revivable life",
                "a text"
            ]
        );
    }

    #[test]
    fn an_unset_slot_is_expected_of_one_birth_or_of_a_record_with_none_and_is_never_a_life() {
        let title = |record: &str, born: &str| {
            format!(
                r#"{record}, "slot": {{"kind": "field", "name": "title"}},
                    "expected": {{"kind": "absent"{born}}}, "before": "Big task""#
            )
        };
        let card = r#""t": "card", "id": "card0001""#;
        let meta = r#""t": "meta", "id": "meta""#;
        let of_a_product = [
            ("a birth", title(card, r#", "born": "1000:0:srv""#)),
            ("the unset birth", title(card, r#", "born": "0:0:""#)),
            ("no birth", title(card, r#", "born": null"#)),
            ("a birth unsaid", title(card, "")),
        ];
        let of_a_tree = [
            ("a record with no birth", title(meta, r#", "born": null"#)),
            (
                "a birth its type has none of",
                title(meta, r#", "born": "1000:0:srv""#),
            ),
            (
                "an unset life",
                r#""t": "link", "id": ["oak", "ash"], "slot": {"kind": "life"},
                    "expected": {"kind": "absent", "born": null}, "before": "dead""#
                    .to_string(),
            ),
        ];

        assert_eq!(
            [
                taken("probe.restore", "field", &of_a_product),
                taken("probe.restoreTree", "field", &of_a_tree),
            ]
            .concat(),
            ["a birth", "a record with no birth"]
        );
    }

    #[test]
    fn a_record_is_created_again_or_taken_back_where_its_type_has_life() {
        let create = |t: &str, id: &str, values: &str| {
            format!(r#""t": "{t}", "id": "{id}", "values": {{{values}}}"#)
        };
        let created = |t: &str, id: &str, slot: &str| {
            format!(
                r#""t": "{t}", "id": "{id}", "rowSeq": 1, "footprint": [
                    {{"slot": {{"kind": {slot}}}, "version": {{"kind": "stamp", "stamp": "1000:0:srv"}}}}]"#
            )
        };
        let creates = [
            (
                "values",
                create(
                    "card",
                    "card0001",
                    r#""f": {"title": "Big task", "claim": "John Doe"}"#,
                ),
            ),
            ("no values", create("card", "card0001", "")),
            (
                "a value off its domain",
                create("card", "card0001", r#""f": {"title": 5}"#),
            ),
            (
                "a ranked value",
                create("card", "card0001", r#""f": {"tier": "done"}"#),
            ),
            (
                "a server's value",
                create("run", "run00001", r#""f": {"endedAt": 5}"#),
            ),
            (
                "a register as a text",
                create("card", "card0001", r#""x": {"title": "Big task"}"#),
            ),
            (
                "a record no restore predicts",
                create("fact", "2000-01-01", ""),
            ),
        ];
        let born_of_a_card = created("card", "card0001", r#""born""#);
        let title_of_a_meta = created("meta", "meta", r#""field", "name": "title""#);
        let no_life = [("a lifeless record", create("meta", "meta", ""))];

        assert_eq!(
            [
                taken("probe.restore", "createRecord", &creates),
                taken("probe.restoreTree", "createRecord", &no_life),
                taken(
                    "probe.restore",
                    "createdRecord",
                    &[("a footprint", born_of_a_card)]
                ),
                taken(
                    "probe.restoreTree",
                    "createdRecord",
                    &[("a lifeless one", title_of_a_meta)]
                ),
                taken("probe.restore", "governs", &creates),
            ]
            .concat(),
            ["values", "no values", "a footprint"]
        );
    }

    #[test]
    fn a_restore_names_the_slots_it_may_write_and_writes_one_back_once_in_each_record() {
        let document = include_bytes!("../../../../../api-contract/sync/roadmap.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let declared = registry.command(registry.command_id("roadmap.restoreTree").unwrap());
        let skew = SkewBound::new(EpochMs::new(1_000_000).unwrap());
        let restore = |operations: &[&str]| {
            let operations = operations.join(", ");
            let args = format!(r#"{{"expectedEpoch": "ep-1", "operations": [{operations}]}}"#);
            let args = Json::parse(args.as_bytes()).unwrap();
            Restore::parse(&registry, declared, &args, &skew)
        };
        let steps_label = r#"{"kind": "field", "t": "node", "id": "oak", "slot": {"kind": "field", "name": "label"},
            "expected": {"kind": "stamp", "stamp": "1000:0:srv"}, "before": "Big task"}"#;
        let kinds_label = r#"{"kind": "field", "t": "kind", "id": "oak", "slot": {"kind": "field", "name": "label"},
            "expected": {"kind": "stamp", "stamp": "1000:0:srv"}, "before": "Big kind"}"#;
        let steps_life = r#"{"kind": "field", "t": "node", "id": "oak", "slot": {"kind": "life"},
            "expected": {"kind": "stamp", "stamp": "1000:0:srv"}, "before": "alive"}"#;
        let taken_back = r#"{"kind": "createdRecord", "t": "node", "id": "ash", "rowSeq": 1, "footprint": [
            {"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000:0:srv"}}]}"#;
        let created = r#"{"kind": "createRecord", "t": "node", "id": "elm", "values": {}}"#;

        let whole = restore(&[steps_label, kinds_label, steps_life, taken_back, created]);
        let twice = restore(&[steps_label, kinds_label, steps_label]);

        let whole = whole.unwrap();
        let slots = whole.slots().iter().map(|(record, slot)| {
            let type_decl = registry.type_decl_by_id(record.type_id());
            (type_decl.name(), record.id().clone(), slot.clone())
        });
        let label = Slot::Field("label".into());
        assert_eq!(
            slots.collect::<Vec<_>>(),
            [
                ("node", RecordId::named("oak"), label.clone()),
                ("kind", RecordId::named("oak"), label),
                ("node", RecordId::named("oak"), Slot::Life),
                ("node", RecordId::named("ash"), Slot::Life),
                ("node", RecordId::named("elm"), Slot::Life),
            ]
        );
        assert_eq!(twice, None);
    }

    // No registry keeps a `time` on a keyed type yet, so the probe's day is given one.
    #[test]
    fn the_times_a_create_and_a_revival_carry_are_clamped_past_the_skew_bound() {
        let document = include_str!("../../../../../api-contract/sync/probe.registry.json");
        let woke_at = r#""wokeAt": { "kind": "time", "writer": "client" }, "score": {"#;
        let document = document.replacen(r#""score": {"#, woke_at, 1);
        let registry = Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap();
        let declared = registry.command(registry.command_id("probe.restore").unwrap());
        let skew = SkewBound::new(EpochMs::new(1_000_000).unwrap());

        let args = Json::parse(
            br#"{"expectedEpoch": "ep-1", "operations": [
                {"kind": "createRecord", "t": "run", "id": "run00001", "values": {"f": {"startedAt": 1300000}}},
                {"kind": "createRecord", "t": "run", "id": "run00002", "values": {"f": {"startedAt": 1300001}}},
                {"kind": "field", "t": "day", "id": "2000-01-01", "slot": {"kind": "life"},
                 "expected": {"kind": "stamp", "stamp": "1000:0:srv"}, "before": "alive", "values": {"f": {"wokeAt": 1300000}}},
                {"kind": "field", "t": "day", "id": "2000-01-02", "slot": {"kind": "life"},
                 "expected": {"kind": "stamp", "stamp": "1000:0:srv"}, "before": "alive", "values": {"f": {"wokeAt": 1300001}}}]}"#,
        )
        .unwrap();
        let restore = Restore::parse(&registry, declared, &args, &skew).unwrap();

        let times = restore.operations().iter().map(|operation| {
            let values = match operation.kind() {
                OperationKind::CreateRecord(values)
                | OperationKind::Slot {
                    before: Preimage::Life { values, .. },
                    ..
                } => values,
                OperationKind::CreatedRecord(_) | OperationKind::Slot { .. } => {
                    unreachable!("each operation carries values")
                }
            };
            let times = values.registers().values().map(|time| EpochMs::parse(time).unwrap().get());
            (
                operation.id().canonical().as_str(),
                times.collect::<Vec<u64>>(),
            )
        });
        assert_eq!(
            times.collect::<Vec<_>>(),
            [
                (r#""run00001""#, vec![1_300_000]),
                (r#""run00002""#, vec![1_000_000]),
                (r#""2000-01-01""#, vec![1_300_000]),
                (r#""2000-01-02""#, vec![1_000_000]),
            ]
        );
    }
}
