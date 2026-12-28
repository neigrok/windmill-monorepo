use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ProductName, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::receipt::EffectReceipt;
use sync_core::seq::Seq;

use crate::errors::BodyError;
use crate::model::outbox_entry::LocalId;
use crate::model::undo::{JournaledRow, KeptRecord, Target, UndoRecipe, WrittenRecords};
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Handle, Key, KeyPart, SearchKey, Table};

// What a slot read before an act changed it, with the seq of the row it was read over and the epoch that seq counts in.
#[derive(Clone, Debug, PartialEq)]
pub struct Preimage {
    target: Target,
    value: Json,
    row_seq: Option<Seq>,
    epoch: Option<Box<str>>,
    // A life's preimage keeps the record it read, which a revival draws.
    record: Option<KeptRecord>,
}

impl Preimage {
    pub fn decode(preimage: &Json) -> Result<Self, BodyError> {
        let table = Table::ReversibleAct;
        let members = Members::open(table, "a preimage", preimage)?;
        let row_seq = Seq::parse_nullable(members.required("rowSeq")?);
        let record = match members.get("record") {
            Some(record) => Some(KeptRecord::decode(table, record)?),
            None => None,
        };

        Ok(Self {
            target: Target::decode(table, members.required("target")?)?,
            value: members.required("value")?.clone(),
            row_seq: row_seq.ok_or_else(|| members.not_a("rowSeq", "a row's seq or null"))?,
            epoch: members.nullable_text("epoch")?.map(Box::from),
            record,
        })
    }

    pub fn target(&self) -> &Target {
        &self.target
    }

    // One read before its replica held an epoch belongs to the epoch the replica then took.
    pub fn bound_to(self, held: Option<&str>) -> Self {
        Self {
            epoch: self.epoch.or_else(|| held.map(Box::from)),
            ..self
        }
    }

    pub fn to_json(&self) -> Json {
        let preimage = ObjectBuilder::new()
            .json("target", self.target.to_json())
            .json("value", self.value.clone())
            .json("rowSeq", self.row_seq.map_or(Json::Null, Seq::to_json))
            .str_or_null("epoch", self.epoch.as_deref());

        match &self.record {
            Some(record) => preimage.json("record", record.to_json()).object(),
            None => preimage.object(),
        }
    }
}

// A source entry's answer under one epoch: what the server accepted of it, or that it refused it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    epoch: Box<str>,
    n: u64,
    refused: bool,
    accepted_effects: Option<Vec<EffectReceipt>>,
}

impl Attempt {
    pub fn decode(attempt: &Json) -> Result<Self, BodyError> {
        let members = Members::open(Table::ReversibleAct, "an attempt", attempt)?;
        let refused = match members.text("outcome")? {
            "ok" => false,
            "refused" => true,
            _ => return Err(members.not_a("outcome", "ok or refused")),
        };

        Ok(Self {
            epoch: members.text("epoch")?.into(),
            n: members.count("n")?,
            refused,
            accepted_effects: members.optional_receipts("acceptedEffects")?,
        })
    }

    pub fn to_json(&self) -> Json {
        let outcome = if self.refused { "refused" } else { "ok" };
        let attempt = ObjectBuilder::new()
            .str("epoch", &self.epoch)
            .count("n", self.n)
            .str("outcome", outcome);

        match &self.accepted_effects {
            Some(effects) => {
                let effects = effects.iter().map(EffectReceipt::to_json).collect();
                attempt.json("acceptedEffects", Json::Array(effects)).object()
            }
            None => attempt.object(),
        }
    }
}

// What an act left in one slot, `{target, value}`: its Redo writes it back, and a later act's capture reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenValue {
    target: Target,
    value: Json,
}

impl WrittenValue {
    pub fn decode(written: &Json) -> Result<Self, BodyError> {
        let table = Table::ReversibleAct;
        let members = Members::open(table, "a written value", written)?;

        Ok(Self {
            target: Target::decode(table, members.required("target")?)?,
            value: members.required("value")?.clone(),
        })
    }

    pub fn to_json(&self) -> Json {
        ObjectBuilder::new()
            .json("target", self.target.to_json())
            .json("value", self.value.clone())
            .object()
    }
}

