use std::iter;

use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ProductName, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::versions::Slot;

use crate::errors::BodyError;
use crate::model::outbox_entry::{LocalId, OutboxEntry};
use crate::model::undo::{
    EvidenceSelection, KeptRecord, RecordAbsent, RecordAddress, Target, Values, VersionReference,
    WrittenRecords,
};
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Handle, Key, KeyPart, SearchKey, Table};

// How far a request or one of its slots has come: reserved, bound to what it sends, or answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InverseState {
    Waiting,
    Materialized,
    Settled,
}

impl InverseState {
    pub const ALL: [Self; 3] = [Self::Waiting, Self::Materialized, Self::Settled];

    pub fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Materialized => "materialized",
            Self::Settled => "settled",
        }
    }

    pub fn decode(members: &Members<'_>) -> Result<Self, BodyError> {
        let state = members.text("state")?;
        let state = Self::ALL.into_iter().find(|known| known.name() == state);
        state.ok_or_else(|| members.not_a("state", "waiting, materialized or settled"))
    }
}

// One operation of a restore as an Undo or a Redo plans it, before its slot is bound to what the server must still hold.
#[derive(Clone, Debug, PartialEq)]
pub enum RestoreOperation {
    Field {
        target: Target,
        before: Json,
        reference: Option<VersionReference>,
        // For a life it brings back: the record its preimage read, which the projection draws.
        record: Option<Box<KeptRecord>>,
    },
    CreatedRecord {
        record: RecordAddress,
    },
    CreateRecord {
        record: RecordAddress,
        values: Values,
        reference: RecordAbsent,
    },
}

impl RestoreOperation {
    pub fn decode(operation: &Json) -> Result<Self, BodyError> {
        let table = Table::InverseRequest;
        let members = |names: &[&str]| Members::new(table, "an operation", operation, names);

        match operation.get("kind").and_then(Json::as_str) {
            Some("field") => {
                let members = members(&["kind", "target", "before", "reference", "record"])?;
                let reference = match members.get("reference") {
                    Some(reference) => Some(VersionReference::decode(table, reference)?),
                    None => None,
                };
                let record = match members.get("record") {
                    Some(record) => Some(Box::new(KeptRecord::decode(table, record)?)),
                    None => None,
                };

                Ok(Self::Field {
                    target: Target::decode(table, members.required("target")?)?,
                    before: members.required("before")?.clone(),
                    reference,
                    record,
                })
            }
            Some("createdRecord") => {
                let members = members(&["kind", "record"])?;
                let record = RecordAddress::decode(table, members.required("record")?)?;

                Ok(Self::CreatedRecord { record })
            }
            Some("createRecord") => {
                let members = members(&["kind", "record", "values", "reference"])?;

                Ok(Self::CreateRecord {
                    record: RecordAddress::decode(table, members.required("record")?)?,
                    values: Values::decode(table, members.required("values")?)?,
                    reference: RecordAbsent::decode(table, members.required("reference")?)?,
                })
            }
            Some(_) | None => Err(BodyError::kind(
                table,
                "field, createdRecord or createRecord",
            )),
        }
    }

    pub fn record(&self) -> &RecordAddress {
        match self {
            Self::Field { target, .. } => target.record(),
            Self::CreatedRecord { record } | Self::CreateRecord { record, .. } => record,
        }
    }

    // Whether it puts back a field its act read before whoever wrote these records did. One that names what it expects there says itself what it may be put over.
    pub fn is_given_up(&self, written: &WrittenRecords) -> bool {
        match self {
            Self::Field {
                target,
                reference: None,
                ..
            } => written.holds(target.record()),
            Self::Field {
                reference: Some(_), ..
            }
            | Self::CreatedRecord { .. }
            | Self::CreateRecord { .. } => false,
        }
    }

