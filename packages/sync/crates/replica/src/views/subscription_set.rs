use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};

use crate::errors::BodyError;
use crate::instance::open::{Open, OpenScope};
use crate::model::intent::ScopedPrediction;
use crate::model::replica_meta::{ReplicaMeta, ReplicaState, Replicas};
use crate::model::scope_records::KnownScope;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::entity::Entity;
use crate::store::key::Table;
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;
use crate::views::view::{View, ViewKind, ViewPart, ViewSource};

// The scopes a replica is subscribed to, as the law resolves them: in its order, each once. The one set drives the pulls, the live channel and what counts as pulled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubscriptionSet {
    scopes: Vec<ScopeRef>,
}

impl SubscriptionSet {
    // The law's set, which reads no store. `views` are those a governing record may be alive in: its product scope's, drawn and stored.
    pub fn new(
        registry: &Registry,
        meta: &ReplicaMeta,
        views: &[View],
        known: &[KnownScope],
        queue: &Queue,
        open: &Open,
    ) -> Self {
        let bound = match meta.state() {
            ReplicaState::Bound(_) => true,
            ReplicaState::Anon | ReplicaState::Dormant(_) => false,
        };
        let known: BTreeSet<&ScopeRef> = known.iter().map(KnownScope::scope).collect();
        let is_known = |scope: &ScopeRef| known.contains(scope);
        let mut scopes = Vec::new();

        // A bound replica follows its products' scopes, and the tree and overlay of every governing record alive in either view.
        if bound {
            let products = registry.products().iter();
            scopes.extend(products.map(|product| ScopeRef::Product(product.name().clone())));

            let records = views.iter().flat_map(View::records);
            let governing = records.filter(|record| {
                let alive = record.record().filter(|record| record.is_alive());
                alive.is_some_and(|record| Some(record.type_decl().id()) == registry.governor())
            });
            let ids = governing.map(|record| record.name().id().to_json());
            let mut trees: Vec<TreeId> =
                ids.filter_map(|id| TreeId::new(id.as_str()?).ok()).collect();
            trees.sort_by(|a, b| Object::compare_keys(a.as_str(), b.as_str()));

            for tree in trees {
                scopes.extend([ScopeRef::Tree(tree.clone()), ScopeRef::Overlay(tree)]);
            }
        }

        // What a tab holds open: a tree, with a bound replica's own overlay of it, and an overlay opened by itself where the replica is bound. A scope known gone or not found brings nothing.
        for opened in open.scopes() {
            let brought = match opened {
                OpenScope::Tree(tree) if bound => {
                    vec![
                        ScopeRef::Tree(tree.clone()),
                        ScopeRef::Overlay(tree.clone()),
                    ]
                }
                OpenScope::Tree(tree) => vec![ScopeRef::Tree(tree.clone())],
                OpenScope::Overlay(tree) if bound => vec![ScopeRef::Overlay(tree.clone())],
                OpenScope::Overlay(_) => Vec::new(),
            };

            if !is_known(&opened.scope()) {
                scopes.extend(brought);
            }
        }

        // Every scope a command predicted in that no cursor covers yet, in the order the commands were committed.
        if bound {
            let uncovered = queue.entries().iter().flat_map(|entry| entry.uncovered());
            scopes.extend(uncovered.map(ScopedPrediction::scope).cloned());
        }

        let mut named = BTreeSet::new();
        scopes.retain(|scope| !is_known(scope) && named.insert(scope.clone()));
        Self { scopes }
    }

