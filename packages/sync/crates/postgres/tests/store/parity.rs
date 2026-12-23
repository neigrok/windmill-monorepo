use std::collections::{BTreeMap, BTreeSet};
use std::panic::{self, AssertUnwindSafe};
use std::slice;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::digest::PayloadDigest;
use sync_core::errors::ForeignDeclaration;
use sync_core::id::{
    AccountId, RecordId, RecordKey, ReplicaId, RequestId, ScopeKey, TreeId, TypeId,
};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::record::Register;
use sync_core::row::Row;
use sync_core::seq::{Seq, Serial};
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_server::access::{Reader, Writable};
use sync_server::errors::StoreFault;
use sync_server::ports::store::{
    Batch, Epoch, FoundRows, HeldScope, LockMode, OwnedRows, ReadTransaction, Replica, Request,
    RequestKey, Revision, RevisionKey, RevisionRepository, RowAddress, RowRepository, RowState,
    RowWrite, ScopeHead, ScopeLocks, ScopeRepository, SerialGroup, Store, StoredRow, TextField,
    WriteTransaction,
};
use sync_server::revisions::RevisionPrune;

use crate::database::{
    probe_registry, probe_scope, probe_tree, row_serials_table, row_write, serial_registry,
    with_registry_store, with_store, writable,
};

// What the ports admission added answer, in one write that ends uncommitted.
#[derive(Debug, PartialEq)]
struct Answers {
    first_pass: Vec<HeldScope>,
    second_pass: Vec<HeldScope>,
    holders: Vec<RowAddress>,
    greatest: BTreeMap<SerialGroup, Serial>,
    revisions: Vec<Revision>,
}

// The same calls against either store: the memory store's answers are the ones to match.
async fn answer<S: Store>(
    store: &S,
    locks: &ScopeLocks,
    holders: &[RecordKey],
    groups: &[SerialGroup],
    revisions: &[RevisionKey],
) -> Answers {
    let mut write = store.maintain().await.unwrap();
    let first_pass = write.scopes().lock(locks).await.unwrap();
    let second_pass = write.scopes().lock(locks).await.unwrap();
    let holders = write.rows().find_holders(holders).await.unwrap();
    let greatest = write.rows().find_max_serials(groups).await.unwrap();
    let revisions = write.revisions().find(revisions).await.unwrap();

    Answers {
        first_pass,
        second_pass,
        holders,
        greatest,
        revisions,
    }
}

// Each batch committed on its own, then the revisions at these keys read, in either store.
async fn kept_after_each<S: Store>(
    store: &S,
    batches: Vec<Batch>,
    keys: &[RevisionKey],
) -> Vec<Vec<Revision>> {
    let mut kept = Vec::new();
    for batch in batches {
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        kept.push(write.revisions().find(keys).await.unwrap());
    }
    kept
}

// What admission reads: each parent's children, each scope's alive rows, and the overlays locked.
#[derive(Debug, PartialEq)]
struct Related {
    children: Vec<FoundRows>,
    alive: Vec<FoundRows>,
    governed: Vec<ScopeHead>,
}

// Commits each batch alone, then asks children and alive rows and locks overlays in a rolled-back write.
async fn related_after_each<S: Store>(
    store: &S,
    batches: Vec<Batch>,
    asked: &[(Vec<RowAddress>, TypeId)],
    scopes: &[ScopeKey],
    trees: &[Writable],
) -> Vec<Related> {
    let mut related = Vec::new();
    for batch in batches {
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let mut children = Vec::new();
        for (parents, child_type) in asked {
            children.push(write.rows().find_children(parents, *child_type).await.unwrap());
        }
        let mut alive = Vec::new();
        for scope in scopes {
            alive.push(write.rows().find_alive(scope).await.unwrap());
        }
        let governed = write.scopes().lock_governed(trees).await.unwrap();
        write.rollback().await.unwrap();

        related.push(Related {
            children,
            alive,
            governed,
        });
    }
    related
}

// What each lock-free read answers: the rows asked, the children of those addresses, which have none, and alive rows.
async fn found_in_each<S: Store>(
    store: &S,
    asked: &[RowAddress],
    child_type: TypeId,
    scopes: [&ScopeKey; 4],
) -> Vec<FoundRows> {
    let mut write = store.maintain().await.unwrap();
    let mut found = Vec::new();
    found.push(write.rows().find(asked).await.unwrap());
    found.push(write.rows().find_children(asked, child_type).await.unwrap());
    for scope in scopes {
        found.push(write.rows().find_alive(scope).await.unwrap());
    }
    found
}

// What each store read that takes a declaration refuses, asked by one in the scope and of its owner.
async fn refused_at_each_read<S: Store>(
    store: &S,
    owner: &AccountId,
    scope: &ScopeKey,
    declared: &TypeDecl,
) -> Vec<Option<StoreFault>> {
    let mut read = store.read().await.unwrap();
    vec![
        read.holds_visible(scope, &[declared]).await.err(),
        read.tally_visible(scope, declared).await.err(),
        read.find_rows(scope, declared).await.err(),
        read.find_rows_by_ids(scope, declared, &[]).await.err(),
        read.find_owned_rows(owner, &[declared]).await.err(),
        read.find_rows_in_scopes(slice::from_ref(scope), &[declared]).await.err(),
    ]
}

// Each batch committed on its own, then each scope's hello reads of its types and its boot's count.
async fn hello_reads_after_each<S: Store>(
    store: &S,
    batches: Vec<Batch>,
    asked: &[(ScopeKey, Vec<&TypeDecl>)],
) -> Vec<Vec<String>> {
    let mut answered = Vec::new();
    for batch in batches {
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut read = store.read().await.unwrap();
        let mut reads = Vec::new();
        for (scope, types) in asked {
            let holds = read.holds_visible(scope, types).await.unwrap();
            let boot_rows = read.count_boot_rows(scope, Seq::new(9).unwrap()).await.unwrap();
            reads.push(format!("{scope}: holds {holds}, boots {boot_rows}"));

            for type_decl in types {
                let tally = read.tally_visible(scope, type_decl).await.unwrap();
                let name = type_decl.name();
                let last = tally.last_written_at().map(EpochMs::get);
                reads.push(format!(
                    "{scope} {name}: {} visible, last {last:?}",
                    tally.count()
                ));
            }
        }
        answered.push(reads);
    }
    answered
}