    // An entry that draws what these operations of its restore put back, and nothing else its predictions held: of each record the slots they name, with the record itself where one brings it back, and all of one they create again.
    pub fn projected(registry: &Registry, operations: &[Self], entry: OutboxEntry) -> OutboxEntry {
        let predictions = entry.predictions().iter().map(|prediction| {
            let drawn = prediction.deltas().iter().filter_map(|delta| {
                let of_record: Vec<&Self> = operations
                    .iter()
                    .filter(|operation| operation.record().names(prediction.scope(), delta.name()))
                    .collect();

                let mut slots: Vec<&Slot> = Vec::new();
                let mut whole = false;
                for operation in &of_record {
                    match operation {
                        Self::CreateRecord { .. } => return Some(delta.clone()),
                        Self::CreatedRecord { .. } => slots.push(&Slot::Life),
                        Self::Field { target, record, .. } => {
                            slots.push(target.slot());
                            whole = whole || record.is_some();
                        }
                    }
                }

                let is_drawn = !of_record.is_empty();
                is_drawn.then(|| delta.only(registry, prediction.scope(), &slots, whole))
            });
            prediction.clone().with_deltas(drawn.collect())
        });

        let predictions = predictions.collect();
        entry.with_predictions(predictions)
    }

    // One planned before its replica held an epoch belongs to the epoch the replica then took.
    pub fn bound_to(self, held: Option<&str>) -> Self {
        match self {
            Self::Field {
                target,
                before,
                reference,
                record,
            } => Self::Field {
                target,
                before,
                reference: reference.map(|reference| reference.bound_to(held)),
                record,
            },
            Self::CreateRecord {
                record,
                values,
                reference,
            } => Self::CreateRecord {
                record,
                values,
                reference: reference.bound_to(held),
            },
            operation @ Self::CreatedRecord { .. } => operation,
        }
    }

    pub fn to_json(&self) -> Json {
        match self {
            Self::Field {
                target,
                before,
                reference,
                record,
            } => {
                let mut operation = ObjectBuilder::new()
                    .str("kind", "field")
                    .json("target", target.to_json())
                    .json("before", before.clone());
                if let Some(reference) = reference {
                    operation = operation.json("reference", reference.to_json());
                }
                if let Some(record) = record {
                    operation = operation.json("record", record.to_json());
                }
                operation.object()
            }
            Self::CreatedRecord { record } => ObjectBuilder::new()
                .str("kind", "createdRecord")
                .json("record", record.to_json())
                .object(),
            Self::CreateRecord {
                record,
                values,
                reference,
            } => ObjectBuilder::new()
                .str("kind", "createRecord")
                .json("record", record.to_json())
                .json("values", values.to_json())
                .json("reference", reference.to_json())
                .object(),
        }
    }
}

// What an inverse slot runs: a restore of its operations, a product's inverse command, or nothing once the slot settled.
#[derive(Clone, Debug, PartialEq)]
pub enum SlotRecipe {
    Restore {
        command: Box<str>,
        operations: Vec<RestoreOperation>,
    },
    Command {
        command: Box<str>,
        input: Json,
        evidence: EvidenceSelection,
    },
    Withdrawn {
        command: Box<str>,
    },
}

impl SlotRecipe {
    pub fn decode(recipe: &Json) -> Result<Self, BodyError> {
        let table = Table::InverseRequest;
        let members = |names: &[&str]| Members::new(table, "a slot's recipe", recipe, names);

        match recipe.get("kind").and_then(Json::as_str) {
            Some("restore") => {
                let members = members(&["kind", "command", "operations"])?;
                let operations = members.items("operations")?.iter().map(RestoreOperation::decode);

                Ok(Self::Restore {
                    command: members.text("command")?.into(),
                    operations: operations.collect::<Result<Vec<RestoreOperation>, BodyError>>()?,
                })
            }
            Some("command") => {
                let members = members(&["kind", "command", "input", "evidence"])?;

                Ok(Self::Command {
                    command: members.text("command")?.into(),
                    input: members.required("input")?.clone(),
                    evidence: EvidenceSelection::decode(table, members.required("evidence")?)?,
                })
            }
            Some("withdrawn") => {
                let members = members(&["kind", "command"])?;
                let command = members.text("command")?.into();

                Ok(Self::Withdrawn { command })
            }
            Some(_) | None => Err(BodyError::kind(table, "restore, command or withdrawn")),
        }
    }

    pub fn to_json(&self) -> Json {
        match self {
            Self::Restore {
                command,
                operations,
            } => {
                let operations = operations.iter().map(RestoreOperation::to_json).collect();
                ObjectBuilder::new()
                    .str("kind", "restore")
                    .str("command", command)
                    .json("operations", Json::Array(operations))
                    .object()
            }
            Self::Command {
                command,
                input,
                evidence,
            } => ObjectBuilder::new()
                .str("kind", "command")
                .str("command", command)
                .json("input", input.clone())
                .json("evidence", evidence.to_json())
                .object(),
            Self::Withdrawn { command } => {
                ObjectBuilder::new().str("kind", "withdrawn").str("command", command).object()
            }
        }
    }
}