    // The set of the active replica, from what a slice holds; none where it lacks a body. A store of no active replica follows nothing.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        open: &Open,
    ) -> Result<Option<Self>, BodyError> {
        Self::read_without(reader, registry, open, &[])
    }

    // The set as it is once what is known of some scopes goes.
    pub(crate) fn read_without(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        open: &Open,
        unlearned: &[ScopeRef],
    ) -> Result<Option<Self>, BodyError> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Ok(None);
        };
        let Some(active) = replicas.active() else {
            return Ok(Some(Self { scopes: Vec::new() }));
        };
        let handle = active.handle();
        let bound = match active.state() {
            ReplicaState::Bound(_) => true,
            ReplicaState::Anon | ReplicaState::Dormant(_) => false,
        };

        // What only a bound replica follows is asked of the store for it alone: the governing type's records in the product scope they live in, what is queued for them, and which scopes the queue writes, by its search keys, with no entry decoded. That scope and the queue may hold far more than them, so nothing of another type is read. A signed-out replica's queue only grows, and nothing of it is followed. All of it is asked for together with what the replica knows of scopes.
        let governor = registry.governor().filter(|_| bound);
        let governed = governor.and_then(|governor| {
            let product = registry.type_decl_by_id(governor).scope().product()?;
            let product_scope = ScopeRef::Product(registry.product(product).name().clone());
            Some((product_scope, ViewPart::OneType(governor)))
        });
        let source = match &governed {
            Some((product_scope, part)) => {
                ViewSource::read(reader, registry, handle, product_scope, part)?.map(Some)
            }
            // A replica that follows no governing record reads no view, and lacks nothing for it.
            None => Some(None),
        };
        let governor = governor.map(|governor| registry.type_decl_by_id(governor).name());
        let governing = governor.map(|governor| KeySet::touching_type(handle, governor));
        let governing: Vec<KeySet> = governing.into_iter().collect();
        let queue = Queue::read(reader, registry, &governing, &Ending::none())?;
        let written = match bound {
            true => Queue::read_written(reader, handle)?,
            false => Some(Vec::new()),
        };
        let known = reader.select(&Selection::new(KeySet::replica(Table::KnownScope, handle)));

        let (Some(source), Some(known), Some(queue), Some(written)) =
            (source, known, queue, written)
        else {
            return Ok(None);
        };

        // Both views are folded from the one reading.
        let kinds = [ViewKind::Drawn, ViewKind::Stored];
        let views = source
            .iter()
            .flat_map(|source| kinds.map(|kind| View::new(registry, kind, source, &queue)));
        let views: Vec<View> = views.collect();
        let known = known.iter().map(|known| KnownScope::read(known, &[], registry));
        let mut known = known.collect::<Result<Vec<KnownScope>, BodyError>>()?;
        known.retain(|known| !unlearned.contains(known.scope()));

        // A scope that only a command's prediction follows is one the queue writes and nothing else brings. Few are, and only their entries are read.
        let set = Self::new(registry, active, &views, &known, &queue, open);
        let others = written.iter().filter(|scope| !set.scopes.contains(scope));
        let others = others.filter(|scope| known.iter().all(|known| known.scope() != *scope));
        let others = others.map(|scope| KeySet::touching_scope(handle, scope));
        let others: Vec<KeySet> = others.collect();
        if others.is_empty() {
            return Ok(Some(set));
        }

        let queue = Queue::read(reader, registry, &others, &Ending::none())?;
        Ok(queue.map(|queue| Self::new(registry, active, &views, &known, &queue, open)))
    }

    pub fn scopes(&self) -> &[ScopeRef] {
        &self.scopes
    }

    // The corpus's form: the scopes by their names, in the set's order.
    pub fn canonical(&self) -> Canonical {
        let scopes = self.scopes.iter().map(|scope| Json::String(scope.to_string().into()));
        Canonical::new(&Json::Array(scopes.collect()))
    }
}

#[cfg(test)]
mod tests {
    use std::slice;

    use sync_core::id::ReplicaId;

    use super::*;
    use crate::instance::open::TabId;
    use crate::model::confirmed_row::ConfirmedRow;
    use crate::model::cursor_rec::{CursorRec, Tally};
    use crate::model::outbox_entry::OutboxEntry;
    use crate::store::entity::Stored;
    use crate::store::key::{Handle, RowSet};
    use crate::store::slice::{Answered, Slice};

