use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::limits::LIVE_INLINE_BYTES;
use sync_core::seq::Seq;

use crate::admission::caps::Counts;
use crate::admission::working::{HeldRow, Working};
use crate::ports::product::{Change, Committed, Origin, RevisionsKept};
use crate::ports::publisher::Frame;
use crate::ports::store::{Batch, Epoch, ScopeHead, TextField};
use crate::revisions::HistoryChange;

// Steps 13 to 15: the batch to commit, the changes a projection reads, and the frames to publish.
#[derive(Debug)]
pub struct Applied {
    batch: Batch,
    changes: Vec<Change>,
    frames: Vec<Frame>,
    // The epoch the admission read; none for a builder's answer that admitted no intent.
    epoch: Option<Epoch>,
}

impl Applied {
    // Each scope with a changed record advances once: seq, counters, rows, digest and clock floor.
    pub fn new(
        working: &Working,
        counts: &Counts,
        registry: &Registry,
        revisions_kept: RevisionsKept,
        epoch: &Epoch,
    ) -> Self {
        let mut batch = Batch::new();
        let mut changes = Vec::new();
        let mut heads: BTreeMap<ScopeKey, ScopeHead> = BTreeMap::new();
        let mut written: BTreeMap<ScopeKey, Vec<(&str, &RecordId, &Canonical)>> = BTreeMap::new();
        let mut replaced_texts: BTreeSet<TextField> = BTreeSet::new();

        for record in working.records().in_order() {
            for (field, change) in record.histories() {
                match change {
                    HistoryChange::Archived(revision) if record.changed() => {
                        replaced_texts.insert(field.clone());
                        batch.keep_revision(revision.clone());
                    }
                    HistoryChange::Archived(_) => {}
                    HistoryChange::Forgotten => batch.forget_text(field.clone()),
                }
            }

            let Some(row_write) = record.row_write() else {
                continue;
            };
            let scope = record.address().scope();
            let Some(head) = heads.remove(scope).or_else(|| working.head(scope).cloned()) else {
                unreachable!("a changed record's scope is one the admission locked");
            };

            let held = working.row(record.address());
            let after = record.after();
            let stored = row_write.stored_row();
            let digest = head.digest().apply(held.and_then(HeldRow::hash), stored.hash());
            let head = head.with_seq(after.seq()).with_digest(digest);
            let head = match after.record().latest_server_stamp() {
                Some(stamp) => head.with_server_stamp(&stamp),
                None => head,
            };
            let head = match after.record().opens(registry) {
                Some(open) => head.with_open(open),
                None => head,
            };

            let key = record.address().key();
            let type_name = registry.type_decl_by_id(key.type_id()).name();
            written.entry(scope.clone()).or_default().push((type_name, key.id(), stored.wire()));
            batch.put_row(row_write.clone());
            let before = held.and_then(HeldRow::row).cloned();
            let created_by = record.created_by().clone();
            let change = Change::new(scope.clone(), before, after.clone(), created_by);
            changes.push(change);
            heads.insert(scope.clone(), head);
        }

        if let Some(prune) = revisions_kept.prune(replaced_texts, working.server_now()) {
            batch.prune_revisions(prune);
        }

        for (scope, types) in counts.scopes() {
            let Some(head) = heads.remove(scope) else {
                continue;
            };
            let head = types.iter().fold(head, |head, (type_id, count)| {
                head.with_counter(*type_id, *count)
            });
            heads.insert(scope.clone(), head);
        }

        // A frame's rows by type name, then id, whatever order the registry numbers types in.
        let written: BTreeMap<ScopeKey, Vec<&Canonical>> = written
            .into_iter()
            .map(|(scope, mut rows)| {
                rows.sort_by(|(a_type, a_id, _), (b_type, b_id, _)| {
                    a_type.cmp(b_type).then_with(|| a_id.cmp(b_id))
                });
                (scope, rows.into_iter().map(|(_, _, wire)| wire).collect())
            })
            .collect();

        let origin = working.intent().scope();
        let origin_first = heads.get(origin).into_iter();
        let others = heads.values().filter(|head| head.key() != origin);
        let frames = origin_first.chain(others).map(|head| Frame::Change {
            head: head.clone(),
            epoch: epoch.clone(),
            rows: Self::inline_rows(written.get(head.key()).map_or(&[], Vec::as_slice)),
        });
        let mut frames: Vec<Frame> = frames.collect();

        for created in working.created() {
            if heads.contains_key(created) {
                continue;
            }
            let Some(head) = working.head(created) else {
                unreachable!("a created scope's head is the one the admission inserted");
            };
            frames.push(Frame::Birth { head: head.clone() });
            batch.put_scope(head.clone());
        }
        for head in heads.into_values() {
            batch.put_scope(head);
        }

        Self {
            batch,
            changes,
            frames,
            epoch: Some(epoch.clone()),
        }
    }