// What came of one operation a slot sent, by its place among them: applied or skipped, with the code where one is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotOutcome {
    index: u64,
    applied: bool,
    code: Option<Box<str>>,
}

impl SlotOutcome {
    pub fn decode(outcome: &Json) -> Result<Self, BodyError> {
        let names = ["index", "s", "code"];
        let members = Members::new(Table::InverseRequest, "an outcome", outcome, &names)?;
        let applied = match members.text("s")? {
            "applied" => true,
            "skipped" => false,
            _ => return Err(members.not_a("s", "applied or skipped")),
        };

        Ok(Self {
            index: members.count("index")?,
            applied,
            code: members.optional_text("code")?.map(Box::from),
        })
    }

    pub fn to_json(&self) -> Json {
        let outcome = ObjectBuilder::new()
            .count("index", self.index)
            .str("s", if self.applied { "applied" } else { "skipped" });

        match &self.code {
            Some(code) => outcome.str("code", code).object(),
            None => outcome.object(),
        }
    }
}

// One outbox entry a request reserved in a scope, with what it runs and what came of each operation it sent or skipped.
#[derive(Clone, Debug, PartialEq)]
pub struct InverseSlot {
    local_id: LocalId,
    commit_order: u64,
    origin_scope: ScopeRef,
    recipe: SlotRecipe,
    state: InverseState,
    // The codes of the operations it skipped before sending.
    skipped: Option<Vec<Box<str>>>,
    outcomes: Option<Vec<SlotOutcome>>,
    changed: Option<bool>,
}

impl InverseSlot {
    pub fn decode(slot: &Json) -> Result<Self, BodyError> {
        let table = Table::InverseRequest;
        let members = Members::open(table, "a slot", slot)?;
        let local_id = LocalId::parse(members.text("localId")?);

        let skipped = match members.optional_items("skipped")? {
            Some(skipped) => {
                let codes = skipped.iter().map(|skip| {
                    let members = Members::new(table, "a skip", skip, &["code"])?;
                    members.text("code").map(Box::from)
                });
                Some(codes.collect::<Result<Vec<Box<str>>, BodyError>>()?)
            }
            None => None,
        };
        let outcomes = match members.optional_items("outcomes")? {
            Some(outcomes) => {
                let outcomes = outcomes.iter().map(SlotOutcome::decode);
                Some(outcomes.collect::<Result<Vec<SlotOutcome>, BodyError>>()?)
            }
            None => None,
        };

        Ok(Self {
            local_id: local_id.ok_or_else(|| members.not_a("localId", "a local id"))?,
            commit_order: members.count("commitOrder")?,
            origin_scope: members.scope("originScope")?,
            recipe: SlotRecipe::decode(members.required("recipe")?)?,
            state: InverseState::decode(&members)?,
            skipped,
            outcomes,
            changed: members.optional_bool("changed")?,
        })
    }

    // The slot once its entry ended without a result: every operation it was to send is skipped by one code. A settled slot keeps no values, so its recipe gives way to its command's name.
    pub fn skipped(self, code: &str) -> Self {
        let (command, operations) = match self.recipe {
            SlotRecipe::Restore {
                command,
                operations,
            } => (command, operations.len() as u64),
            SlotRecipe::Command { command, .. } | SlotRecipe::Withdrawn { command } => (command, 1),
        };
        let outcomes = (0..operations).map(|index| SlotOutcome {
            index,
            applied: false,
            code: Some(code.into()),
        });

        Self {
            recipe: SlotRecipe::Withdrawn { command },
            state: InverseState::Settled,
            outcomes: Some(outcomes.collect()),
            ..self
        }
    }

    // The operations a waiting slot keeps once it gives up what its act did not read; none where it gives up nothing.
    pub fn kept_of(&self, written: &WrittenRecords) -> Option<Vec<RestoreOperation>> {
        let SlotRecipe::Restore { operations, .. } = &self.recipe else {
            return None;
        };
        let kept = operations.iter().filter(|operation| !operation.is_given_up(written));
        let kept: Vec<RestoreOperation> = kept.cloned().collect();

        let gives_up = self.state == InverseState::Waiting && kept.len() < operations.len();
        gives_up.then_some(kept)
    }