// One segment's entry of a reversible act: its recipes, what its targets read before and what the act left there, and its answers.
#[derive(Clone, Debug, PartialEq)]
pub struct ActSource {
    local_id: LocalId,
    origin_scope: ScopeRef,
    recipes: Vec<UndoRecipe>,
    preimages: Vec<Preimage>,
    written: Vec<WrittenValue>,
    attempts: Vec<Attempt>,
    // Its history is lost: an epoch change took it, its answer came without a receipt, or its scope ended.
    unavailable: bool,
}

impl ActSource {
    pub fn decode(source: &Json) -> Result<Self, BodyError> {
        let table = Table::ReversibleAct;
        let members = Members::open(table, "a source entry", source)?;
        let local_id = LocalId::parse(members.text("localId")?);

        let recipes = members.items("recipes")?;
        let recipes = recipes.iter().map(|recipe| UndoRecipe::decode(table, recipe));
        let preimages = members.items("preimages")?.iter().map(Preimage::decode);
        let written = members.items("written")?.iter().map(WrittenValue::decode);
        let attempts = members.items("attempts")?.iter().map(Attempt::decode);

        Ok(Self {
            local_id: local_id.ok_or_else(|| members.not_a("localId", "a local id"))?,
            origin_scope: members.scope("originScope")?,
            recipes: recipes.collect::<Result<Vec<UndoRecipe>, BodyError>>()?,
            preimages: preimages.collect::<Result<Vec<Preimage>, BodyError>>()?,
            written: written.collect::<Result<Vec<WrittenValue>, BodyError>>()?,
            attempts: attempts.collect::<Result<Vec<Attempt>, BodyError>>()?,
            unavailable: members.mark("unavailable")?,
        })
    }

    pub fn local_id(&self) -> &LocalId {
        &self.local_id
    }

    pub fn preimages(&self) -> &[Preimage] {
        &self.preimages
    }

    // What the server accepted of it, under any epoch.
    pub fn accepted_effects(&self) -> impl Iterator<Item = &EffectReceipt> {
        self.attempts.iter().flat_map(|attempt| attempt.accepted_effects.iter().flatten())
    }

    // The source without the fields of records written since by whoever it did not read: nothing of them can be put back, nor written back.
    pub fn giving_up(self, written: &WrittenRecords) -> Self {
        let recipes = self.recipes.into_iter();
        let mut preimages = self.preimages;
        let mut written_values = self.written;
        preimages.retain(|preimage| !written.holds(preimage.target.record()));
        written_values.retain(|value| !written.holds(value.target.record()));

        Self {
            recipes: recipes.filter_map(|recipe| recipe.giving_up(written)).collect(),
            preimages,
            written: written_values,
            ..self
        }
    }

    pub fn bound_to(self, held: Option<&str>) -> Self {
        let preimages = self.preimages.into_iter().map(|preimage| preimage.bound_to(held));
        Self {
            preimages: preimages.collect(),
            ..self
        }
    }

    // The source under another epoch of its server, which proves nothing of an earlier one's answers. One still queued goes again and earns its own; one that is not has lost its history with them.
    pub fn in_epoch(self, epoch: &str, queued: bool) -> Self {
        let mut attempts = self.attempts;
        let accepted = |attempt: &Attempt| !attempt.refused && *attempt.epoch != *epoch;
        let lost = !queued && attempts.iter().any(accepted);
        attempts.retain(|attempt| *attempt.epoch == *epoch);

        Self {
            attempts,
            unavailable: self.unavailable || lost,
            ..self
        }
    }

    pub fn to_json(&self) -> Json {
        let recipes = self.recipes.iter().map(UndoRecipe::to_json);
        let preimages = self.preimages.iter().map(Preimage::to_json);
        let written = self.written.iter().map(WrittenValue::to_json);
        let attempts = self.attempts.iter().map(Attempt::to_json);

        let source = ObjectBuilder::new()
            .str("localId", &self.local_id.text())
            .str("originScope", &self.origin_scope.to_string())
            .json("recipes", Json::Array(recipes.collect()))
            .json("preimages", Json::Array(preimages.collect()))
            .json("written", Json::Array(written.collect()))
            .json("attempts", Json::Array(attempts.collect()));
        if self.unavailable {
            return source.bool("unavailable", true).object();
        }

        source.object()
    }
}

// The journal of an act opted into Undo, named by its gesture id: one source for each segment that left an entry.
#[derive(Clone, Debug, PartialEq)]
pub struct ReversibleAct {
    handle: Handle,
    act_id: GestureId,
    retained: bool,
    local: Option<Vec<JournaledRow>>,
    sources: Vec<ActSource>,
}