    // A builder's answer, which admitted nothing: no head advances and no frame goes out.
    pub fn nothing() -> Self {
        Self {
            batch: Batch::new(),
            changes: Vec::new(),
            frames: Vec::new(),
            epoch: None,
        }
    }

    // Step 15: each killed scope over its applied head, its death after every other frame.
    pub fn with_deaths(mut self, killed: Vec<ScopeHead>) -> Self {
        for head in killed {
            self.frames.push(Frame::Death { head: head.clone() });
            self.batch.put_scope(head);
        }
        self
    }

    // Stored rows comma-joined as a frame inlines them; none when their jcs array passes the bound.
    pub fn inline_rows(rows: &[&Canonical]) -> Option<Box<str>> {
        let texts: Vec<&str> = rows.iter().map(|row| row.as_str()).collect();
        let texts_length: usize = texts.iter().map(|text| text.len()).sum();
        let commas_length = texts.len().saturating_sub(1);
        if "[]".len() + texts_length + commas_length > LIVE_INLINE_BYTES.get() {
            return None;
        }

        Some(texts.join(",").into())
    }

    pub fn batch(&self) -> &Batch {
        &self.batch
    }

    pub fn epoch(&self) -> Option<&Epoch> {
        self.epoch.as_ref()
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    // The origin scope's seq after the admission, the one an `ok` names.
    pub fn seq(&self, working: &Working) -> Seq {
        let origin = working.intent().scope();
        if let Some(applied) = self.batch.scopes().get(origin) {
            return applied.seq();
        }

        working.origin_head().seq()
    }

    // What the commit takes: the batch, what the projection reads, and the frames to publish after.
    pub fn into_parts(self, origin: &Origin, working: &Working) -> (Batch, Committed, Vec<Frame>) {
        let committed = Committed::new(
            working.caller().clone(),
            origin.clone(),
            working.intent().gesture().cloned(),
            working.server_now(),
            self.changes,
            self.batch.forgotten_texts().clone(),
            working.created().clone(),
        );
        (self.batch, committed, self.frames)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, ReplicaId, TreeId};
    use sync_core::json::Json;
    use sync_core::limits::MAX_RECORD_BYTES;
    use sync_core::row::Row;
    use sync_core::seq::IntentNumber;

    use super::*;
    use crate::admission::join::JoinPass;
    use crate::admission::{identity, shape};
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, LockMode, RowState, RowWrite, StoredRow};