    // The slot without what it gives up, each such operation counted among those it skipped before sending.
    pub fn giving_up(self, written: &WrittenRecords) -> Self {
        let Some(kept) = self.kept_of(written) else {
            return self;
        };
        let SlotRecipe::Restore {
            command,
            operations,
        } = self.recipe
        else {
            unreachable!("only a restore gives an operation up");
        };

        let given_up = iter::repeat_n("history-changed".into(), operations.len() - kept.len());
        let skipped = self.skipped.unwrap_or_default().into_iter().chain(given_up);
        Self {
            recipe: SlotRecipe::Restore {
                command,
                operations: kept,
            },
            skipped: Some(skipped.collect()),
            ..self
        }
    }

    pub fn bound_to(self, held: Option<&str>) -> Self {
        let recipe = match self.recipe {
            SlotRecipe::Restore {
                command,
                operations,
            } => {
                let operations = operations.into_iter();
                SlotRecipe::Restore {
                    command,
                    operations: operations.map(|operation| operation.bound_to(held)).collect(),
                }
            }
            recipe @ (SlotRecipe::Command { .. } | SlotRecipe::Withdrawn { .. }) => recipe,
        };
        Self { recipe, ..self }
    }

    pub fn to_json(&self) -> Json {
        let mut slot = ObjectBuilder::new()
            .str("localId", &self.local_id.text())
            .count("commitOrder", self.commit_order)
            .str("originScope", &self.origin_scope.to_string())
            .json("recipe", self.recipe.to_json())
            .str("state", self.state.name());

        if let Some(skipped) = &self.skipped {
            let skipped =
                skipped.iter().map(|code| ObjectBuilder::new().str("code", code).object());
            slot = slot.json("skipped", Json::Array(skipped.collect()));
        }
        if let Some(outcomes) = &self.outcomes {
            let outcomes = outcomes.iter().map(SlotOutcome::to_json).collect();
            slot = slot.json("outcomes", Json::Array(outcomes));
        }
        if let Some(changed) = self.changed {
            slot = slot.bool("changed", changed);
        }

        slot.object()
    }
}

// What a request answers when it is read, as the engine's API gives it; a request keeps the one it ended with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InverseResult {
    Cancelled {
        request_id: GestureId,
        inverse_act_id: GestureId,
        changed: bool,
    },
    Pending {
        request_id: GestureId,
        inverse_act_id: GestureId,
        local_changed: bool,
    },
    Settled {
        request_id: GestureId,
        inverse_act_id: GestureId,
        changed: bool,
        applied_count: u64,
        skipped_count: u64,
    },
    Unavailable {
        request_id: Option<GestureId>,
        reason: Box<str>,
    },
}

impl InverseResult {
    const SETTLED: [&str; 6] = [
        "kind",
        "requestId",
        "inverseActId",
        "changed",
        "appliedCount",
        "skippedCount",
    ];

    pub fn decode(result: &Json) -> Result<Self, BodyError> {
        let table = Table::InverseRequest;
        let members = |names: &[&str]| Members::new(table, "result", result, names);
        let id =
            |members: &Members<'_>, member: &'static str| members.text(member).map(GestureId::new);

        match result.get("kind").and_then(Json::as_str) {
            Some("cancelled") => {
                let members = members(&["kind", "requestId", "inverseActId", "changed"])?;

                Ok(Self::Cancelled {
                    request_id: id(&members, "requestId")?,
                    inverse_act_id: id(&members, "inverseActId")?,
                    changed: members.bool("changed")?,
                })
            }
            Some("pending") => {
                let members = members(&["kind", "requestId", "inverseActId", "localChanged"])?;

                Ok(Self::Pending {
                    request_id: id(&members, "requestId")?,
                    inverse_act_id: id(&members, "inverseActId")?,
                    local_changed: members.bool("localChanged")?,
                })
            }
            Some("settled") => {
                let members = members(&Self::SETTLED)?;

                Ok(Self::Settled {
                    request_id: id(&members, "requestId")?,
                    inverse_act_id: id(&members, "inverseActId")?,
                    changed: members.bool("changed")?,
                    applied_count: members.count("appliedCount")?,
                    skipped_count: members.count("skippedCount")?,
                })
            }
            Some("unavailable") => {
                let members = members(&["kind", "requestId", "reason"])?;

                Ok(Self::Unavailable {
                    request_id: members.nullable_text("requestId")?.map(GestureId::new),
                    reason: members.text("reason")?.into(),
                })
            }
            Some(_) | None => Err(BodyError::kind(
                table,
                "cancelled, pending, settled or unavailable",
            )),
        }
    }

