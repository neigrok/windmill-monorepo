use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use sync_conformance::probe::CONTRACT;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::declarations::registry::Registry;
use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::json::{Json, Object};
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::cursor_rec::Tally;
use sync_replica::model::outbox_entry::OutboxEntry;
use sync_replica::store::batch::{Batch, StoreWrite};
use sync_replica::store::key::{Handle, RowSet, SearchKey, Table};
use sync_replica::store::selection::{KeySet, Selection};
use sync_replica::store::slice::Slice;

// A store is keyed for one registry. An update that adds a list and a cap finds what the older build kept once it is put again.
#[test]
fn a_body_kept_under_an_older_registry_and_put_again_under_todays_gets_todays_keys_and_counts() {
    let members = |object: &Json| -> BTreeMap<Box<str>, Json> {
        object.as_object().unwrap().members().iter().cloned().collect()
    };
    let object = |members: BTreeMap<Box<str>, Json>| Json::Object(Object::new(members));

    let probe = fs::read(Path::new(CONTRACT).join("sync/probe.registry.json")).unwrap();
    let todays_document = Json::parse(&probe).unwrap();
    let older_types =
        todays_document.get("types").and_then(Json::as_array).unwrap().iter().map(|declared| {
            if declared.get("type").and_then(Json::as_str) != Some("card") {
                return declared.clone();
            }

            // The older build's card has no order field and no cap.
            let mut card = members(declared);
            let mut fields = members(&card["fields"]);
            fields.remove("ord");
            card.insert("fields".into(), object(fields));
            card.remove("cap");
            object(card)
        });
    let mut older_document = members(&todays_document);
    older_document.insert("types".into(), Json::Array(older_types.collect()));
    let older = Registry::load(&object(older_document)).unwrap();
    let todays = Registry::load(&todays_document).unwrap();

    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let scope = ScopeRef::new("self/probe").unwrap();
    let row_set = RowSet::new(handle.clone(), scope.clone(), 0);
    let row = Json::parse(
        br#"{"t":"card","id":"cardAAAA0001","seq":3,"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa",
             "life":["alive","1000:0:r_aaaaaaaaaaaa"],
             "f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"],"ord":["a0","1000:0:r_aaaaaaaaaaaa"]}}"#,
    );
    let entry = Json::parse(
        br#"{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"ready","commitOrder":1,"lineage":"anon",
             "releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
             "intent":{"scope":"self/probe","gestureId":"g1",
                       "d":[{"t":"card","id":"cardAAAA0002","f":{"ord":["a1","5000:0:r_aaaaaaaaaaaa"]}}]}}"#,
    );

    let kept_row = ConfirmedRow::new(row_set.clone(), &older, &row.unwrap()).unwrap();
    let kept_entry = OutboxEntry::new(handle.clone(), &older, &entry.unwrap()).unwrap();
    let kept_tally = Tally::new(0).confirmed(None, Some(&kept_row));
    let mut kept = Batch::new();
    kept.put(&kept_row);
    kept.put(&kept_entry);
    let mut store = MemoryStore::new();
    store.apply(&kept.into_writes(Slice::default()));

    let confirmed_list = Selection::new(KeySet::list(
        Table::ConfirmedRow,
        SearchKey::list(&row_set, "card", "ord"),
        None,
    ));
    let queued_list = Selection::new(KeySet::list(
        Table::OutboxEntry,
        SearchKey::queued_list(&handle, &scope, "card", "ord"),
        None,
    ));
    let kept_bodies = store.bodies();
    assert_eq!(store.load(&confirmed_list).bodies(), []);
    assert_eq!(store.load(&queued_list).bodies(), []);
    assert_eq!(kept_tally.count("card"), 0);

    let held = store.slice();
    let rows = store.load(&Selection::new(KeySet::row_set(&row_set)));
    let halves = store.load(&Selection::new(KeySet::replica(
        Table::OutboxEntry,
        &handle,
    )));
    let read_row = ConfirmedRow::decode(&rows.bodies()[0], &todays).unwrap();
    let read_entry = OutboxEntry::decode(halves.bodies(), &todays).unwrap();
    let todays_tally = Tally::new(0).confirmed(None, Some(&read_row));

    // The bodies are as the store holds them, so only the registry its keys were made for says that they must be put again.
    let mut over_what_it_holds = Batch::new();
    over_what_it_holds.put(&read_row);
    over_what_it_holds.put(&read_entry);
    assert_eq!(over_what_it_holds.into_writes(held), [] as [StoreWrite; 0]);

    let mut put_again = Batch::new();
    put_again.put(&read_row);
    put_again.put(&read_entry);
    store.apply(&put_again.into_writes(Slice::default()));

    let listed = store.load(&confirmed_list);
    let queued = store.load(&queued_list);
    assert_eq!(store.bodies(), kept_bodies);
    assert_eq!(listed.bodies(), rows.bodies());
    assert_eq!(queued.bodies(), &halves.bodies()[1..]);
    assert_eq!(todays_tally.count("card"), 1);
}