    #[test]
    fn a_scope_advances_once_for_all_its_changes_and_stores_a_killed_spent_record_thin() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = Json::parse(
            br#"{"scope": "self/probe", "d": [
                {"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"]},
                {"t": "card", "id": "card0002", "born": "2000:0:r_aaaaaaaaaaaa", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                 "f": {"title": ["Small task", "2000:0:r_aaaaaaaaaaaa"]}}]}"#,
        )
        .unwrap();
        let intent = shape::check(&registry, &john, &origin, &intent, server_now).unwrap();

        let card = registry.type_decl("card").unwrap().id();
        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap())
            .with_seq(Seq::new(4).unwrap())
            .with_counter(card, 1);
        let scope = head.key().clone();
        let row = Json::parse(
            br#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                "born": "1000:0:r_aaaaaaaaaaaa", "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]},
                "seq": 4, "rc": 1000, "ru": 1000}"#,
        )
        .unwrap();
        let row = StoredRow::new(scope.clone(), &Row::decode(&registry, &row).unwrap());

        let working = Working::new(&john, intent, server_now)
            .with_locked(vec![HeldScope::new(head, LockMode::NoKeyUpdate, false)])
            .with_rows(vec![row])
            .unwrap();
        let identified = identity::apply(&working).unwrap();
        let working = JoinPass::new(working.with_identified(identified), None, MAX_RECORD_BYTES)
            .run()
            .unwrap();
        let counts = Counts::new(&working).unwrap();

        let applied = Applied::new(
            &working,
            &counts,
            &registry,
            RevisionsKept::All,
            &Epoch::new("ep-1").unwrap(),
        );

        let heads: Vec<(u64, u64)> = applied
            .batch()
            .scopes()
            .values()
            .map(|head| (head.seq().get(), head.counter(card)))
            .collect();
        let rows: Vec<(u64, bool)> = applied
            .batch()
            .rows()
            .values()
            .map(RowWrite::stored_row)
            .map(|row| {
                let spent = match row.state() {
                    RowState::Spent => true,
                    RowState::Present { .. } | RowState::Dead { .. } => false,
                };
                (row.seq().get(), spent)
            })
            .collect();
        let frames: Vec<(ScopeKey, u64)> = applied
            .frames()
            .iter()
            .map(|frame| match frame {
                Frame::Change { head, .. } => (head.key().clone(), head.seq().get()),
                Frame::Birth { .. } | Frame::Death { .. } | Frame::Erased { .. } => {
                    unreachable!("a change of one product scope creates and kills none")
                }
            })
            .collect();
        assert_eq!(heads, [(5, 1)]);
        assert_eq!(rows, [(5, true), (5, false)]);
        assert_eq!(frames, [(scope, 5)]);
        assert_eq!(applied.seq(&working), Seq::new(5).unwrap());
    }

    #[test]
    fn the_product_is_told_which_texts_were_forgotten_of_a_record_left_as_it_was_too() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();

        let head = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap())
            .with_seq(Seq::new(4).unwrap());
        let row = Json::parse(
            br#"{"t": "mark", "id": "oak", "x": {"diary": {"text": "Had tea.", "rev": 4, "merged": false}},
                "seq": 4, "rc": 1000, "ru": 1000}"#,
        )
        .unwrap();
        let row = StoredRow::new(head.key().clone(), &Row::decode(&registry, &row).unwrap());

        // The other device had replaced every word of the text that this one deletes, or none of them.
        let told = ["Big task.", "Had tea."].map(|deleted| {
            let intent = format!(
                r#"{{"scope": "self/overlay/b_00000001", "d": [{{"t": "mark", "id": "oak",
                    "x": {{"diary": {{"text": "", "base": {{"text": "{deleted}"}}}}}}}}]}}"#
            );
            let intent = Json::parse(intent.as_bytes()).unwrap();
            let intent = shape::check(&registry, &john, &origin, &intent, server_now).unwrap();

            let working = Working::new(&john, intent, server_now)
                .with_locked(vec![HeldScope::new(
                    head.clone(),
                    LockMode::NoKeyUpdate,
                    false,
                )])
                .with_rows(vec![row.clone()])
                .unwrap();
            let identified = identity::apply(&working).unwrap();
            let working =
                JoinPass::new(working.with_identified(identified), None, MAX_RECORD_BYTES)
                    .run()
                    .unwrap();
            let counts = Counts::new(&working).unwrap();
            let applied = Applied::new(
                &working,
                &counts,
                &registry,
                RevisionsKept::All,
                &Epoch::new("ep-1").unwrap(),
            );

            let (_, committed, _) = applied.into_parts(&origin, &working);
            let forgotten = committed.forgotten_texts().iter().map(|text| text.row().key().clone());
            (committed.changes().len(), forgotten.collect::<Vec<_>>())
        });

        let mark = row.address().key().clone();
        assert_eq!(told, [(0, vec![mark.clone()]), (1, vec![mark])]);
    }

    #[test]
    fn rows_go_out_inline_up_to_the_last_byte_their_array_may_take() {
        let fitting = LIVE_INLINE_BYTES.get() - r#"["Big task",""]"#.len();

        let inlined = [fitting, fitting + 1].map(|length| {
            let rows = ["Big task".to_string(), "a".repeat(length)];
            let rows = rows.map(|row| Canonical::new(&Json::String(row.into())));
            Applied::inline_rows(&rows.each_ref()).map(|rows| format!("[{rows}]").len())
        });

        assert_eq!(inlined, [Some(65_536), None]);
    }
}