// Whether the store holds anything of each account, in either store.
async fn holds_in_each<S: Store>(store: &S, accounts: &[AccountId]) -> Vec<bool> {
    let mut read = store.read().await.unwrap();
    let mut holds = Vec::new();
    for account in accounts {
        holds.push(read.find_footprint(account).await.unwrap().holds());
    }
    holds
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn the_ports_admission_added_answer_as_the_memory_store_does_for_one_stored_state() {
    let registry = serial_registry();
    with_registry_store("parity", Arc::clone(&registry), async |store, _pool| {
        let lap_decl = registry.type_decl("lap").unwrap();
        let card = registry.type_decl("card").unwrap();
        let no = lap_decl.field("no").unwrap();
        let john = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let jane = probe_scope("Jane Doe").with_seq(Seq::new(1).unwrap());

        let lap = |id: &str, run: &str, life: &str, numbered: &str| {
            let row = format!(
                r#"{{"t": "lap", "id": "{id}", "life": ["{life}", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["{run}", "1200:0:r_aaaaaaaaaaaa"]}}{numbered},
                    "seq": 1, "rc": 1200, "ru": 1300}}"#
            );
            Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()).unwrap()
        };
        let lap_write = |scope: &ScopeHead, id: &str, run: &str, life: &str, numbered: &str| {
            RowWrite::new(scope.key().clone(), &lap(id, run, life, numbered))
        };
        let first_run = r#"{"t": "run", "id": "run00001", "life": ["alive", "1100:0:srv"], "born": "1100:0:srv",
            "f": {"startedAt": [1100, "1100:0:srv"]}, "seq": 1, "rc": 1100, "ru": 1100}"#;
        let card_named_as_the_run = r#"{"t": "card", "id": "run00001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let spent_thin = r#"{"born":"1200:0:r_aaaaaaaaaaaa","id":"lap00004","life":["dead","1300:0:r_aaaaaaaaaaaa"],"seq":1,"t":"lap"}"#;

        let card_id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let card_row = RowAddress::new(john.key().clone(), RecordKey::new(card.id(), card_id));
        let title = TextField::new(card_row.clone(), card.field("title").unwrap().id());
        let body = TextField::new(card_row, card.field("body").unwrap().id());
        let revision_key =
            |field: &TextField, rev: u64| RevisionKey::new(field.clone(), Seq::new(rev).unwrap());
        let revision = |field: &TextField, rev: u64, text: &str| {
            let archived_at = EpochMs::new(1000 * rev).unwrap();
            Revision::new(revision_key(field, rev), text, Object::default(), archived_at)
        };

        let seeded = || {
            let mut batch = Batch::new();
            batch.put_scope(john.clone());
            batch.put_scope(jane.clone());

            batch.put_row(row_write(&registry, john.key(), first_run));
            batch.put_row(lap_write(&john, "lap00001", "run00001", "alive", r#", "v": {"no": 1}"#));
            batch.put_row(lap_write(&john, "lap00002", "run00001", "alive", r#", "v": {"no": 4}"#));
            batch.put_row(lap_write(&john, "lap00003", "run00001", "dead", r#", "v": {"no": 9}"#));
            batch.put_row(RowWrite::spent(
                john.key().clone(),
                Arc::clone(lap_decl),
                RecordId::new(&Json::String("lap00004".into())).unwrap(),
                Seq::new(1).unwrap(),
                Canonical::new(&Json::parse(spent_thin.as_bytes()).unwrap()),
            ));
            batch.put_row(lap_write(&john, "lap00005", "run00001", "alive", ""));
            batch.put_row(lap_write(&john, "lap00006", "run00002", "alive", r#", "v": {"no": 2}"#));
            batch.put_row(lap_write(&jane, "lap00007", "run00001", "alive", r#", "v": {"no": 7}"#));
            batch.put_row(row_write(&registry, jane.key(), card_named_as_the_run));

            batch.keep_revision(revision(&title, 1, "Big task"));
            batch.keep_revision(revision(&title, 2, "Bigger task"));
            batch.keep_revision(revision(&body, 1, "Original body"));
            batch
        };
        let memory = MemoryStore::new(Arc::clone(store.registry()), Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ())).unwrap();
        memory.maintain().await.unwrap().commit(seeded()).await.unwrap();
        store.maintain().await.unwrap().commit(seeded()).await.unwrap();

        let mut locks = ScopeLocks::new();
        locks.lock(&writable(&john), LockMode::NoKeyUpdate);
        locks.create(&writable(&probe_scope("Jane Doe")), LockMode::NoKeyUpdate);
        locks.create(&writable(&probe_scope("Jim Doe")), LockMode::NoKeyUpdate);
        locks.lock(&writable(&probe_scope("Joe Doe")), LockMode::KeyShare);

        let lap_key = |id: &str| {
            RecordKey::new(lap_decl.id(), RecordId::new(&Json::String(id.into())).unwrap())
        };
        let run_key = RecordKey::new(
            registry.type_id("run").unwrap(),
            RecordId::new(&Json::String("run00001".into())).unwrap(),
        );
        let holders = [
            lap_key("lap00007"),
            run_key,
            lap_key("lap00001"),
            lap_key("lap00099"),
            lap_key("lap00007"),
        ];

        let group = |scope: &ScopeHead, run: &str| {
            SerialGroup::new(scope.key().clone(), lap("lap00000", run, "alive", "").record(), no)
        };
        let groups = [
            group(&john, "run00001"),
            group(&john, "run00002"),
            group(&jane, "run00001"),
            group(&john, "run00003"),
            group(&john, "run00001"),
        ];

        let revisions = [
            revision_key(&title, 2),
            revision_key(&body, 9),
            revision_key(&title, 2),
            revision_key(&body, 1),
        ];

        let in_memory = answer(&memory, &locks, &holders, &groups, &revisions).await;
        let in_postgres = answer(&store, &locks, &holders, &groups, &revisions).await;

        let held = |pass: &[HeldScope]| -> Vec<String> {
            pass.iter()
                .map(|held| {
                    let head = held.head();
                    let seq = head.seq().get();
                    format!("{} at seq {seq} inserted {}", head.key(), held.inserted())
                })
                .collect()
        };
        let holders: Vec<String> = in_postgres
            .holders
            .iter()
            .map(|holder| {
                let type_name = registry.type_decl_by_id(holder.key().type_id()).name();
                let id = holder.key().id().canonical().as_str();
                format!("{type_name} {id} in {}", holder.scope())
            })
            .collect();
        let greatest: Vec<String> = in_postgres
            .greatest
            .iter()
            .map(|(group, serial)| {
                format!("{} {} {}", group.scope(), group.next().as_str(), serial.get())
            })
            .collect();
        let revisions: Vec<String> = in_postgres
            .revisions
            .iter()
            .map(|revision| {
                let field = card.field_by_id(revision.key().field().field()).unwrap().name();
                format!("{field} {} {}", revision.key().rev().get(), revision.text())
            })
            .collect();

        assert_eq!(in_postgres, in_memory);
        assert_eq!(
            held(&in_postgres.first_pass),
            [
                "acct:Jane Doe/probe at seq 1 inserted false",
                "acct:Jim Doe/probe at seq 0 inserted true",
                "acct:John Doe/probe at seq 1 inserted false",
            ]
        );
        assert_eq!(
            held(&in_postgres.second_pass),
            [
                "acct:Jane Doe/probe at seq 1 inserted false",
                "acct:Jim Doe/probe at seq 0 inserted false",
                "acct:John Doe/probe at seq 1 inserted false",
            ]
        );
        assert_eq!(
            holders,
            [
                r#"lap "lap00001" in acct:John Doe/probe"#,
                r#"lap "lap00007" in acct:Jane Doe/probe"#,
                r#"run "run00001" in acct:John Doe/probe"#,
            ]
        );
        assert_eq!(
            greatest,
            [
                r#"acct:Jane Doe/probe {"runId":"run00001"} 7"#,
                r#"acct:John Doe/probe {"runId":"run00001"} 4"#,
                r#"acct:John Doe/probe {"runId":"run00002"} 2"#,
            ]
        );
        assert_eq!(revisions, ["body 1 Original body", "title 2 Bigger task"]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_commits_prunes_keep_each_fields_latest_revisions_as_the_memory_store_does() {
    with_store("parity_prunes", async |store, _pool| {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let john = probe_scope("John Doe");
        let text_field = |id: &str, field: &str| {
            let id = RecordId::new(&Json::String(id.into())).unwrap();
            let row = RowAddress::new(john.key().clone(), RecordKey::new(card.id(), id));
            TextField::new(row, card.field(field).unwrap().id())
        };
        let title = text_field("card0001", "title");
        let body = text_field("card0001", "body");
        let other_title = text_field("card0002", "title");
        let key =
            |field: &TextField, rev: u64| RevisionKey::new(field.clone(), Seq::new(rev).unwrap());
        let revision = |field: &TextField, rev: u64| {
            let archived_at = EpochMs::new(1000 * rev).unwrap();
            Revision::new(key(field, rev), &format!("Text {rev}"), Object::default(), archived_at)
        };
        let every_key: Vec<RevisionKey> = (1..=5)
            .flat_map(|rev| [key(&title, rev), key(&body, rev), key(&other_title, rev)])
            .collect();

        let batches = || {
            let mut kept = Batch::new();
            kept.put_scope(john.clone());
            for rev in 1..=4 {
                kept.keep_revision(revision(&title, rev));
                kept.keep_revision(revision(&body, rev));
            }

            let mut pruned_with_writes = Batch::new();
            pruned_with_writes.keep_revision(revision(&title, 5));
            pruned_with_writes.drop_revision(key(&title, 4));
            pruned_with_writes.keep_revision(revision(&other_title, 1));
            pruned_with_writes.keep_revision(revision(&other_title, 2));
            pruned_with_writes.prune_revisions(RevisionPrune::Latest(BTreeMap::from([
                (title.clone(), 2),
                (body.clone(), 3),
                (other_title.clone(), 1),
            ])));

            let mut pruned_alone = Batch::new();
            pruned_alone.prune_revisions(RevisionPrune::Latest(BTreeMap::from([
                (title.clone(), 1),
                (body.clone(), 9),
            ])));

            let mut forgotten_with_writes = Batch::new();
            forgotten_with_writes.keep_revision(revision(&title, 4));
            forgotten_with_writes.keep_revision(revision(&title, 5));
            forgotten_with_writes.keep_revision(revision(&body, 5));
            forgotten_with_writes.drop_revision(key(&title, 3));
            forgotten_with_writes.forget_text(title.clone());
            forgotten_with_writes.prune_revisions(RevisionPrune::Latest(BTreeMap::from([
                (title.clone(), 1),
                (body.clone(), 2),
            ])));

            vec![kept, pruned_with_writes, pruned_alone, forgotten_with_writes]
        };
        let memory = MemoryStore::new(Arc::clone(store.registry()), Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ())).unwrap();
        let kept_by_memory = kept_after_each(&memory, batches(), &every_key).await;
        let kept_by_postgres = kept_after_each(&store, batches(), &every_key).await;

        let kept: Vec<String> = kept_by_postgres
            .iter()
            .map(|revisions| {
                let revisions: Vec<String> = revisions
                    .iter()
                    .map(|revision| {
                        let row = revision.key().field().row().key().id().canonical().as_str();
                        let field = card.field_by_id(revision.key().field().field()).unwrap();
                        format!("{row} {} {}", field.name(), revision.key().rev().get())
                    })
                    .collect();
                revisions.join(", ")
            })
            .collect();
        assert_eq!(kept_by_postgres, kept_by_memory);
        assert_eq!(
            kept,
            [
                r#""card0001" body 1, "card0001" body 2, "card0001" body 3, "card0001" body 4, "card0001" title 1, "card0001" title 2, "card0001" title 3, "card0001" title 4"#,
                r#""card0001" body 2, "card0001" body 3, "card0001" body 4, "card0001" title 3, "card0001" title 5, "card0002" title 2"#,
                r#""card0001" body 2, "card0001" body 3, "card0001" body 4, "card0001" title 5, "card0002" title 2"#,
                r#""card0001" body 4, "card0001" body 5, "card0002" title 2"#,
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn row_serials_follow_the_memory_store_through_four_hundred_random_commits() {
    let registry = serial_registry();
    with_registry_store("parity_random", Arc::clone(&registry), async |store, pool| {
        let memory = MemoryStore::new(Arc::clone(store.registry()), Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ())).unwrap();
        let john = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let jane = probe_scope("Jane Doe").with_seq(Seq::new(1).unwrap());
        let heads = [&john, &jane];
        let types = ["lap", "leg"];
        let runs = [
            ("", "{}"),
            (r#", "runId": ["run00001", "1200:0:r_aaaaaaaaaaaa"]"#, r#"{"runId":"run00001"}"#),
            (r#", "runId": ["run00002", "1200:0:r_aaaaaaaaaaaa"]"#, r#"{"runId":"run00002"}"#),
        ];
        let labels = [
            ("", "{}"),
            (r#", "label": [null, "1200:0:r_aaaaaaaaaaaa"]"#, r#"{"label":null}"#),
            (r#", "label": ["a", "1200:0:r_aaaaaaaaaaaa"]"#, r#"{"label":"a"}"#),
            (r#", "label": ["b", "1200:0:r_aaaaaaaaaaaa"]"#, r#"{"label":"b"}"#),
        ];
        let nexts: Vec<&str> = runs.iter().chain(&labels).map(|(_, next)| *next).collect();
        let row = |t: &str, id: &str, life: &str, registers: &str, serials: &str| {
            let row = format!(
                r#"{{"t": "{t}", "id": "{id}", "life": ["{life}", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"]{registers}}}{serials}, "seq": 1, "rc": 1200, "ru": 1300}}"#
            );
            Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()).unwrap()
        };

        let mut groups = Vec::new();
        for head in heads {
            for t in types {
                for (run, _) in runs {
                    for (label, _) in labels {
                        let peer = row(t, "id000000", "alive", &format!("{run}{label}"), "");
                        for field in ["no", "slot"] {
                            let field = peer.type_decl().field(field).unwrap();
                            groups.push(SerialGroup::new(head.key().clone(), peer.record(), field));
                        }
                    }
                }
            }
        }
        let repeated: Vec<SerialGroup> = groups.iter().take(5).cloned().collect();
        groups.extend(repeated);

        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = |bound: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % bound
        };

        let mut held = BTreeMap::new();
        let mut mismatches = Vec::new();
        let mut entries_compared = 0;
        let mut serials_compared = 0;
        for step in 0..400 {
            let mut written = Vec::new();
            for _ in 0..=next(6) {
                let head = heads[usize::try_from(next(2)).unwrap()];
                let t = types[usize::try_from(next(2)).unwrap()];
                let id = format!("id{:06}", next(4));
                let (run, run_next) = runs[usize::try_from(next(3)).unwrap()];
                let (label, label_next) = labels[usize::try_from(next(4)).unwrap()];
                let no = match next(2) {
                    0 => None,
                    _ => Some(("no", 1 + next(20), run_next)),
                };
                let slot = match next(2) {
                    0 => None,
                    _ => Some(("slot", 1 + next(20), label_next)),
                };
                let numbered: Vec<(&str, u64, &str)> = no.into_iter().chain(slot).collect();
                let set: Vec<String> = numbered
                    .iter()
                    .map(|(field, serial, _)| format!(r#""{field}": {serial}"#))
                    .collect();
                let serials = match set.is_empty() {
                    true => String::new(),
                    false => format!(r#", "v": {{{}}}"#, set.join(", ")),
                };
                let registers = format!("{run}{label}");
                let scope = head.key().clone();

                let address = format!("{scope} {t} \"{id}\"");
                let write = match next(5) {
                    0 => {
                        held.insert(address, Vec::new());
                        RowWrite::new(scope, &row(t, &id, "dead", &registers, &serials))
                    }
                    1 => {
                        held.insert(address, Vec::new());
                        let dead = row(t, &id, "dead", &registers, &serials);
                        RowWrite::spent(
                            scope,
                            Arc::clone(dead.type_decl()),
                            dead.id().clone(),
                            Seq::new(1).unwrap(),
                            dead.page_form().canonical().clone(),
                        )
                    }
                    _ => {
                        let entries = numbered
                            .iter()
                            .map(|(field, serial, next)| {
                                format!("{address} {field} {serial} of {next}")
                            })
                            .collect();
                        held.insert(address, entries);
                        RowWrite::new(scope, &row(t, &id, "alive", &registers, &serials))
                    }
                };
                written.push(write);
            }

            let batch = || {
                let mut batch = Batch::new();
                batch.put_scope(john.clone());
                batch.put_scope(jane.clone());
                for write in &written {
                    batch.put_row(write.clone());
                }
                batch
            };
            memory.maintain().await.unwrap().commit(batch()).await.unwrap();
            store.maintain().await.unwrap().commit(batch()).await.unwrap();

            let mut write = memory.maintain().await.unwrap();
            let by_memory = write.rows().find_max_serials(&groups).await.unwrap();
            let mut write = store.maintain().await.unwrap();
            let greatest = write.rows().find_max_serials(&groups).await.unwrap();
            if greatest != by_memory {
                let mismatch = format!("step {step}: {greatest:?}, by memory {by_memory:?}");
                mismatches.push(mismatch);
            }
            serials_compared += greatest.len();

            let mut expected: Vec<String> = held.values().flatten().cloned().collect();
            expected.sort();
            let mut entries = row_serials_table(&pool, &nexts).await;
            entries.sort();
            if entries != expected {
                let mismatch = format!("step {step}: entries {entries:?}, written {expected:?}");
                mismatches.push(mismatch);
            }
            entries_compared += entries.len();
        }

        let compared = format!("{entries_compared} entries, {serials_compared} greatest serials");
        assert_eq!(mismatches, Vec::<String>::new());
        assert_eq!(compared, "4052 entries, 3487 greatest serials");
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn hello_reads_follow_the_memory_store_as_rows_are_written_killed_spent_and_revived() {
    let registry = serial_registry();
    with_registry_store("parity_hello", Arc::clone(&registry), async |store, _pool| {
        let type_id = |name: &str| registry.type_id(name).unwrap();
        let type_decl = |name: &str| registry.type_decl(name).unwrap().as_ref();
        let card = registry.type_decl("card").unwrap();
        let tree_id = TreeId::new("b_00000001").unwrap();
        let john = probe_scope("John Doe");
        let tree = ScopeHead::tree(
            tree_id.clone(),
            AccountId::new("John Doe").unwrap(),
            john.key().clone(),
            type_id("board"),
        )
        .unwrap();
        let overlay = ScopeHead::overlay(AccountId::new("Jane Doe").unwrap(), tree_id);
        let spent_card = r#"{"born":"1200:0:r_aaaaaaaaaaaa","id":"card0002","life":["dead","2050:0:r_aaaaaaaaaaaa"],"seq":2,"t":"card"}"#;

        let batches = || {
            let mut written = Batch::new();
            written.put_scope(john.clone());
            written.put_scope(tree.clone());
            written.put_scope(overlay.clone());
            for (scope, row) in [
                (&john, r#"{"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "seq": 1, "rc": 1000, "ru": 1000}"#),
                (&john, r#"{"t": "card", "id": "card0001", "life": ["alive", "1100:0:r_aaaaaaaaaaaa"], "born": "1100:0:r_aaaaaaaaaaaa",
                    "f": {"title": ["Big task", "1100:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1100, "ru": 1100}"#),
                (&john, r#"{"t": "card", "id": "card0002", "life": ["alive", "1200:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {"title": ["Small task", "1200:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1200, "ru": 1200}"#),
                (&john, r#"{"t": "lap", "id": "lap00001", "life": ["alive", "1300:0:r_aaaaaaaaaaaa"], "born": "1300:0:r_aaaaaaaaaaaa",
                    "f": {"at": [1300, "1300:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1300, "ru": 1300}"#),
                (&tree, r#"{"t": "meta", "id": "meta", "f": {"title": ["Plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#),
                (&tree, r#"{"t": "tag", "id": "ash", "life": ["alive", "1400:0:r_aaaaaaaaaaaa"], "born": "1400:0:r_aaaaaaaaaaaa",
                    "f": {"label": ["Ash", "1400:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1400, "ru": 1400}"#),
                (&overlay, r#"{"t": "mark", "id": "oak", "x": {"memo": {"merged": false, "rev": 1, "text": "  \n"}},
                    "seq": 1, "rc": 1500, "ru": 1500}"#),
                (&overlay, r#"{"t": "mark", "id": "elm", "f": {"done": [true, "1600:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1600, "ru": 1600}"#),
            ] {
                written.put_row(row_write(&registry, scope.key(), row));
            }

            let mut killed = Batch::new();
            for (scope, row) in [
                (&john, r#"{"t": "board", "id": "b_00000001", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "seq": 2, "rc": 1000, "ru": 2000}"#),
                (&john, r#"{"t": "lap", "id": "lap00001", "life": ["dead", "2100:0:r_aaaaaaaaaaaa"], "born": "1300:0:r_aaaaaaaaaaaa",
                    "f": {"at": [1300, "1300:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1300, "ru": 2100}"#),
                (&tree, r#"{"t": "tag", "id": "ash", "life": ["dead", "2200:0:r_aaaaaaaaaaaa"], "born": "1400:0:r_aaaaaaaaaaaa",
                    "f": {"label": ["Ash", "1400:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1400, "ru": 2200}"#),
                (&overlay, r#"{"t": "mark", "id": "oak", "x": {"memo": {"merged": false, "rev": 2, "text": "Big task"}},
                    "seq": 2, "rc": 1500, "ru": 2300}"#),
                (&overlay, r#"{"t": "mark", "id": "elm", "f": {"done": [null, "2400:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1600, "ru": 2400}"#),
            ] {
                killed.put_row(row_write(&registry, scope.key(), row));
            }
            killed.put_row(RowWrite::spent(
                john.key().clone(),
                Arc::clone(card),
                RecordId::new(&Json::String("card0002".into())).unwrap(),
                Seq::new(2).unwrap(),
                Canonical::new(&Json::parse(spent_card.as_bytes()).unwrap()),
            ));

            let mut revived = Batch::new();
            for (scope, row) in [
                (&john, r#"{"t": "lap", "id": "lap00001", "life": ["alive", "3000:0:r_aaaaaaaaaaaa"], "born": "1300:0:r_aaaaaaaaaaaa",
                    "f": {"at": [1300, "1300:0:r_aaaaaaaaaaaa"]}, "seq": 3, "rc": 1300, "ru": 3000}"#),
                (&john, r#"{"t": "card", "id": "card0003", "life": ["alive", "3200:0:r_aaaaaaaaaaaa"], "born": "3200:0:r_aaaaaaaaaaaa",
                    "f": {"title": ["New task", "3200:0:r_aaaaaaaaaaaa"]}, "seq": 3, "rc": 3200, "ru": 3200}"#),
                (&tree, r#"{"t": "tag", "id": "ash", "life": ["alive", "3100:0:r_aaaaaaaaaaaa"], "born": "1400:0:r_aaaaaaaaaaaa",
                    "f": {"label": ["Ash", "1400:0:r_aaaaaaaaaaaa"]}, "seq": 3, "rc": 1400, "ru": 3100}"#),
            ] {
                revived.put_row(row_write(&registry, scope.key(), row));
            }

            vec![written, killed, revived]
        };
        let asked = [
            (john.key().clone(), vec![type_decl("board"), type_decl("card"), type_decl("lap")]),
            (john.key().clone(), vec![type_decl("board")]),
            (john.key().clone(), vec![type_decl("run")]),
            (john.key().clone(), vec![]),
            (tree.key().clone(), vec![type_decl("meta"), type_decl("tag")]),
            (overlay.key().clone(), vec![type_decl("mark")]),
        ];

        let memory = MemoryStore::new(Arc::clone(store.registry()), Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ())).unwrap();
        let in_memory = hello_reads_after_each(&memory, batches(), &asked).await;
        let in_postgres = hello_reads_after_each(&store, batches(), &asked).await;

        assert_eq!(in_postgres, in_memory);
        assert_eq!(
            in_postgres,
            [
                [
                    "acct:John Doe/probe: holds true, boots 4",
                    "acct:John Doe/probe board: 1 visible, last Some(1000)",
                    "acct:John Doe/probe card: 2 visible, last Some(1200)",
                    "acct:John Doe/probe lap: 1 visible, last Some(1300)",
                    "acct:John Doe/probe: holds true, boots 4",
                    "acct:John Doe/probe board: 1 visible, last Some(1000)",
                    "acct:John Doe/probe: holds false, boots 4",
                    "acct:John Doe/probe run: 0 visible, last None",
                    "acct:John Doe/probe: holds false, boots 4",
                    "tree:b_00000001: holds true, boots 2",
                    "tree:b_00000001 meta: 1 visible, last Some(1000)",
                    "tree:b_00000001 tag: 1 visible, last Some(1400)",
                    "acct:Jane Doe/overlay/b_00000001: holds true, boots 2",
                    "acct:Jane Doe/overlay/b_00000001 mark: 1 visible, last Some(1600)",
                ],
                [
                    "acct:John Doe/probe: holds true, boots 1",
                    "acct:John Doe/probe board: 0 visible, last None",
                    "acct:John Doe/probe card: 1 visible, last Some(1100)",
                    "acct:John Doe/probe lap: 0 visible, last None",
                    "acct:John Doe/probe: holds false, boots 1",
                    "acct:John Doe/probe board: 0 visible, last None",
                    "acct:John Doe/probe: holds false, boots 1",
                    "acct:John Doe/probe run: 0 visible, last None",
                    "acct:John Doe/probe: holds false, boots 1",
                    "tree:b_00000001: holds true, boots 2",
                    "tree:b_00000001 meta: 1 visible, last Some(1000)",
                    "tree:b_00000001 tag: 0 visible, last None",
                    "acct:Jane Doe/overlay/b_00000001: holds true, boots 2",
                    "acct:Jane Doe/overlay/b_00000001 mark: 1 visible, last Some(2300)",
                ],
                [
                    "acct:John Doe/probe: holds true, boots 3",
                    "acct:John Doe/probe board: 0 visible, last None",
                    "acct:John Doe/probe card: 2 visible, last Some(3200)",
                    "acct:John Doe/probe lap: 1 visible, last Some(3000)",
                    "acct:John Doe/probe: holds false, boots 3",
                    "acct:John Doe/probe board: 0 visible, last None",
                    "acct:John Doe/probe: holds false, boots 3",
                    "acct:John Doe/probe run: 0 visible, last None",
                    "acct:John Doe/probe: holds false, boots 3",
                    "tree:b_00000001: holds true, boots 2",
                    "tree:b_00000001 meta: 1 visible, last Some(1000)",
                    "tree:b_00000001 tag: 1 visible, last Some(3100)",
                    "acct:Jane Doe/overlay/b_00000001: holds true, boots 2",
                    "acct:Jane Doe/overlay/b_00000001 mark: 1 visible, last Some(2300)",
                ],
            ]
        );
    })
    .await;
}

// Progress is visible while holding any register or text, even one only another release declares; a serial is neither.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_row_that_holds_an_undeclared_field_alone_is_counted_by_both_stores() {
    let document = include_bytes!("../../../../../api-contract/roadmap/sync/roadmap.registry.json");
    let registry = Arc::new(Registry::load(&Json::parse(document).unwrap()).unwrap());
    with_registry_store("parity_undeclared", Arc::clone(&registry), async |store, _pool| {
        let jane = AccountId::new("Jane Doe").unwrap();
        let overlay = ScopeHead::overlay(jane, TreeId::new("t_0000000000000001").unwrap());
        let overlay = overlay.with_seq(Seq::new(4).unwrap());
        let progress = registry.type_decl("progress").unwrap().as_ref();
        let rows = [
            r#"{"t": "progress", "id": "n_1", "f": {"mark": ["done", "1100:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1100, "ru": 1100}"#,
            r#"{"t": "progress", "id": "n_2", "f": {"seen": [null, "1200:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1200, "ru": 1200}"#,
            r#"{"t": "progress", "id": "n_3", "x": {"seen": {"text": "", "rev": 3, "merged": false}}, "seq": 3, "rc": 1300, "ru": 1300}"#,
            r#"{"t": "progress", "id": "n_4", "v": {"seen": 7}, "seq": 4, "rc": 1400, "ru": 1400}"#,
        ];
        let batches = || {
            let mut batch = Batch::new();
            batch.put_scope(overlay.clone());
            for row in rows {
                batch.put_row(row_write(&registry, overlay.key(), row));
            }
            vec![batch]
        };
        let asked = [(overlay.key().clone(), vec![progress])];

        let memory = MemoryStore::new(Arc::clone(store.registry()), Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ())).unwrap();
        let in_memory = hello_reads_after_each(&memory, batches(), &asked).await;
        let in_postgres = hello_reads_after_each(&store, batches(), &asked).await;

        assert_eq!(in_postgres, in_memory);
        assert_eq!(
            in_postgres,
            [[
                "acct:Jane Doe/overlay/t_0000000000000001: holds true, boots 4",
                "acct:Jane Doe/overlay/t_0000000000000001 progress: 3 visible, last Some(1300)",
            ]]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_group_whose_next_value_is_long_is_stored_and_found_as_the_memory_store_does() {
    let registry = serial_registry();
    with_registry_store("parity_long_group", Arc::clone(&registry), async |store, _pool| {
        let memory = MemoryStore::new(Arc::clone(store.registry()), Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ())).unwrap();
        let john = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());

        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        let label: String = (0..3000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                char::from(b'a' + u8::try_from(state % 26).unwrap())
            })
            .collect();
        let lap = format!(
            r#"{{"t": "lap", "id": "lap00001", "life": ["alive", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "label": ["{label}", "1200:0:r_aaaaaaaaaaaa"]}},
                "v": {{"slot": 7}}, "seq": 1, "rc": 1200, "ru": 1300}}"#
        );
        let lap = Row::decode(&registry, &Json::parse(lap.as_bytes()).unwrap()).unwrap();
        let slot = lap.type_decl().field("slot").unwrap();
        let group = SerialGroup::new(john.key().clone(), lap.record(), slot);

        let batch = || {
            let mut batch = Batch::new();
            batch.put_scope(john.clone());
            batch.put_row(RowWrite::new(john.key().clone(), &lap));
            batch
        };
        memory.maintain().await.unwrap().commit(batch()).await.unwrap();
        store.maintain().await.unwrap().commit(batch()).await.unwrap();

        let mut write = memory.maintain().await.unwrap();
        let in_memory = write.rows().find_max_serials(slice::from_ref(&group)).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let in_postgres = write.rows().find_max_serials(slice::from_ref(&group)).await.unwrap();

        let greatest: Vec<u64> = in_postgres.values().map(|serial| serial.get()).collect();
        assert_eq!(group.next().as_str().len(), 3012);
        assert_eq!(in_postgres, in_memory);
        assert_eq!(greatest, [7]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn prunes_and_finds_keep_apart_the_scopes_holding_one_card() {
    with_store("parity_scopes_apart", async |store, _pool| {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let john = probe_scope("John Doe");
        let jane = probe_scope("Jane Doe");
        let title = |scope: &ScopeHead| {
            let id = RecordId::new(&Json::String("card0001".into())).unwrap();
            let row = RowAddress::new(scope.key().clone(), RecordKey::new(card.id(), id));
            TextField::new(row, card.field("title").unwrap().id())
        };
        let johns = title(&john);
        let janes = title(&jane);
        let key =
            |field: &TextField, rev: u64| RevisionKey::new(field.clone(), Seq::new(rev).unwrap());
        let revision = |field: &TextField, rev: u64| {
            let archived_at = EpochMs::new(1000 * rev).unwrap();
            Revision::new(
                key(field, rev),
                &format!("Text {rev}"),
                Object::default(),
                archived_at,
            )
        };
        let every_key: Vec<RevisionKey> =
            (1..=6).flat_map(|rev| [key(&johns, rev), key(&janes, rev)]).collect();

        let batches = || {
            let mut kept = Batch::new();
            kept.put_scope(john.clone());
            kept.put_scope(jane.clone());
            for rev in 1..=4 {
                kept.keep_revision(revision(&johns, rev));
                kept.keep_revision(revision(&janes, rev));
            }

            let mut johns_pruned = Batch::new();
            johns_pruned.keep_revision(revision(&johns, 5));
            johns_pruned.drop_revision(key(&janes, 4));
            johns_pruned
                .prune_revisions(RevisionPrune::Latest(BTreeMap::from([(johns.clone(), 2)])));

            let mut both_pruned = Batch::new();
            both_pruned.keep_revision(revision(&janes, 6));
            both_pruned.prune_revisions(RevisionPrune::Latest(BTreeMap::from([
                (johns.clone(), 1),
                (janes.clone(), 3),
            ])));

            vec![kept, johns_pruned, both_pruned]
        };
        let memory = MemoryStore::new(
            Arc::clone(store.registry()),
            Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ()),
        )
        .unwrap();
        let kept_by_memory = kept_after_each(&memory, batches(), &every_key).await;
        let kept_by_postgres = kept_after_each(&store, batches(), &every_key).await;

        let kept: Vec<String> = kept_by_postgres
            .iter()
            .map(|revisions| {
                let revisions: Vec<String> = revisions
                    .iter()
                    .map(|revision| {
                        let owner = match revision.key().field().row().scope() == john.key() {
                            true => "John",
                            false => "Jane",
                        };
                        format!("{owner} {}", revision.key().rev().get())
                    })
                    .collect();
                revisions.join(", ")
            })
            .collect();
        assert_eq!(kept_by_postgres, kept_by_memory);
        assert_eq!(
            kept,
            [
                "Jane 1, Jane 2, Jane 3, Jane 4, John 1, John 2, John 3, John 4",
                "Jane 1, Jane 2, Jane 3, John 4, John 5",
                "Jane 2, Jane 3, Jane 6, John 5",
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn children_alive_rows_and_governed_overlays_follow_memory_as_children_move_die_and_are_spent()
 {
    let registry = serial_registry();
    with_registry_store("parity_related", Arc::clone(&registry), async |store, _pool| {
        let type_id = |name: &str| registry.type_id(name).unwrap();
        let id = |id: &str| RecordId::new(&Json::String(id.into())).unwrap();
        let account = |name: &str| AccountId::new(name).unwrap();
        let john = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let jane = probe_scope("Jane Doe").with_seq(Seq::new(1).unwrap());
        let first_tree = TreeId::new("b_00000001").unwrap();
        let second_tree = TreeId::new("b_00000002").unwrap();
        let tree = ScopeHead::tree(
            first_tree.clone(),
            account("John Doe"),
            john.key().clone(),
            type_id("board"),
        )
        .unwrap();
        let overlay = |reader: &str, tree: &TreeId| ScopeHead::overlay(account(reader), tree.clone());

        let child = |scope: &ScopeHead, child_type: &str, id: &str, run: &str, life: &str| {
            let row = format!(
                r#"{{"t": "{child_type}", "id": "{id}", "life": ["{life}", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["{run}", "1200:0:r_aaaaaaaaaaaa"]}},
                    "seq": 1, "rc": 1200, "ru": 1300}}"#
            );
            row_write(&registry, scope.key(), &row)
        };
        let first_run = r#"{"t": "run", "id": "run00001", "life": ["alive", "1100:0:srv"], "born": "1100:0:srv",
            "f": {"startedAt": [1100, "1100:0:srv"]}, "seq": 1, "rc": 1100, "ru": 1100}"#;
        let spent_leg = r#"{"born":"1200:0:r_aaaaaaaaaaaa","id":"leg00001","life":["dead","1300:0:r_aaaaaaaaaaaa"],"seq":1,"t":"leg"}"#;

        let batches = || {
            let mut written = Batch::new();
            written.put_scope(john.clone());
            written.put_scope(jane.clone());
            written.put_scope(tree.clone());
            written.put_scope(overlay("Jane Doe", &first_tree));
            written.put_scope(overlay("Kate Roe", &first_tree));
            written.put_scope(overlay("John Doe", &second_tree));
            written.put_row(row_write(&registry, john.key(), first_run));
            written.put_row(child(&john, "lap", "lap00001", "run00001", "alive"));
            written.put_row(child(&john, "lap", "lap00002", "run00001", "alive"));
            written.put_row(child(&john, "lap", "lap00003", "run00002", "alive"));
            written.put_row(child(&john, "leg", "leg00001", "run00001", "alive"));
            written.put_row(child(&jane, "lap", "lap00004", "run00001", "alive"));

            let mut moved = Batch::new();
            let dead_at = EpochMs::new(5_000).unwrap();
            moved.put_scope(overlay("Kate Roe", &first_tree).killed(dead_at));
            moved.put_scope(overlay("Lee Roe", &first_tree));
            moved.put_row(child(&john, "lap", "lap00002", "run00002", "alive"));
            moved.put_row(child(&john, "lap", "lap00001", "run00001", "dead"));
            moved.put_row(RowWrite::spent(
                john.key().clone(),
                Arc::clone(registry.type_decl("leg").unwrap()),
                id("leg00001"),
                Seq::new(1).unwrap(),
                Canonical::new(&Json::parse(spent_leg.as_bytes()).unwrap()),
            ));

            vec![written, moved]
        };
        let address = |scope: &ScopeHead, type_name: &str, record: &str| {
            RowAddress::new(scope.key().clone(), RecordKey::new(type_id(type_name), id(record)))
        };
        let runs = vec![
            address(&john, "run", "run00002"),
            address(&john, "lap", "run00001"),
            address(&jane, "run", "run00001"),
            address(&john, "run", "run00001"),
            address(&john, "run", "run00002"),
        ];
        let asked = [
            (runs, type_id("lap")),
            (vec![address(&john, "run", "run00001")], type_id("leg")),
        ];
        let trees = ["b_00000001", "b_00000002", "b_00000003"];
        let trees = trees.map(|tree| writable(&probe_tree("John Doe", tree)));
        let scopes = [john.key().clone(), jane.key().clone(), tree.key().clone()];

        let memory = MemoryStore::new(Arc::clone(store.registry()), Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ())).unwrap();
        let in_memory = related_after_each(&memory, batches(), &asked, &scopes, &trees).await;
        let in_postgres = related_after_each(&store, batches(), &asked, &scopes, &trees).await;

        let described: Vec<Vec<String>> = in_postgres
            .iter()
            .map(|related| {
                let mut lines: Vec<String> = related
                    .children
                    .iter()
                    .chain(&related.alive)
                    .map(|found| {
                        let readers = [&jane, &john].map(|scope| Reader::new(Some(scope.owner())));
                        let rows: Vec<String> = readers
                            .iter()
                            .flat_map(|reader| found.clone().read_by(*reader))
                            .map(|row| {
                                let state = match row.state() {
                                    RowState::Present { .. } => "present",
                                    RowState::Dead { .. } => "dead",
                                    RowState::Spent => "spent",
                                };
                                let id = row.address().key().id().canonical().as_str();
                                format!("{} {id} {state}", row.address().scope())
                            })
                            .collect();
                        rows.join(", ")
                    })
                    .collect();
                let governed: Vec<&str> =
                    related.governed.iter().map(|head| head.key().as_str()).collect();
                lines.push(governed.join(", "));
                lines
            })
            .collect();
        assert_eq!(in_postgres, in_memory);
        assert_eq!(
            described,
            [
                [
                    r#"acct:Jane Doe/probe "lap00004" present, acct:John Doe/probe "lap00001" present, acct:John Doe/probe "lap00002" present, acct:John Doe/probe "lap00003" present"#,
                    r#"acct:John Doe/probe "leg00001" present"#,
                    r#"acct:John Doe/probe "lap00001" present, acct:John Doe/probe "lap00002" present, acct:John Doe/probe "lap00003" present, acct:John Doe/probe "leg00001" present, acct:John Doe/probe "run00001" present"#,
                    r#"acct:Jane Doe/probe "lap00004" present"#,
                    "",
                    "acct:Jane Doe/overlay/b_00000001, acct:John Doe/overlay/b_00000002, acct:Kate Roe/overlay/b_00000001",
                ],
                [
                    r#"acct:Jane Doe/probe "lap00004" present, acct:John Doe/probe "lap00001" dead, acct:John Doe/probe "lap00002" present, acct:John Doe/probe "lap00003" present"#,
                    "",
                    r#"acct:John Doe/probe "lap00002" present, acct:John Doe/probe "lap00003" present, acct:John Doe/probe "run00001" present"#,
                    r#"acct:Jane Doe/probe "lap00004" present"#,
                    "",
                    "acct:Jane Doe/overlay/b_00000001, acct:John Doe/overlay/b_00000002, acct:Kate Roe/overlay/b_00000001, acct:Lee Roe/overlay/b_00000001",
                ],
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn rows_read_without_a_lock_come_with_the_head_of_every_scope_asked_and_none_of_an_absent_one()
 {
    with_store("parity_heads", async |store, _pool| {
        let registry = Arc::clone(store.registry());
        let dead_at = EpochMs::new(5_000).unwrap();
        let john = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let open_tree = probe_tree("John Doe", "b_00000001").with_open(true);
        let dead_tree = probe_tree("John Doe", "b_00000002").killed(dead_at);
        let absent_tree = probe_tree("John Doe", "b_00000003");
        let big_task = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;

        let batch = || {
            let mut batch = Batch::new();
            batch.put_scope(john.clone());
            batch.put_scope(open_tree.clone());
            batch.put_scope(dead_tree.clone());
            batch.put_row(row_write(&registry, john.key(), big_task));
            batch
        };
        let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
        let memory = MemoryStore::new(Arc::clone(&registry), tables).unwrap();
        memory.maintain().await.unwrap().commit(batch()).await.unwrap();
        store.maintain().await.unwrap().commit(batch()).await.unwrap();

        let scopes = [&john, &open_tree, &dead_tree, &absent_tree].map(ScopeHead::key);
        let asked = scopes.map(|scope| {
            let id = RecordId::new(&Json::String("card0001".into())).unwrap();
            RowAddress::new(scope.clone(), RecordKey::new(registry.type_id("card").unwrap(), id))
        });
        let lap = registry.type_id("lap").unwrap();
        let in_postgres = found_in_each(&store, &asked, lap, scopes).await;
        let in_memory = found_in_each(&memory, &asked, lap, scopes).await;

        let big_task = row_write(&registry, john.key(), big_task).stored_row().clone();
        let heads = vec![john.clone(), open_tree.clone(), dead_tree.clone()];
        let asked_in = BTreeSet::from(scopes);
        let under = |head: &ScopeHead, found: Vec<ScopeHead>, rows: Vec<StoredRow>| {
            FoundRows::new(&BTreeSet::from([head.key()]), found, rows)
        };
        assert_eq!(in_memory, in_postgres);
        assert_eq!(
            in_postgres,
            [
                FoundRows::new(&asked_in, heads.clone(), vec![big_task.clone()]),
                FoundRows::new(&asked_in, heads, Vec::new()),
                under(&john, vec![john.clone()], vec![big_task]),
                under(&open_tree, vec![open_tree.clone()], Vec::new()),
                under(&dead_tree, vec![dead_tree.clone()], Vec::new()),
                under(&absent_tree, Vec::new(), Vec::new()),
            ]
        );
    })
    .await;
}

// John's open and closed overlays of his trees and his of Jane's, and hers of his: only his open own overlay answers.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_owners_overlay_rows_are_those_of_his_open_overlays_of_his_own_trees_in_either_store() {
    with_store("parity_own_overlays", async |store, _pool| {
        let registry = Arc::clone(store.registry());
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let overlay = |owner: &AccountId, tree: &str| {
            ScopeHead::overlay(owner.clone(), TreeId::new(tree).unwrap())
        };
        let johns_first = overlay(&john, "b_00000001");
        let johns_closed = overlay(&john, "b_00000002").killed(EpochMs::new(5_000).unwrap());
        let johns_of_janes = overlay(&john, "b_00000003");
        let janes_of_johns = overlay(&jane, "b_00000001");
        let mark = |overlay: &ScopeHead, tag: &str| {
            let mark = format!(
                r#"{{"t": "mark", "id": "{tag}", "f": {{"opens": ["b_00000001", "1000:0:r_aaaaaaaaaaaa"]}}, "seq": 1,
                    "rc": 1000, "ru": 1000}}"#
            );
            row_write(&registry, overlay.key(), &mark)
        };

        let batch = || {
            let mut batch = Batch::new();
            batch.put_scope(probe_tree("John Doe", "b_00000001"));
            batch.put_scope(probe_tree("John Doe", "b_00000002"));
            batch.put_scope(probe_tree("Jane Doe", "b_00000003"));
            for (overlay, tag) in [
                (&johns_first, "oak"),
                (&johns_closed, "elm"),
                (&johns_of_janes, "ash"),
                (&janes_of_johns, "fir"),
            ] {
                batch.put_scope(overlay.clone());
                batch.put_row(mark(overlay, tag));
            }
            batch
        };
        let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
        let memory = MemoryStore::new(Arc::clone(&registry), tables).unwrap();
        memory.maintain().await.unwrap().commit(batch()).await.unwrap();
        store.maintain().await.unwrap().commit(batch()).await.unwrap();

        let mark_type = registry.type_id("mark").unwrap();
        let in_postgres =
            store.maintain().await.unwrap().rows().find_in_overlays(&john, mark_type).await.unwrap();
        let in_memory =
            memory.maintain().await.unwrap().rows().find_in_overlays(&john, mark_type).await.unwrap();

        let oak = mark(&johns_first, "oak").stored_row().clone();
        let asked = BTreeSet::from([johns_first.key()]);
        assert_eq!(in_memory, in_postgres);
        assert_eq!(
            in_postgres,
            FoundRows::new(&asked, vec![johns_first.clone()], vec![oak])
        );
    })
    .await;
}

// John's alive scopes answer the asked types' rows, dead ones but no spent one; his closed tree and Jane's answer none.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_accounts_rows_are_those_of_the_asked_types_in_his_alive_scopes_in_either_store() {
    with_store("parity_owned_rows", async |store, _pool| {
        let registry = Arc::clone(store.registry());
        let type_id = |name: &str| registry.type_id(name).unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let overlay = |owner: &AccountId, tree: &str| {
            ScopeHead::overlay(owner.clone(), TreeId::new(tree).unwrap())
        };

        let johns_scope = probe_scope("John Doe");
        let johns_first = probe_tree("John Doe", "b_00000001");
        let johns_closed = probe_tree("John Doe", "b_00000002").killed(EpochMs::new(5_000).unwrap());
        let johns_overlay = overlay(&john, "b_00000001");
        let johns_of_janes = overlay(&john, "b_00000003");

        let janes_scope = probe_scope("Jane Doe");
        let janes_tree = probe_tree("Jane Doe", "b_00000003");
        let janes_of_johns = overlay(&jane, "b_00000001");

        let scopes = [
            &johns_scope,
            &johns_first,
            &johns_closed,
            &johns_overlay,
            &johns_of_janes,
            &janes_scope,
            &janes_tree,
            &janes_of_johns,
        ];

        let stamp = "1000:0:r_aaaaaaaaaaaa";
        let board = |scope: &ScopeHead, id: &str, life: &str| {
            let board = format!(
                r#"{{"t": "board", "id": "{id}", "life": ["{life}", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 1000,
                    "ru": 1000}}"#
            );
            row_write(&registry, scope.key(), &board)
        };
        let tag = |scope: &ScopeHead, id: &str, life: &str| {
            let tag = format!(
                r#"{{"t": "tag", "id": "{id}", "life": ["{life}", "{stamp}"], "born": "{stamp}",
                    "f": {{"label": ["Big task", "{stamp}"]}}, "seq": 1, "rc": 1000, "ru": 1000}}"#
            );
            row_write(&registry, scope.key(), &tag)
        };
        let mark = |scope: &ScopeHead, id: &str| {
            let mark = format!(
                r#"{{"t": "mark", "id": "{id}", "f": {{"opens": ["b_00000001", "{stamp}"]}}, "seq": 1, "rc": 1000,
                    "ru": 1000}}"#
            );
            row_write(&registry, scope.key(), &mark)
        };

        let card = format!(
            r#"{{"t": "card", "id": "card0001", "life": ["alive", "{stamp}"], "born": "{stamp}",
                "f": {{"title": ["Small task", "{stamp}"]}}, "seq": 1, "rc": 1000, "ru": 1000}}"#
        );
        let spent_tag = format!(r#"{{"born":"{stamp}","id":"fir","life":["dead","{stamp}"],"seq":1,"t":"tag"}}"#);
        let spent_tag = RowWrite::spent(
            johns_first.key().clone(),
            Arc::clone(registry.type_decl("tag").unwrap()),
            RecordId::new(&Json::String("fir".into())).unwrap(),
            Seq::new(1).unwrap(),
            Canonical::new(&Json::parse(spent_tag.as_bytes()).unwrap()),
        );

        let rows = [
            board(&johns_scope, "b_00000002", "dead"),
            board(&johns_scope, "b_00000001", "alive"),
            row_write(&registry, johns_scope.key(), &card),
            tag(&johns_first, "oak", "alive"),
            tag(&johns_first, "elm", "dead"),
            spent_tag,
            tag(&johns_closed, "ash", "alive"),
            tag(&johns_closed, "yew", "dead"),
            mark(&johns_overlay, "oak"),
            mark(&johns_of_janes, "pine"),
            board(&janes_scope, "b_00000003", "alive"),
            tag(&janes_tree, "pine", "alive"),
            mark(&janes_of_johns, "oak"),
        ];
        let batch = || {
            let mut batch = Batch::new();
            for scope in scopes {
                batch.put_scope(scope.clone());
            }
            for row in &rows {
                batch.put_row(row.clone());
            }
            batch
        };

        let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
        let memory = MemoryStore::new(Arc::clone(&registry), tables).unwrap();
        memory.maintain().await.unwrap().commit(batch()).await.unwrap();
        store.maintain().await.unwrap().commit(batch()).await.unwrap();

        let types = ["mark", "tag", "board", "tag"].map(|name| registry.type_decl(name).unwrap().as_ref());
        let in_postgres = store.read().await.unwrap().find_owned_rows(&john, &types).await.unwrap();
        let in_memory = memory.read().await.unwrap().find_owned_rows(&john, &types).await.unwrap();

        let mut answered = Vec::new();
        for scope in scopes {
            for name in ["board", "card", "tag", "mark"] {
                for row in in_postgres.rows(scope.key(), type_id(name)) {
                    let id = row.id().canonical().as_str();
                    answered.push(format!("{} {name} {id}", scope.key().as_str()));
                }
            }
        }

        assert_eq!(in_memory, in_postgres);
        assert_eq!(
            answered,
            [
                r#"acct:John Doe/probe board "b_00000001""#,
                r#"acct:John Doe/probe board "b_00000002""#,
                r#"tree:b_00000001 tag "elm""#,
                r#"tree:b_00000001 tag "oak""#,
                r#"acct:John Doe/overlay/b_00000001 mark "oak""#,
                r#"acct:John Doe/overlay/b_00000003 mark "pine""#,
            ]
        );
    })
    .await;
}

// Each alive scope asked answers the asked types' rows, whoever owns it, a dead row but no spent one; no other does.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn some_scopes_rows_are_those_of_the_asked_types_in_each_alive_one_asked_in_either_store() {
    with_store("parity_rows_in_scopes", async |store, _pool| {
        let registry = Arc::clone(store.registry());
        let type_id = |name: &str| registry.type_id(name).unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let overlay = |owner: &AccountId, tree: &str| {
            ScopeHead::overlay(owner.clone(), TreeId::new(tree).unwrap())
        };

        let johns_scope = probe_scope("John Doe");
        let johns_tree = probe_tree("John Doe", "b_00000001");
        let johns_closed = probe_tree("John Doe", "b_00000002").killed(EpochMs::new(5_000).unwrap());
        let johns_overlay = overlay(&john, "b_00000001");
        let janes_tree = probe_tree("Jane Doe", "b_00000003");
        let janes_of_johns = overlay(&jane, "b_00000001");
        let scopes = [
            &johns_scope,
            &johns_tree,
            &johns_closed,
            &johns_overlay,
            &janes_tree,
            &janes_of_johns,
        ];

        let stamp = "1000:0:r_aaaaaaaaaaaa";
        let board = |scope: &ScopeHead, id: &str, life: &str| {
            let board = format!(
                r#"{{"t": "board", "id": "{id}", "life": ["{life}", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 1000,
                    "ru": 1000}}"#
            );
            row_write(&registry, scope.key(), &board)
        };
        let tag = |scope: &ScopeHead, id: &str, life: &str| {
            let tag = format!(
                r#"{{"t": "tag", "id": "{id}", "life": ["{life}", "{stamp}"], "born": "{stamp}",
                    "f": {{"label": ["Big task", "{stamp}"]}}, "seq": 1, "rc": 1000, "ru": 1000}}"#
            );
            row_write(&registry, scope.key(), &tag)
        };
        let mark = |scope: &ScopeHead, id: &str| {
            let mark = format!(
                r#"{{"t": "mark", "id": "{id}", "f": {{"opens": ["b_00000001", "{stamp}"]}}, "seq": 1, "rc": 1000,
                    "ru": 1000}}"#
            );
            row_write(&registry, scope.key(), &mark)
        };
        let spent_tag = format!(r#"{{"born":"{stamp}","id":"fir","life":["dead","{stamp}"],"seq":1,"t":"tag"}}"#);
        let spent_tag = RowWrite::spent(
            johns_tree.key().clone(),
            Arc::clone(registry.type_decl("tag").unwrap()),
            RecordId::new(&Json::String("fir".into())).unwrap(),
            Seq::new(1).unwrap(),
            Canonical::new(&Json::parse(spent_tag.as_bytes()).unwrap()),
        );
        let rows = [
            board(&johns_scope, "b_00000001", "alive"),
            board(&johns_scope, "b_00000002", "dead"),
            tag(&johns_tree, "oak", "alive"),
            tag(&johns_tree, "elm", "dead"),
            spent_tag,
            tag(&johns_closed, "ash", "alive"),
            mark(&johns_overlay, "oak"),
            tag(&janes_tree, "pine", "alive"),
            mark(&janes_of_johns, "oak"),
        ];
        let batch = || {
            let mut batch = Batch::new();
            for scope in scopes {
                batch.put_scope(scope.clone());
            }
            for row in &rows {
                batch.put_row(row.clone());
            }
            batch
        };

        let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
        let memory = MemoryStore::new(Arc::clone(&registry), tables).unwrap();
        memory.maintain().await.unwrap().commit(batch()).await.unwrap();
        store.maintain().await.unwrap().commit(batch()).await.unwrap();

        let missing = ScopeKey::tree(&TreeId::new("b_00000009").unwrap());
        let asked = [
            johns_scope.key().clone(),
            johns_tree.key().clone(),
            johns_closed.key().clone(),
            johns_overlay.key().clone(),
            missing,
            janes_tree.key().clone(),
            janes_of_johns.key().clone(),
        ];
        let asked_with_a_repeat = [asked.as_slice(), slice::from_ref(johns_tree.key())].concat();
        let types = ["board", "tag", "mark"].map(|name| registry.type_decl(name).unwrap().as_ref());
        let in_postgres =
            store.read().await.unwrap().find_rows_in_scopes(&asked_with_a_repeat, &types).await.unwrap();
        let in_memory =
            memory.read().await.unwrap().find_rows_in_scopes(&asked_with_a_repeat, &types).await.unwrap();

        let mut answered = Vec::new();
        for key in &asked {
            for name in ["board", "tag", "mark"] {
                for row in in_postgres.rows(key, type_id(name)) {
                    let id = row.id().canonical().as_str();
                    answered.push(format!("{} {name} {id}", key.as_str()));
                }
            }
        }

        assert_eq!(in_memory, in_postgres);
        assert_eq!(
            answered,
            [
                r#"acct:John Doe/probe board "b_00000001""#,
                r#"acct:John Doe/probe board "b_00000002""#,
                r#"tree:b_00000001 tag "elm""#,
                r#"tree:b_00000001 tag "oak""#,
                r#"acct:John Doe/overlay/b_00000001 mark "oak""#,
                r#"tree:b_00000003 tag "pine""#,
                r#"acct:Jane Doe/overlay/b_00000001 mark "oak""#,
            ]
        );

        let none_in_postgres = store.read().await.unwrap().find_rows_in_scopes(&[], &types).await.unwrap();
        let none_in_memory = memory.read().await.unwrap().find_rows_in_scopes(&[], &types).await.unwrap();

        assert_eq!(none_in_postgres, OwnedRows::new());
        assert_eq!(none_in_memory, OwnedRows::new());
    })
    .await;
}

// Each account holds data through one thing alone, John's namesake `John` through nothing; both stores agree.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_account_holds_data_by_a_scope_alive_or_dead_a_replica_or_a_request_in_either_store() {
    with_store("parity_account_data", async |store, _pool| {
        let registry = Arc::clone(store.registry());
        let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
        let memory = MemoryStore::new(Arc::clone(&registry), tables).unwrap();
        let names = [
            "Jim Doe", "John Doe", "Jane Doe", "Joan Doe", "Mary Doe", "Mark Doe", "John",
        ];
        let accounts = names.map(|name| AccountId::new(name).unwrap());

        let before_in_postgres = holds_in_each(&store, &accounts).await;
        let before_in_memory = holds_in_each(&memory, &accounts).await;

        let closed = EpochMs::new(5_000).unwrap();
        let joan = AccountId::new("Joan Doe").unwrap();
        let joans_overlay =
            ScopeHead::overlay(joan, TreeId::new("b_00000001").unwrap()).killed(closed);

        let mary = AccountId::new("Mary Doe").unwrap();
        let marys_phone = ReplicaId::new("rp_00000000000000000000000000000001").unwrap();
        let marys_replica = Replica::new(marys_phone, mary, EpochMs::new(1_000).unwrap());

        let mark = AccountId::new("Mark Doe").unwrap();
        let marks_call = RequestKey::new(mark, RequestId::new("Big request").unwrap());
        let digest = PayloadDigest::new(&Canonical::new(&Json::Null));
        let marks_request = Request::new(marks_call, digest, EpochMs::new(1_000).unwrap());

        let batch = || {
            let mut batch = Batch::new();
            batch.put_scope(probe_tree("John Doe", "b_00000001"));
            batch.put_scope(probe_tree("Jane Doe", "b_00000002").killed(closed));
            batch.put_scope(joans_overlay.clone());
            batch.put_replica(marys_replica.clone());
            batch.put_request(marks_request.clone());
            batch
        };
        memory.maintain().await.unwrap().commit(batch()).await.unwrap();
        store.maintain().await.unwrap().commit(batch()).await.unwrap();

        let after_in_postgres = holds_in_each(&store, &accounts).await;
        let after_in_memory = holds_in_each(&memory, &accounts).await;

        assert_eq!(before_in_memory, before_in_postgres);
        assert_eq!(before_in_postgres, [false; 7]);

        assert_eq!(after_in_memory, after_in_postgres);
        assert_eq!(
            after_in_postgres,
            [false, true, true, true, true, true, false]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_thin_dead_child_is_no_child_in_postgres_in_memory_or_in_a_store_built_from_a_dump() {
    let document = include_str!("../../../../../api-contract/sync/probe.registry.json");
    let lap_start = document.find("    {\n      \"type\": \"lap\",").unwrap();
    let lap_end = lap_start + document[lap_start..].find("\n    },").unwrap();
    let spent_laps = &document[lap_start..lap_end];
    let kept_laps = spent_laps.replacen("\"deadRows\": \"spent\"", "\"deadRows\": \"keep\"", 1);
    assert_ne!(
        kept_laps, spent_laps,
        "the probe's laps are spent when dead"
    );
    let document = document.replacen(spent_laps, &kept_laps, 1);
    let registry = Arc::new(Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap());

    with_registry_store("thin_child", Arc::clone(&registry), async |store, _pool| {
        let john = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let lap = |id: &str, life: &str| {
            let row = format!(
                r#"{{"t": "lap", "id": "{id}", "life": ["{life}", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["run00001", "1200:0:r_aaaaaaaaaaaa"]}},
                    "seq": 1, "rc": 1200, "ru": 1300}}"#
            );
            row_write(&registry, john.key(), &row)
        };
        let batch = || {
            let mut batch = Batch::new();
            batch.put_scope(john.clone());
            batch.put_row(lap("lap00001", "dead"));
            batch.put_row(lap("lap00002", "alive"));
            batch
        };
        let memory = MemoryStore::new(Arc::clone(store.registry()), Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ())).unwrap();
        memory.maintain().await.unwrap().commit(batch()).await.unwrap();
        store.maintain().await.unwrap().commit(batch()).await.unwrap();

        let dump = store.read().await.unwrap().find_all().await.unwrap();
        let mut tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
        tables.apply(&dump);
        let from_dump = MemoryStore::new(Arc::clone(store.registry()), tables).unwrap();

        let address = |type_name: &str, id: &str| {
            let id = RecordId::new(&Json::String(id.into())).unwrap();
            RowAddress::new(john.key().clone(), RecordKey::new(registry.type_id(type_name).unwrap(), id))
        };
        let run = [address("run", "run00001")];
        let lap_type = registry.type_id("lap").unwrap();

        let mut write = store.maintain().await.unwrap();
        let thin_lap = write.rows().lock(&[address("lap", "lap00001")]).await.unwrap();
        let children_in_postgres = write.rows().find_children(&run, lap_type).await.unwrap();
        write.rollback().await.unwrap();

        let mut write = memory.maintain().await.unwrap();
        let children_in_memory = write.rows().find_children(&run, lap_type).await.unwrap();
        let mut write = from_dump.maintain().await.unwrap();
        let children_from_dump = write.rows().find_children(&run, lap_type).await.unwrap();

        let thin_state: Vec<&RowState> = thin_lap.iter().map(StoredRow::state).collect();
        assert_eq!(children_in_memory, children_in_postgres);
        assert_eq!(children_from_dump, children_in_postgres);

        let children = children_in_postgres.read_by(Reader::new(Some(john.owner())));
        let children: Vec<&str> =
            children.iter().map(|row| row.address().key().id().canonical().as_str()).collect();
        let dead = RowState::Dead {
            body: None,
            rc: EpochMs::new(1_200).unwrap(),
            ru: EpochMs::new(1_300).unwrap(),
        };
        assert_eq!(thin_state, [&dead]);
        assert_eq!(children, [r#""lap00002""#]);
    })
    .await;
}

// What each scope answers by ref for each board, one board a read, after each batch committed on its own.
async fn by_ref_after_each<S: Store>(
    store: &S,
    batches: Vec<Batch>,
    scopes: &[ScopeKey],
    field: &FieldDecl,
) -> Vec<Vec<String>> {
    let john = AccountId::new("John Doe").unwrap();
    let mut answers = Vec::new();
    for batch in batches {
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut answer = Vec::new();
        for scope in scopes {
            for board in ["b_00000001", "b_00000002"] {
                let ids = [RecordId::new(&Json::String(board.into())).unwrap()];
                let mut write = store.maintain().await.unwrap();
                let found = write.rows().find_by_ref(scope, field, &ids).await.unwrap();
                write.rollback().await.unwrap();

                let rows = found.read_by(Reader::new(Some(&john)));
                let ids: Vec<&str> =
                    rows.iter().map(|row| row.address().key().id().canonical().as_str()).collect();
                answer.push(format!("{} {board}: {}", scope.as_str(), ids.join(" ")));
            }
        }
        answers.push(answer);
    }
    answers
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_by_ref_follows_memory_through_writes_moves_nulls_kept_deaths_revivals_and_purges() {
    let probe = include_str!("../../../../../api-contract/sync/probe.registry.json");
    let label = r#""label": { "kind": "lww", "writer": "client", "unit": "chars", "max": 24, "domain": { "type": "string" } }"#;
    let board_id = r#""boardId": { "kind": "lww", "writer": "client", "ref": "board", "domain": { "type": "string", "nullable": true } }"#;
    let document = probe.replacen(label, &format!("{label},\n{board_id}"), 1);
    assert_ne!(
        document, probe,
        "the probe's tags are labelled as read here"
    );
    let registry = Arc::new(Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap());

    with_registry_store("parity_by_ref", Arc::clone(&registry), async |store, _pool| {
        let memory = MemoryStore::new(
            Arc::clone(store.registry()),
            Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ()),
        ).unwrap();
        let first = probe_tree("John Doe", "b_ffff0001");
        let second = probe_tree("John Doe", "b_ffff0002");
        let tag = |scope: &ScopeHead, id: &str, life: &str, board: &str, seq: u64| {
            let ru = seq * 1000;
            let row = format!(
                r#"{{"t": "tag", "id": "{id}", "life": ["{life}", "{ru}:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {{"label": ["Big task", "1000:0:r_aaaaaaaaaaaa"], "boardId": [{board}, "{ru}:0:r_aaaaaaaaaaaa"]}},
                    "seq": {seq}, "rc": 1000, "ru": {ru}}}"#
            );
            row_write(&registry, scope.key(), &row)
        };

        let batches = || {
            let mut written = Batch::new();
            written.put_scope(first.clone());
            written.put_scope(second.clone());
            written.put_row(tag(&first, "ash", "alive", r#""b_00000001""#, 1));
            written.put_row(tag(&first, "oak", "alive", r#""b_00000001""#, 1));
            written.put_row(tag(&first, "elm", "alive", r#""b_00000002""#, 1));
            written.put_row(tag(&second, "ash", "alive", r#""b_00000001""#, 1));

            let mut moved = Batch::new();
            moved.put_row(tag(&first, "ash", "alive", r#""b_00000002""#, 2));

            let mut cleared = Batch::new();
            cleared.put_row(tag(&first, "oak", "alive", "null", 3));

            let mut killed = Batch::new();
            killed.put_row(tag(&first, "elm", "dead", r#""b_00000002""#, 4));

            let mut revived = Batch::new();
            revived.put_row(tag(&first, "elm", "alive", r#""b_00000002""#, 5));

            let mut purged = Batch::new();
            let dead = first.clone().killed(EpochMs::new(6000).unwrap());
            purged.purge(dead.purged().unwrap());

            vec![written, moved, cleared, killed, revived, purged]
        };
        let scopes = [first.key().clone(), second.key().clone()];
        let board_id = registry.type_decl("tag").unwrap().field("boardId").unwrap();

        let in_memory = by_ref_after_each(&memory, batches(), &scopes, board_id).await;
        let in_postgres = by_ref_after_each(&store, batches(), &scopes, board_id).await;

        assert_eq!(in_memory, in_postgres);
        assert_eq!(
            in_postgres,
            [
                [
                    r#"tree:b_ffff0001 b_00000001: "ash" "oak""#,
                    r#"tree:b_ffff0001 b_00000002: "elm""#,
                    r#"tree:b_ffff0002 b_00000001: "ash""#,
                    "tree:b_ffff0002 b_00000002: ",
                ],
                [
                    r#"tree:b_ffff0001 b_00000001: "oak""#,
                    r#"tree:b_ffff0001 b_00000002: "ash" "elm""#,
                    r#"tree:b_ffff0002 b_00000001: "ash""#,
                    "tree:b_ffff0002 b_00000002: ",
                ],
                [
                    "tree:b_ffff0001 b_00000001: ",
                    r#"tree:b_ffff0001 b_00000002: "ash" "elm""#,
                    r#"tree:b_ffff0002 b_00000001: "ash""#,
                    "tree:b_ffff0002 b_00000002: ",
                ],
                [
                    "tree:b_ffff0001 b_00000001: ",
                    r#"tree:b_ffff0001 b_00000002: "ash""#,
                    r#"tree:b_ffff0002 b_00000001: "ash""#,
                    "tree:b_ffff0002 b_00000002: ",
                ],
                [
                    "tree:b_ffff0001 b_00000001: ",
                    r#"tree:b_ffff0001 b_00000002: "ash" "elm""#,
                    r#"tree:b_ffff0002 b_00000001: "ash""#,
                    "tree:b_ffff0002 b_00000002: ",
                ],
                [
                    "tree:b_ffff0001 b_00000001: ",
                    "tree:b_ffff0001 b_00000002: ",
                    r#"tree:b_ffff0002 b_00000001: "ash""#,
                    "tree:b_ffff0002 b_00000002: ",
                ],
            ]
        );
    })
    .await;
}

// An owner's marks opening the boards asked, as either store answers, keys and ids holding quotes and past ASCII.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_by_ref_in_an_owners_overlays_answers_as_the_memory_store_does_whatever_its_keys_hold()
 {
    with_store("owned_by_ref_parity", async |store, _pool| {
        let registry = Arc::clone(store.registry());
        let opens = registry.type_decl("mark").unwrap().field("opens").unwrap();
        let john = AccountId::new("Jöhn Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let text = |value: &str| Canonical::new(&Json::String(value.into())).into_string();
        let mark = |overlay: &ScopeHead, id: &str, opened: &str| {
            let row = format!(
                r#"{{"t": "mark", "id": {}, "f": {{"opens": [{}, "1000:0:r_aaaaaaaaaaaa"]}}, "seq": 1, "rc": 1000, "ru": 1000}}"#,
                text(id),
                text(opened)
            );
            row_write(&registry, overlay.key(), &row)
        };
        let overlay = |owner: &AccountId, tree: &str| {
            ScopeHead::overlay(owner.clone(), TreeId::new(tree).unwrap())
        };

        let quoted = overlay(&john, "b_\"quoted\"");
        let backslashed = overlay(&john, "b_\\back");
        let belled = overlay(&john, "b_\u{7}bell");
        let lettered = overlay(&john, "b_ünï");
        let dead = overlay(&john, "b_dead").killed(EpochMs::new(1500).unwrap());
        let of_janes_tree = overlay(&john, "b_janes");
        let janes = overlay(&jane, "b_\"quoted\"");
        let seeded = || {
            let mut batch = Batch::new();
            for tree in ["b_\"quoted\"", "b_\\back", "b_\u{7}bell", "b_ünï", "b_dead"] {
                batch.put_scope(probe_tree("Jöhn Doe", tree));
            }
            batch.put_scope(probe_tree("Jane Doe", "b_janes"));
            for scope in [&quoted, &backslashed, &belled, &lettered, &dead, &of_janes_tree, &janes] {
                batch.put_scope(scope.clone());
            }

            batch.put_row(mark(&quoted, "oak", "b_\"8\""));
            batch.put_row(mark(&backslashed, "elm", "b_\\9"));
            batch.put_row(mark(&belled, "ash", "b_\u{1}ctl"));
            batch.put_row(mark(&lettered, "fir", "b_ünï"));
            batch.put_row(mark(&lettered, "yew", "b_other"));
            batch.put_row(mark(&dead, "box", "b_\"8\""));
            batch.put_row(mark(&of_janes_tree, "fig", "b_\"8\""));
            batch.put_row(mark(&janes, "elder", "b_\"8\""));
            batch
        };
        let memory = MemoryStore::new(Arc::clone(store.registry()), Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ())).unwrap();
        memory.maintain().await.unwrap().commit(seeded()).await.unwrap();
        store.maintain().await.unwrap().commit(seeded()).await.unwrap();

        let asked: Vec<RecordId> = ["b_\"8\"", "b_\\9", "b_\u{1}ctl", "b_ünï", "b_missing"]
            .map(|id| RecordId::new(&Json::String(id.into())).unwrap())
            .to_vec();
        let in_memory = memory.read().await.unwrap().find_owned_by_ref(&john, opens, &asked).await.unwrap();
        let in_postgres = store.read().await.unwrap().find_owned_by_ref(&john, opens, &asked).await.unwrap();
        let found = |rows: &BTreeMap<RowAddress, Row>| -> Vec<String> {
            rows.iter()
                .map(|(address, row)| {
                    let scope = address.scope().as_str();
                    let id = address.key().id().canonical().as_str();
                    format!("{scope} {id} {}", row.record().is_alive())
                })
                .collect()
        };

        assert_eq!(found(&in_postgres), found(&in_memory));
        assert_eq!(
            found(&in_postgres),
            [
                "acct:Jöhn Doe/overlay/b_\u{7}bell \"ash\" true",
                "acct:Jöhn Doe/overlay/b_\"quoted\" \"oak\" true",
                "acct:Jöhn Doe/overlay/b_\\back \"elm\" true",
                "acct:Jöhn Doe/overlay/b_ünï \"fir\" true",
            ]
        );
    })
    .await;
}

// A field no read across an owner's overlays finds by is a fault in either store before it reads, even for no ids.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_across_an_owners_overlays_by_a_field_it_cannot_find_by_is_a_fault_in_either_store()
{
    let probe = include_str!("../../../../../api-contract/sync/probe.registry.json");
    let opens = r#""opens": { "kind": "lww", "writer": "client", "ref": "board" }"#;
    let title = r#""title": { "kind": "lww", "writer": "client", "unit": "chars", "min": 1, "max": 12, "domain": { "type": "string" } }"#;
    let bent = probe
        .replacen(
            opens,
            &format!(r#"{opens}, "tagged": {{ "kind": "lww", "writer": "client", "ref": "tag" }}"#),
            1,
        )
        .replacen(
            title,
            &format!(
                r#"{title}, "pinned": {{ "kind": "lww", "writer": "client", "ref": "board" }}"#
            ),
            1,
        );
    let registry = Arc::new(Registry::load(&Json::parse(bent.as_bytes()).unwrap()).unwrap());
    let other_registry = serial_registry();

    with_registry_store("owned_by_ref_refused", Arc::clone(&registry), async |store, _pool| {
        let john = AccountId::new("John Doe").unwrap();
        let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
        let memory = MemoryStore::new(Arc::clone(&registry), tables).unwrap();
        let refused = [
            registry.type_decl("lap").unwrap().field("runId").unwrap(),
            registry.type_decl("mark").unwrap().field("done").unwrap(),
            other_registry.type_decl("lap").unwrap().field("slot").unwrap(),
            registry.type_decl("card").unwrap().field("pinned").unwrap(),
            registry.type_decl("mark").unwrap().field("tagged").unwrap(),
        ];

        let mut faults = Vec::new();
        for field in refused {
            let in_memory = memory.read().await.unwrap().find_owned_by_ref(&john, field, &[]).await;
            let in_postgres = store.read().await.unwrap().find_owned_by_ref(&john, field, &[]).await;
            assert_eq!(in_postgres, in_memory);
            faults.push(in_postgres.unwrap_err().to_string());
        }

        let foreign = format!(
            "fault: the product asked for rows by their slot, a field of the registry {}, which is not the store's \
             registry {}",
            other_registry.fingerprint(),
            registry.fingerprint()
        );
        assert_eq!(
            faults,
            [
                "fault: the product asked for lap rows by their runId, their parent, which a read of children answers",
                "fault: the product asked for mark rows by their done, which declares no `ref`",
                &foreign,
                "fault: a read across an owner's overlays asked for card rows by their pinned, a type no overlay holds",
                "fault: a read across an owner's overlays asked for mark rows by their tagged, whose tag ids name a record within one scope only",
            ]
        );
    })
    .await;
}

// Two loads of one registry read each other's rows in either store; another registry's field and row are refused, naming both.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn rows_read_alike_through_any_load_of_their_registry_and_another_registry_is_refused_alike_in_either_store()
 {
    let probe = include_str!("../../../../../api-contract/sync/probe.registry.json");
    let done_domain = r#"{ "type": "boolean", "nullable": true } }"#;
    let defaulted_done = r#"{ "type": "boolean", "nullable": true }, "default": false }"#;
    let document = probe.replacen(done_domain, defaulted_done, 1);
    assert_ne!(
        document, probe,
        "the probe declares mark.done as this test defaults it"
    );
    let first_load = Arc::new(Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap());
    let second_load = Arc::new(Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap());
    let other_registry = serial_registry();

    with_registry_store("two_loads", Arc::clone(&first_load), async |store, _pool| {
        let john = AccountId::new("John Doe").unwrap();
        let overlay = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap());
        let seeded = || {
            let done = r#"{"t": "mark", "id": "oak", "f": {"done": [true, "1000:0:r_aaaaaaaaaaaa"],
                "opens": ["b_00000002", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
            let undone = r#"{"t": "mark", "id": "elm", "f": {"opens": ["b_00000002", "1000:0:r_aaaaaaaaaaaa"]},
                "seq": 1, "rc": 1000, "ru": 1000}"#;

            let mut batch = Batch::new();
            batch.put_scope(probe_tree("John Doe", "b_00000001"));
            batch.put_scope(overlay.clone());
            batch.put_row(row_write(&first_load, overlay.key(), done));
            batch.put_row(row_write(&second_load, overlay.key(), undone));
            batch
        };
        let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
        let memory = MemoryStore::new(Arc::clone(&first_load), tables).unwrap();
        memory.maintain().await.unwrap().commit(seeded()).await.unwrap();
        store.maintain().await.unwrap().commit(seeded()).await.unwrap();

        let mark = second_load.type_decl("mark").unwrap();
        let done = mark.field("done").unwrap();
        let opens = mark.field("opens").unwrap();
        let others_done = other_registry.type_decl("mark").unwrap().field("done").unwrap();

        let shown = |value: Option<&Json>| {
            value.map_or("unset".into(), |value| Canonical::new(value).into_string())
        };
        let read = |rows: Vec<&Row>| -> Vec<String> {
            rows.into_iter()
                .map(|row| {
                    let lattices = row.record().lattices();
                    let held_done = lattices.register(done).map(Register::value).or(done.default());
                    let held_opens = lattices.register(opens).map(Register::value);
                    let id = row.id().canonical().as_str().to_owned();
                    format!("{id} done {} opens {}", shown(held_done), shown(held_opens))
                })
                .collect()
        };
        let stopped = |rows: &[Row]| -> Vec<String> {
            rows.iter()
                .map(|row| {
                    let lattices = row.record().lattices();
                    let read = panic::catch_unwind(AssertUnwindSafe(|| lattices.register(others_done).cloned()));
                    read.unwrap_err().downcast_ref::<String>().unwrap().clone()
                })
                .collect()
        };

        let rows_in_memory = memory.read().await.unwrap().find_rows(overlay.key(), mark).await.unwrap();
        let rows_in_postgres = store.read().await.unwrap().find_rows(overlay.key(), mark).await.unwrap();
        let asked = [RecordId::new(&Json::String("b_00000002".into())).unwrap()];
        let owned_in_memory = memory.read().await.unwrap().find_owned_by_ref(&john, opens, &asked).await.unwrap();
        let owned_in_postgres = store.read().await.unwrap().find_owned_by_ref(&john, opens, &asked).await.unwrap();

        let foreign_row = || {
            let ash = r#"{"t": "mark", "id": "ash", "seq": 2, "rc": 1000, "ru": 1000}"#;
            let mut batch = Batch::new();
            batch.put_row(row_write(&other_registry, overlay.key(), ash));
            batch
        };
        let committed_in_memory = memory.maintain().await.unwrap().commit(foreign_row()).await;
        let committed_in_postgres = store.maintain().await.unwrap().commit(foreign_row()).await;
        let over_other = MemoryStore::new(Arc::clone(&other_registry), memory.snapshot().unwrap());

        let both_read = [
            r#""elm" done false opens "b_00000002""#,
            r#""oak" done true opens "b_00000002""#,
        ];
        let foreign_field = format!(
            "the field done is of the registry {}, and the type mark of {}: a product part answered \
             its registry falsely, or its caller holds two registries",
            other_registry.fingerprint(),
            first_load.fingerprint()
        );
        let row_refused = format!(
            "fault: a mark row built under the registry {} met a store of {}",
            other_registry.fingerprint(),
            first_load.fingerprint()
        );
        let tables_refused = format!(
            "fault: a mark row built under the registry {} met a store of {}",
            first_load.fingerprint(),
            other_registry.fingerprint()
        );

        assert_eq!(read(rows_in_memory.iter().collect()), read(rows_in_postgres.iter().collect()));
        assert_eq!(read(rows_in_postgres.iter().collect()), both_read);
        assert_eq!(stopped(&rows_in_memory), stopped(&rows_in_postgres));
        assert_eq!(stopped(&rows_in_postgres), [foreign_field.clone(), foreign_field]);
        assert_eq!(read(owned_in_memory.values().collect()), read(owned_in_postgres.values().collect()));
        assert_eq!(read(owned_in_postgres.values().collect()), both_read);
        assert_eq!(committed_in_memory, committed_in_postgres);
        assert_eq!(committed_in_postgres.map_err(|fault| fault.to_string()), Err(row_refused));
        assert_eq!(over_other.err().map(|fault| fault.to_string()), Some(tables_refused));
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_store_read_by_a_declaration_of_another_registry_is_a_fault_alike_at_every_read_naming_the_type_and_both()
 {
    let registry = probe_registry();
    let second_load = probe_registry();
    let other_registry = serial_registry();

    with_registry_store(
        "foreign_reads",
        Arc::clone(&registry),
        async |store, _pool| {
            let john = AccountId::new("John Doe").unwrap();
            let overlay = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap());
            let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
            let memory = MemoryStore::new(Arc::clone(&registry), tables).unwrap();

            let own_mark = second_load.type_decl("mark").unwrap();
            let others_mark = other_registry.type_decl("mark").unwrap();

            let own_in_memory = refused_at_each_read(&memory, &john, overlay.key(), own_mark).await;
            let own_in_postgres =
                refused_at_each_read(&store, &john, overlay.key(), own_mark).await;
            let others_in_memory =
                refused_at_each_read(&memory, &john, overlay.key(), others_mark).await;
            let others_in_postgres =
                refused_at_each_read(&store, &john, overlay.key(), others_mark).await;

            let foreign = || {
                let foreign = ForeignDeclaration::new(
                    "mark",
                    registry.fingerprint(),
                    other_registry.fingerprint(),
                );
                Some(StoreFault::foreign_read(foreign))
            };
            assert_eq!(own_in_memory, own_in_postgres);
            assert_eq!(own_in_postgres, [None, None, None, None, None, None]);
            assert_eq!(others_in_memory, others_in_postgres);
            assert_eq!(
                others_in_postgres,
                [
                    foreign(),
                    foreign(),
                    foreign(),
                    foreign(),
                    foreign(),
                    foreign()
                ]
            );
        },
    )
    .await;
}

// A batch applied ahead of its commit, as the sweep applies one, is refused whole and alike for its one row of another registry.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_applied_batch_holding_a_row_of_another_registry_after_its_own_is_refused_alike_and_leaves_nothing()
 {
    let registry = probe_registry();
    let other_registry = serial_registry();

    with_registry_store(
        "applied_foreign",
        Arc::clone(&registry),
        async |store, _pool| {
            let john = AccountId::new("John Doe").unwrap();
            let overlay = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap());
            let seeded = || {
                let mut batch = Batch::new();
                batch.put_scope(probe_tree("John Doe", "b_00000001"));
                batch.put_scope(overlay.clone());
                batch
            };
            let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
            let memory = MemoryStore::new(Arc::clone(&registry), tables).unwrap();
            memory.maintain().await.unwrap().commit(seeded()).await.unwrap();
            store.maintain().await.unwrap().commit(seeded()).await.unwrap();

            let second_tree = probe_tree("John Doe", "b_00000002");
            let foreign = || {
                let elm = r#"{"t": "mark", "id": "elm", "seq": 2, "rc": 1000, "ru": 1000}"#;
                let oak = r#"{"t": "mark", "id": "oak", "seq": 2, "rc": 1000, "ru": 1000}"#;
                let mut batch = Batch::new();
                batch.put_scope(second_tree.clone());
                batch.put_row(row_write(&registry, overlay.key(), elm));
                batch.put_row(row_write(&other_registry, overlay.key(), oak));
                batch
            };
            let mut memory_write = memory.maintain().await.unwrap();
            let in_memory = memory_write.apply(foreign()).await;
            memory_write.commit(Batch::new()).await.unwrap();
            let mut postgres_write = store.maintain().await.unwrap();
            let in_postgres = postgres_write.apply(foreign()).await;
            postgres_write.commit(Batch::new()).await.unwrap();

            let refused = format!(
                "fault: a mark row built under the registry {} met a store of {}",
                other_registry.fingerprint(),
                registry.fingerprint()
            );
            assert_eq!(
                in_memory.map_err(|fault| fault.to_string()),
                Err(refused.clone())
            );
            assert_eq!(in_postgres.map_err(|fault| fault.to_string()), Err(refused));

            let mark = registry.type_decl("mark").unwrap();
            let ids = |rows: Vec<Row>| -> Vec<String> {
                rows.iter().map(|row| row.id().canonical().as_str().to_owned()).collect()
            };
            let kept_in_memory =
                memory.read().await.unwrap().find_rows(overlay.key(), mark).await.unwrap();
            let kept_in_postgres =
                store.read().await.unwrap().find_rows(overlay.key(), mark).await.unwrap();
            let second_key = slice::from_ref(second_tree.key());
            let scope_in_memory =
                memory.read().await.unwrap().find_scopes(second_key).await.unwrap();
            let scope_in_postgres =
                store.read().await.unwrap().find_scopes(second_key).await.unwrap();
            assert_eq!(ids(kept_in_memory), Vec::<String>::new());
            assert_eq!(ids(kept_in_postgres), Vec::<String>::new());
            assert_eq!(scope_in_memory, []);
            assert_eq!(scope_in_postgres, []);
        },
    )
    .await;
}