impl ReversibleAct {
    const TABLE: Table = Table::ReversibleAct;

    pub fn key(handle: &Handle, act_id: &GestureId) -> Key {
        let parts = [handle.as_str(), act_id.as_str()].map(KeyPart::text);
        Key::new(Self::TABLE, parts.to_vec())
    }

    // An act of a replica from the law's form of it, which is its body. A newer build's own members are passed over.
    pub fn new(handle: Handle, act: &Json) -> Result<Self, BodyError> {
        let members = Members::open(Self::TABLE, "act", act)?;
        members.version(1)?;
        let sources = members.items("sourceEntries")?.iter().map(ActSource::decode);

        Ok(Self {
            handle,
            act_id: GestureId::new(members.text("actId")?),
            retained: members.bool("retained")?,
            local: JournaledRow::listed(&members)?,
            sources: sources.collect::<Result<Vec<ActSource>, BodyError>>()?,
        })
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    // The act in another replica's journal, under the id it was made with.
    pub fn moved_to(self, handle: Handle) -> Self {
        Self { handle, ..self }
    }

    pub fn act_id(&self) -> &GestureId {
        &self.act_id
    }

    // Whether the product's stack still keeps the act.
    pub fn retained(&self) -> bool {
        self.retained
    }

    // The device rows the act wrote, each as it read before and as the act left it; none of an act that wrote none.
    pub fn local(&self) -> &[JournaledRow] {
        self.local.as_deref().unwrap_or_default()
    }

    // The act without what it wrote of a product, once that product's work is discarded; none where no source of it is left.
    pub fn without_product(self, registry: &Registry, product: &ProductName) -> Option<Self> {
        let mut sources = self.sources;
        sources.retain(|source| !registry.owns(product, &source.origin_scope));
        if sources.is_empty() {
            return None;
        }

        let local = self.local.map(|rows| JournaledRow::without_product(rows, product));
        Some(Self {
            sources,
            local,
            ..self
        })
    }

    pub fn giving_up(self, written: &WrittenRecords) -> Self {
        let sources = self.sources.into_iter().map(|source| source.giving_up(written));
        Self {
            sources: sources.collect(),
            ..self
        }
    }

    pub fn bound_to(self, held: Option<&str>) -> Self {
        let sources = self.sources.into_iter().map(|source| source.bound_to(held));
        Self {
            sources: sources.collect(),
            ..self
        }
    }

    pub fn in_epoch(self, epoch: &str, queued: &BTreeSet<String>) -> Self {
        let sources = self.sources.into_iter().map(|source| {
            let is_queued = queued.contains(&source.local_id.text());
            source.in_epoch(epoch, is_queued)
        });
        Self {
            sources: sources.collect(),
            ..self
        }
    }

    // One source for each segment of the act that left an entry.
    pub fn sources(&self) -> &[ActSource] {
        &self.sources
    }

    pub fn canonical(&self) -> Canonical {
        let sources = self.sources.iter().map(ActSource::to_json);
        let act = ObjectBuilder::new()
            .count("version", 1)
            .str("actId", self.act_id.as_str())
            .bool("retained", self.retained)
            .json("sourceEntries", Json::Array(sources.collect()));

        let Some(local) = &self.local else {
            return Canonical::new(&act.object());
        };
        let local = local.iter().map(JournaledRow::to_json).collect();
        Canonical::new(&act.json("local", Json::Array(local)).object())
    }
}

impl Entity for ReversibleAct {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key(&self.handle, &self.act_id)]
    }

    fn decode(bodies: &Bodies<'_>, _: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        Self::new(body.key().handle()?, &body.json()?)
    }
}

impl Stored for ReversibleAct {
    // An act carries its gesture id, and each record a preimage of it names, in the scope it was read in.
    fn stored(&self) -> Vec<StoredRecord> {
        let body = Body::new(Self::key(&self.handle, &self.act_id), self.canonical());

        let mut search_keys = vec![SearchKey::gesture(&self.act_id)];
        for preimage in self.sources.iter().flat_map(ActSource::preimages) {
            let record = preimage.target().record();
            search_keys.push(SearchKey::preimage(
                &self.handle,
                record.scope(),
                record.name().type_name(),
                record.name().id(),
            ));
        }
        search_keys.sort();
        search_keys.dedup();

        vec![StoredRecord::new(body, search_keys)]
    }
}
