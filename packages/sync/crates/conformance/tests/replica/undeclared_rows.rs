use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::digest::{Digest, RowHash};
use sync_core::id::{RecordId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::cursor_rec::Tally;
use sync_replica::store::batch::{Batch, Stored};
use sync_replica::store::key::{Handle, RowSet, SearchKey, Table};
use sync_replica::store::selection::{KeySet, Selection};
use sync_replica::store::slice::Slice;

// A newer server may page a type this build's registry does not declare, which the device keeps and hashes as it came.
#[test]
fn a_row_of_an_undeclared_type_is_kept_to_the_byte_counted_in_no_cap_and_found_only_by_its_row_set()
{
    let registry = load_probe_registry().unwrap();
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
    let paged = br#"{"f":{"ord":["a0","1000:0:srv"],"parentId":["first","1000:0:srv"]},"id":"later","life":["alive","1000:0:srv"],"rc":1000,"ru":1000,"seq":1,"t":"type-of-a-later-registry"}"#;

    let row = ConfirmedRow::new(row_set.clone(), &registry, &Json::parse(paged).unwrap()).unwrap();
    let tally = Tally::new(0).confirmed(None, Some(&row));

    let mut batch = Batch::new();
    batch.put(&row);
    let mut store = MemoryStore::new();
    store.apply(&batch.into_writes(Slice::default()));

    let found = store.load(&Selection::new(KeySet::row_set(&row_set)));
    let [body] = found.bodies() else {
        panic!("the row set's range finds the one row it holds");
    };
    let read_again = ConfirmedRow::decode(body, &registry).unwrap();
    assert_eq!(body.text().as_str().as_bytes(), paged);
    assert_eq!(read_again.stored(), row.stored());

    let list = SearchKey::list(&row_set, "type-of-a-later-registry", "ord");
    let by_place = store.load(&Selection::new(KeySet::list(
        Table::ConfirmedRow,
        list,
        None,
    )));
    let first = RecordId::new(&Json::String("first".into())).unwrap();
    let by_parent = store.load(&Selection::new(KeySet::children(
        &row_set,
        "type-of-a-later-registry",
        &first,
    )));
    assert_eq!(by_place.bodies(), []);
    assert_eq!(by_parent.bodies(), []);
    assert_eq!(row.stored()[0].search_keys(), []);

    let hashed_as_it_came = RowHash::new(&Canonical::new(&Json::parse(paged).unwrap()));
    assert_eq!(row.counted(), None);
    assert_eq!(tally.count("type-of-a-later-registry"), 0);
    assert_eq!(
        tally.digest(),
        Digest::ZERO.apply(None, Some(hashed_as_it_came))
    );
}