    fn probe_registry() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    fn handle() -> Handle {
        Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap())
    }

    fn meta(state_and_account: &str) -> ReplicaMeta {
        let meta = format!(
            r#"{{"replica":"rp_00000000000000000000000000000001",{state_and_account},"nextN":1,
                "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}}"#
        );
        ReplicaMeta::new(handle(), &Json::parse(meta.as_bytes()).unwrap()).unwrap()
    }

    // The product scope's two views over boards the server confirmed, each by its id and its life, and what is queued.
    fn views(registry: &Registry, boards: &[(&str, &str)], entries: &[OutboxEntry]) -> Vec<View> {
        let scope = ScopeRef::new("self/probe").unwrap();
        let row_set = RowSet::new(handle(), scope.clone(), 0);
        let rows = boards.iter().map(|(id, life)| {
            let row = format!(
                r#"{{"t":"board","id":"{id}","born":"1000:0:r_aaaaaaaaaaaa",
                    "life":["{life}","1000:0:r_aaaaaaaaaaaa"],"seq":1,"rc":1000,"ru":1000}}"#
            );
            ConfirmedRow::new(
                row_set.clone(),
                registry,
                &Json::parse(row.as_bytes()).unwrap(),
            )
        });
        let rows: Vec<ConfirmedRow> = rows.map(Result::unwrap).collect();

        let source = ViewSource::new(scope, ViewPart::Whole, rows);
        let queue = Queue::new(entries.to_vec());
        let kinds = [ViewKind::Drawn, ViewKind::Stored];
        kinds.map(|kind| View::new(registry, kind, &source, &queue)).to_vec()
    }

    // A held entry of the queue that writes one record's life in `self/probe`.
    fn held_write(
        registry: &Registry,
        order: u64,
        type_name: &str,
        id: &str,
        life: &str,
    ) -> OutboxEntry {
        let entry = format!(
            r#"{{"localId":"g{order}/0","gestureId":"g{order}","lineage":"A","scope":"self/probe",
                "state":"held","commitOrder":{order},"releaseAt":9000,"stamp":"5000:0:r_aaaaaaaaaaaa",
                "intent":{{"scope":"self/probe","gestureId":"g{order}",
                           "d":[{{"t":"{type_name}","id":"{id}","born":"1000:0:r_aaaaaaaaaaaa",
                                  "life":["{life}","5000:0:r_aaaaaaaaaaaa"]}}]}}}}"#
        );
        OutboxEntry::new(handle(), registry, &Json::parse(entry.as_bytes()).unwrap()).unwrap()
    }

    // An acked command that predicted in three scopes, the second of which a cursor covers.
    fn command(registry: &Registry, order: u64, predicted_in: [&str; 3]) -> OutboxEntry {
        let [first, covered, last] = predicted_in;
        let entry = format!(
            r#"{{"localId":"g{order}/0","gestureId":"g{order}","lineage":"A","scope":"self/probe","state":"acked",
                "commitOrder":{order},"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa","n":1,
                "digest":"7a58e6bffafdd5527c11a456d1aaa5a10c82b60ba56a84f6504137e6e575704f",
                "resultSeq":2,"resultEpoch":"ep-1",
                "intent":{{"scope":"self/probe","gestureId":"g{order}","n":1,
                           "cmd":{{"name":"probe.capture","args":{{}}}},"d":[]}},
                "predictions":[
                  {{"scope":"{first}","resultSeq":2,"d":[]}},
                  {{"scope":"{covered}","resultSeq":6,"covered":true,"d":[]}},
                  {{"scope":"{last}","resultSeq":1,"d":[]}}],
                "acceptedEffects":[{{"scope":"self/probe","beforeSeq":1,"seq":2,"rows":[]}}]}}"#
        );
        OutboxEntry::new(handle(), registry, &Json::parse(entry.as_bytes()).unwrap()).unwrap()
    }

    fn known(scope: &str, kind: &str) -> KnownScope {
        let scope = ScopeRef::new(scope).unwrap();
        KnownScope::new(handle(), scope, &Json::String(kind.into())).unwrap()
    }

    fn opened(scope: &str) -> OpenScope {
        OpenScope::new(&ScopeRef::new(scope).unwrap()).unwrap()
    }

    fn names(set: &SubscriptionSet) -> Vec<String> {
        set.scopes().iter().map(ScopeRef::to_string).collect()
    }

    #[test]
    fn a_bound_replica_follows_its_product_each_governing_record_alive_in_either_view_what_is_open_and_each_projection_no_cursor_covers()
     {
        let registry = probe_registry();
        // A held create is alive in what is drawn alone, and a board under a held delete in what is stored alone. A card alive beside them governs no tree. The queue comes as a store hands it, by its keys and not by when each was committed.
        let entries = [
            command(
                &registry,
                5,
                ["self/probe", "tree/b_00000007", "tree/b_0000000a"],
            ),
            command(
                &registry,
                4,
                ["self/probe", "tree/b_00000007", "tree/b_00000008"],
            ),
            held_write(&registry, 3, "card", "cardAAAA0001", "alive"),
            held_write(&registry, 2, "board", "b_00000003", "dead"),
            held_write(&registry, 1, "board", "b_00000009", "alive"),
        ];
        let views = views(
            &registry,
            &[("b_00000003", "alive"), ("b_00000005", "dead")],
            &entries,
        );
        let open = Open::new().with_holder(&opened("tree/b_00000006")).with_peer(
            &TabId::new("first tab"),
            &[opened("self/overlay/b_00000004"), opened("tree/b_00000003")],
        );

        let bound = meta(r#""state":"bound","account":"A""#);
        let queue = Queue::new(entries.to_vec());
        let set = SubscriptionSet::new(&registry, &bound, &views, &[], &queue, &open);

        assert_eq!(
            names(&set),
            [
                "self/probe",
                "tree/b_00000003",
                "self/overlay/b_00000003",
                "tree/b_00000009",
                "self/overlay/b_00000009",
                "tree/b_00000006",
                "self/overlay/b_00000006",
                "self/overlay/b_00000004",
                "tree/b_00000008",
                "tree/b_0000000a",
            ]
        );
        assert_eq!(
            set.canonical().as_str(),
            concat!(
                r#"["self/probe","tree/b_00000003","self/overlay/b_00000003","tree/b_00000009","#,
                r#""self/overlay/b_00000009","tree/b_00000006","self/overlay/b_00000006","#,
                r#""self/overlay/b_00000004","tree/b_00000008","tree/b_0000000a"]"#
            )
        );
    }

    #[test]
    fn a_replica_no_account_is_bound_to_follows_the_trees_held_open_and_nothing_else() {
        let registry = probe_registry();
        let entries = [command(
            &registry,
            1,
            ["self/probe", "tree/b_00000007", "tree/b_00000008"],
        )];
        let views = views(&registry, &[("b_00000003", "alive")], &entries);
        let open = Open::new()
            .with_holder(&opened("self/overlay/b_00000004"))
            .with_holder(&opened("tree/b_00000006"))
            .with_peer(&TabId::new("first tab"), &[opened("tree/b_00000002")]);

        let anon = meta(r#""state":"anon""#);
        let queue = Queue::new(entries.to_vec());
        let set = SubscriptionSet::new(&registry, &anon, &views, &[], &queue, &open);

        assert_eq!(names(&set), ["tree/b_00000006", "tree/b_00000002"]);
    }

    #[test]
    fn a_scope_known_gone_or_not_found_is_followed_by_no_way_and_a_tree_known_so_brings_no_overlay_with_it()
     {
        let registry = probe_registry();
        let views = views(
            &registry,
            &[("b_00000001", "alive"), ("b_00000002", "alive")],
            &[],
        );
        let known = [
            known("tree/b_00000001", "gone"),
            known("self/overlay/b_00000002", "not-found"),
            known("tree/b_00000003", "not-found"),
            known("self/overlay/b_00000004", "gone"),
        ];
        let open = Open::new()
            .with_holder(&opened("tree/b_00000003"))
            .with_holder(&opened("tree/b_00000004"));

        let bound = meta(r#""state":"bound","account":"A""#);
        let nothing_queued = Queue::new(Vec::new());
        let set = SubscriptionSet::new(&registry, &bound, &views, &known, &nothing_queued, &open);

        assert_eq!(
            names(&set),
            [
                "self/probe",
                "self/overlay/b_00000001",
                "tree/b_00000002",
                "tree/b_00000004"
            ]
        );
    }

    // What a reading asks its store for once it holds the replicas' metas, which one load brings whole.
    #[test]
    fn a_signed_out_replica_reads_what_it_knows_of_scopes_and_a_bound_one_its_product_scope_and_what_its_queue_names()
     {
        let registry = probe_registry();
        let every_replica = Selection::new(KeySet::table(Table::ReplicaMeta));
        let asked_after = |meta: ReplicaMeta| {
            let bodies = meta.stored().into_iter().map(|record| record.body().clone());
            let metas = Answered::new(every_replica.clone(), bodies.collect()).unwrap();
            let slice = Slice::new(vec![metas]);
            let mut reader = SliceReader::new(&slice);

            let set = SubscriptionSet::read(&mut reader, &registry, &Open::new()).unwrap();
            assert_eq!(set, None);
            reader.into_lacks()
        };

        let known = Selection::new(KeySet::replica(Table::KnownScope, &handle()));
        let governing = Selection::new(KeySet::touching_type(&handle(), "board"));
        let written = Selection::new(KeySet::writing(&handle()));
        let product_scope = ScopeRef::new("self/probe").unwrap();
        let cursor = CursorRec::key(&handle(), &product_scope);
        let cursor = Selection::new(KeySet::keys(BTreeSet::from([cursor])));

        let signed_out = asked_after(meta(r#""state":"anon""#));
        let bound = asked_after(meta(r#""state":"bound","account":"A""#));

        assert_eq!(signed_out, slice::from_ref(&known));
        // A bound replica's queue may be thousands long, and is never asked for whole.
        assert_eq!(bound, [governing, written, known, cursor]);
    }

    // The product scope holds far more than its governing records: the set must read none of the rest.
    #[test]
    fn a_bound_replica_reads_of_its_product_scope_the_rows_of_the_governing_type_alone() {
        let registry = probe_registry();
        let product_scope = ScopeRef::new("self/probe").unwrap();

        let bound = meta(r#""state":"bound","account":"A""#);
        let metas = bound.stored().into_iter().map(|record| record.body().clone());
        let every_replica = Selection::new(KeySet::table(Table::ReplicaMeta));

        let cursor = br#"{"cursor":null,"digest":"0000000000000000000000000000000000000000000000000000000000000000","booted":true}"#;
        let cursor = Json::parse(cursor).unwrap();
        let cursor = CursorRec::new(
            handle(),
            product_scope.clone(),
            &cursor,
            Tally::new(0),
            None,
        )
        .unwrap();
        let cursors = cursor.stored().into_iter().map(|record| record.body().clone());
        let cursor_key = CursorRec::key(&handle(), &product_scope);
        let cursor_key = Selection::new(KeySet::keys(BTreeSet::from([cursor_key])));

        let known = Selection::new(KeySet::replica(Table::KnownScope, &handle()));
        let governing = Selection::new(KeySet::touching_type(&handle(), "board"));
        let written = Selection::new(KeySet::writing(&handle()));
        let loaded = Slice::new(vec![
            Answered::new(every_replica, metas.collect()).unwrap(),
            Answered::new(cursor_key, cursors.collect()).unwrap(),
            Answered::new(known, Vec::new()).unwrap(),
            Answered::met(governing, Vec::new()).unwrap(),
            Answered::met(written, Vec::new()).unwrap(),
        ]);
        let mut reader = SliceReader::new(&loaded);

        let set = SubscriptionSet::read(&mut reader, &registry, &Open::new()).unwrap();

        let boards = KeySet::typed_rows(&cursor.row_set(), "board");
        assert_eq!(set, None);
        assert_eq!(reader.into_lacks(), [Selection::new(boards)]);
    }
}
