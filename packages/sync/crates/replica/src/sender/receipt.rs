use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::ScopeRef;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::RECEIPT_MAX_BYTES;
use sync_core::receipt::{EffectReceipt, RowReceipt};
use sync_core::seq::Seq;
use sync_core::versions::{Slot, SlotVersion};

use crate::model::outbox_entry::OutboxEntry;
use crate::model::references::{Mapping, RecordMap};
use crate::sender::server_answer::Accepted;

// What the server says it accepted of one entry, scope by scope. None of an entry that predicted in no scope of its own, whose answer says none.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopedReceipt(Option<Vec<EffectReceipt>>);

// An answer that accepts an entry with a receipt no replica can read, or with one where none belongs. The server holds the write all the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnreadReceipt;

impl ScopedReceipt {
    // The receipt an answer gives an entry, held to all the law asks of it: the entry's own scope first and the others by their names, each scope once and each one its command predicted in, and in each the rows that changed at its seq, in their order, with a version of its kind for each slot.
    pub fn new(
        registry: &Registry,
        entry: &OutboxEntry,
        accepted: &Accepted,
    ) -> Result<Self, UnreadReceipt> {
        let kit = accepted.detail().and_then(|detail| detail.get("windmillKit"));
        if !entry.is_scoped() {
            return match kit {
                Some(_) => Err(UnreadReceipt),
                None => Ok(Self(None)),
            };
        }

        let known = accepted.detail().and_then(Json::as_object);
        let known = known.filter(|detail| detail.holds_only(&["windmillKit", "command"]));
        let kit = kit.filter(|_| known.is_some()).ok_or(UnreadReceipt)?;
        let effects = Self::parse(kit).ok_or(UnreadReceipt)?;

        let written = effects.iter().map(EffectReceipt::scope);
        let written: BTreeSet<ScopeRef> = written.cloned().collect();
        let in_order = effects.is_sorted_by_key(|effect| {
            let scope = effect.scope();
            (scope != entry.intent().scope(), scope.to_string())
        });
        let origin = effects.first().filter(|origin| origin.scope() == entry.intent().scope());
        let answered = origin.is_some_and(|origin| {
            origin.before_seq().is_some() && origin.seq().map(Seq::get) == Some(accepted.seq())
        });
        let sound = effects.iter().all(|effect| Self::is_sound(registry, effect));
        if written.len() != effects.len() || !in_order || !answered || !sound {
            return Err(UnreadReceipt);
        }

        // A scope the command predicted in may go by another name by now, that of the record its answer resolved the scope's own to.
        let map = RecordMap::new(registry, &Self::governors(registry, entry, accepted));
        let predicted = entry.predictions().iter();
        let answers_each = predicted
            .map(|prediction| map.scope(prediction.scope()))
            .all(|scope| written.contains(&scope));
        match answers_each {
            true => Ok(Self(Some(effects))),
            false => Err(UnreadReceipt),
        }
    }

    fn parse(kit: &Json) -> Option<Vec<EffectReceipt>> {
        let members = kit.as_object().filter(|kit| kit.holds_only(&["v", "effects"]))?;
        let version = members.get("v")?.as_number()?.safe_count()?;
        let within = Canonical::new(kit).as_str().len() <= RECEIPT_MAX_BYTES.get();
        if version != 1 || kit.holds_nul() || !within {
            return None;
        }

        members.get("effects")?.as_array()?.iter().map(EffectReceipt::parse).collect()
    }

    // Each governing record the answer resolved to another, by the id the entry's scopes know it by now.
    fn governors(registry: &Registry, entry: &OutboxEntry, accepted: &Accepted) -> Vec<Mapping> {
        let own_scope = entry.intent().scope();
        let mapped = accepted.write().unwrap_or_default().iter();
        let governing = mapped.filter(|mapped| {
            let declared = registry.type_decl(mapped.name().type_name());
            declared.is_some_and(|declared| declared.governs())
        });
        let mappings = governing.flat_map(|mapped| {
            let targets = entry.write_targets().unwrap_or_default().iter();
            let resolved = targets.filter(|target| *target.source() == mapped.source());
            let resolved = resolved.map(|target| target.name());
            let known = [mapped.source()].into_iter().chain(resolved);
            known.map(|from| Mapping::new(from, mapped.id().clone(), own_scope.clone()))
        });
        mappings.collect()
    }

    fn is_sound(registry: &Registry, effect: &EffectReceipt) -> bool {
        let Some(kind) = registry.scope_kind(effect.scope()) else {
            return false;
        };
        let Some(seq) = effect.seq() else {
            return effect.before_seq().is_none() && effect.rows().is_empty();
        };
        let before = effect.before_seq();
        if before.is_some_and(|before| before > seq) {
            return false;
        }

        let in_order = effect.rows().is_sorted_by(|row, next| {
            (row.type_name(), row.id().canonical().as_str())
                < (next.type_name(), next.id().canonical().as_str())
        });
        in_order
            && effect.rows().iter().all(|row| {
                let declared = registry.type_decl(row.type_name());
                let declared = declared.filter(|declared| declared.scope() == kind);
                let at_seq = seq > Seq::ZERO && row.row_seq() == seq && before != Some(seq);
                let after_its_own = match row.before_row_seq() {
                    Some(row_before) => {
                        row_before < row.row_seq()
                            && before.is_some_and(|before| row_before <= before)
                    }
                    None => true,
                };

                at_seq
                    && after_its_own
                    && declared.is_some_and(|declared| {
                        registry.check_id(declared, &row.id().to_json()).is_ok()
                            && Self::holds_versions(declared, row)
                    })
            })
    }

    // Whether a row's slots are its type's, each once and in the order a row lists them, a text's revision no later than the row, and of a new row its birth and its life.
    fn holds_versions(declared: &TypeDecl, row: &RowReceipt) -> bool {
        let slots: Vec<Slot> = row.slots().iter().map(|version| version.slot()).collect();
        let in_order = slots.is_sorted_by(|slot, next| slot < next);
        let is_declared = slots.iter().all(|slot| slot.is_declared(declared));
        let texts = row.slots().iter().all(|version| match version {
            SlotVersion::Text(_, revision) => *revision > Seq::ZERO && *revision <= row.row_seq(),
            SlotVersion::Born(_) | SlotVersion::Life(_) | SlotVersion::Field(..) => true,
        });
        let whole = row.before_row_seq().is_some()
            || (!declared.identity().is_born() || slots.contains(&Slot::Born))
                && (!declared.life() || slots.contains(&Slot::Life));

        in_order && is_declared && texts && whole
    }

    pub fn effects(&self) -> Option<&[EffectReceipt]> {
        self.0.as_deref()
    }
}