    pub fn to_json(&self) -> Json {
        let named = |kind: &str, request_id: &GestureId, inverse_act_id: &GestureId| {
            ObjectBuilder::new()
                .str("kind", kind)
                .str("requestId", request_id.as_str())
                .str("inverseActId", inverse_act_id.as_str())
        };

        match self {
            Self::Cancelled {
                request_id,
                inverse_act_id,
                changed,
            } => named("cancelled", request_id, inverse_act_id).bool("changed", *changed).object(),
            Self::Pending {
                request_id,
                inverse_act_id,
                local_changed,
            } => named("pending", request_id, inverse_act_id)
                .bool("localChanged", *local_changed)
                .object(),
            Self::Settled {
                request_id,
                inverse_act_id,
                changed,
                applied_count,
                skipped_count,
            } => named("settled", request_id, inverse_act_id)
                .bool("changed", *changed)
                .count("appliedCount", *applied_count)
                .count("skippedCount", *skipped_count)
                .object(),
            Self::Unavailable { request_id, reason } => ObjectBuilder::new()
                .str("kind", "unavailable")
                .str_or_null("requestId", request_id.as_ref().map(GestureId::as_str))
                .str("reason", reason)
                .object(),
        }
    }
}

// One Undo or Redo of an act, named by its request id: its slots are the outbox entries that name it as what they invert.
#[derive(Clone, Debug, PartialEq)]
pub struct InverseRequest {
    handle: Handle,
    request_id: GestureId,
    source_act_id: GestureId,
    inverse_act_id: GestureId,
    state: InverseState,
    requested_at: u64,
    local_changed: Option<bool>,
    slots: Vec<InverseSlot>,
    result: Option<InverseResult>,
}

impl InverseRequest {
    const TABLE: Table = Table::InverseRequest;

    pub fn key(handle: &Handle, request_id: &GestureId) -> Key {
        let parts = [handle.as_str(), request_id.as_str()].map(KeyPart::text);
        Key::new(Self::TABLE, parts.to_vec())
    }

