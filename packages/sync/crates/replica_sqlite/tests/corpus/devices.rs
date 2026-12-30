use std::collections::BTreeSet;
use std::path::Path;

use sync_conformance::corpus::Corpus;
use sync_conformance::probe::{CONTRACT, load_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::id::ScopeRef;
use sync_core::json::Json;
use sync_replica::instance::open::OpenScope;
use sync_replica::replica::Replica;
use sync_replica::views::view::ViewKind;

use crate::sqlite_host::SqliteHost;

// A phone's store is a file, read by another connection than the one that writes it. Whatever device a vector starts from or expects, each decision over it and each query is answered as over a store in memory, and in as many rounds: one more would be a selection its turn passed over.
#[test]
fn over_every_corpus_device_a_store_in_a_file_answers_as_one_in_memory_does() {
    let folder = ScratchFolder::new("corpus_devices").unwrap();
    let mut seeded = 0;
    let mut subscribed = 0;
    let mut queried = 0;

    let corpora = [
        ("sync", "probe"),
        ("roadmap/sync", "roadmap"),
        ("journal/sync", "journal"),
    ];
    for (product, registry) in corpora {
        let root = Path::new(CONTRACT).join(product);
        let registry = load_registry(&root.join(format!("{registry}.registry.json"))).unwrap();
        let replica = Replica::new(registry);

        // A file of constants or a transcript holds no vector, and so no device.
        let corpus = Corpus::new(root.join("corpus"));
        let mut devices: Vec<(String, Json)> = Vec::new();
        for path in corpus.files().unwrap() {
            let file = corpus.read(&path).unwrap();
            for vector in file.vectors().unwrap_or_default() {
                for part in [vector.input(), vector.expect()] {
                    let device = part.get("device");
                    let device = device.filter(|device| device.get("replicas").is_some());
                    let place = format!("{product}/{} · {}", path.as_str(), vector.name().as_str());
                    devices.extend(device.map(|device| (place, device.clone())));
                }
            }
        }

        for (place, device) in &devices {
            let mut in_memory = MemoryHost::new(&replica);
            let mut on_disk = SqliteHost::new(&replica, &folder.new_store());
            let seed = StepCall::seed_device(device);
            assert_eq!(on_disk.request(&seed), in_memory.request(&seed), "{place}");
            seeded += 1;

            // Every scope a replica of the device pulled, confirmed a row of, or queued a write to.
            let mut scopes: BTreeSet<&str> = BTreeSet::new();
            for replica in device.get("replicas").and_then(Json::as_array).unwrap() {
                for by_scope in ["cursors", "confirmed"] {
                    let held = replica.get(by_scope).and_then(Json::as_object);
                    let held = held.into_iter().flat_map(|held| held.members());
                    scopes.extend(held.map(|(scope, _)| &**scope));
                }
                let queued = replica.get("outbox").and_then(Json::as_array).unwrap_or_default();
                let named = queued.iter().filter_map(|entry| entry.get("scope"));
                scopes.extend(named.filter_map(Json::as_str));
            }
            let scopes: Vec<ScopeRef> =
                scopes.into_iter().filter_map(|scope| ScopeRef::new(scope).ok()).collect();

            for scope in scopes.iter().filter_map(OpenScope::new) {
                let subscribe = StepCall::subscribe(&scope);
                let answered = on_disk.request(&subscribe);
                assert_eq!(answered, in_memory.request(&subscribe), "{place}");
                subscribed += 1;
            }
            assert_eq!(on_disk.most_rounds(), in_memory.most_rounds(), "{place}");

            let mut queries = vec![
                StepCall::device(),
                StepCall::subscriptions(),
                StepCall::binding(),
            ];
            for scope in &scopes {
                queries.push(StepCall::view(scope, ViewKind::Drawn));
                queries.push(StepCall::view(scope, ViewKind::Stored));
            }
            for query in &queries {
                let answered = on_disk.query(query);
                assert_eq!(answered, in_memory.query(query), "{place}");
                queried += 1;
            }
        }
    }

    assert_eq!((seeded, subscribed, queried), (1370, 557, 7484));
}