    // A request of a replica from the law's form of it, which is its body. A newer build's own members are passed over.
    pub fn new(handle: Handle, request: &Json) -> Result<Self, BodyError> {
        let members = Members::open(Self::TABLE, "request", request)?;
        members.version(1)?;
        let slots = members.items("slots")?.iter().map(InverseSlot::decode);
        let result = match members.get("result") {
            Some(result) => Some(InverseResult::decode(result)?),
            None => None,
        };

        Ok(Self {
            handle,
            request_id: GestureId::new(members.text("requestId")?),
            source_act_id: GestureId::new(members.text("sourceActId")?),
            inverse_act_id: GestureId::new(members.text("inverseActId")?),
            state: InverseState::decode(&members)?,
            requested_at: members.count("requestedAt")?,
            local_changed: members.optional_bool("localChanged")?,
            slots: slots.collect::<Result<Vec<InverseSlot>, BodyError>>()?,
            result,
        })
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    // The request in another replica's journal, under the id it was made with.
    pub fn moved_to(self, handle: Handle) -> Self {
        Self { handle, ..self }
    }

    pub fn request_id(&self) -> &GestureId {
        &self.request_id
    }

    // The act it inverts, which a journal keeps until the request has settled.
    pub fn source_act_id(&self) -> &GestureId {
        &self.source_act_id
    }

    pub fn inverse_act_id(&self) -> &GestureId {
        &self.inverse_act_id
    }

    // Whether every slot of it wrote in a product, and it has some. One without a slot redoes a cancellation, and is told by that.
    pub fn is_whole_of(&self, registry: &Registry, product: &ProductName) -> bool {
        let mut slots = self.slots.iter();
        !self.slots.is_empty() && slots.all(|slot| registry.owns(product, &slot.origin_scope))
    }

    pub fn has_slots(&self) -> bool {
        !self.slots.is_empty()
    }

    // What an entry of it draws once its slot gives up what its act did not read; none where the entry is no slot's that gives up something.
    pub fn projection(
        &self,
        entry: &LocalId,
        written: &WrittenRecords,
    ) -> Option<Vec<RestoreOperation>> {
        let slot = self.slots.iter().find(|slot| slot.local_id == *entry)?;
        slot.kept_of(written).filter(|_| self.state == InverseState::Waiting)
    }

    pub fn giving_up(self, written: &WrittenRecords) -> Self {
        if self.state != InverseState::Waiting {
            return self;
        }

        let slots = self.slots.into_iter().map(|slot| slot.giving_up(written));
        Self {
            slots: slots.collect(),
            ..self
        }
    }

    pub fn bound_to(self, held: Option<&str>) -> Self {
        let slots = self.slots.into_iter().map(|slot| slot.bound_to(held));
        Self {
            slots: slots.collect(),
            ..self
        }
    }

    // How many operations a settled request applied and how many it skipped; none before.
    pub fn settled_counts(&self) -> Option<(u64, u64)> {
        match self.result.as_ref()? {
            InverseResult::Settled {
                applied_count,
                skipped_count,
                ..
            } => Some((*applied_count, *skipped_count)),
            InverseResult::Cancelled { .. }
            | InverseResult::Pending { .. }
            | InverseResult::Unavailable { .. } => None,
        }
    }

    pub fn is_settled(&self) -> bool {
        self.state == InverseState::Settled
    }

    // The request once entries ended without a result: each slot that was one of them and had not settled settles skipped by `code`. A request whose every slot has settled then settles itself, with what came of every operation a slot sent and of every one it skipped before sending.
    pub fn with_ended(self, ended: &[&LocalId], code: &str) -> Self {
        let slots = self.slots.into_iter().map(|slot| {
            if ended.contains(&&slot.local_id) && slot.state != InverseState::Settled {
                return slot.skipped(code);
            }
            slot
        });
        let slots: Vec<InverseSlot> = slots.collect();

        let unsettled = slots.iter().any(|slot| slot.state != InverseState::Settled);
        if self.state == InverseState::Settled || unsettled {
            return Self { slots, ..self };
        }

        let sent = slots.iter().flat_map(|slot| slot.outcomes.iter().flatten());
        let applied = sent.clone().filter(|outcome| outcome.applied).count();
        let skipped_sent = sent.filter(|outcome| !outcome.applied).count();
        let skipped_unsent: usize =
            slots.iter().map(|slot| slot.skipped.as_ref().map_or(0, Vec::len)).sum();
        let result = InverseResult::Settled {
            request_id: self.request_id.clone(),
            inverse_act_id: self.inverse_act_id.clone(),
            changed: slots.iter().any(|slot| slot.changed == Some(true)),
            applied_count: applied as u64,
            skipped_count: (skipped_sent + skipped_unsent) as u64,
        };

        Self {
            state: InverseState::Settled,
            result: Some(result),
            slots,
            ..self
        }
    }

    pub fn canonical(&self) -> Canonical {
        let slots = self.slots.iter().map(InverseSlot::to_json);
        let mut request = ObjectBuilder::new()
            .count("version", 1)
            .str("requestId", self.request_id.as_str())
            .str("sourceActId", self.source_act_id.as_str())
            .str("inverseActId", self.inverse_act_id.as_str())
            .str("state", self.state.name())
            .count("requestedAt", self.requested_at)
            .json("slots", Json::Array(slots.collect()));
        if let Some(local_changed) = self.local_changed {
            request = request.bool("localChanged", local_changed);
        }

        if let Some(result) = &self.result {
            request = request.json("result", result.to_json());
        }

        Canonical::new(&request.object())
    }
}

impl Entity for InverseRequest {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key(&self.handle, &self.request_id)]
    }

    fn decode(bodies: &Bodies<'_>, _: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        Self::new(body.key().handle()?, &body.json()?)
    }
}

impl Stored for InverseRequest {
    // A request carries the two gesture ids it took: its own, and its inverse act's.
    fn stored(&self) -> Vec<StoredRecord> {
        let body = Body::new(Self::key(&self.handle, &self.request_id), self.canonical());
        let mut search_keys = vec![
            SearchKey::gesture(&self.request_id),
            SearchKey::gesture(&self.inverse_act_id),
        ];
        search_keys.sort();
        search_keys.dedup();

        vec![StoredRecord::new(body, search_keys)]
    }
}
