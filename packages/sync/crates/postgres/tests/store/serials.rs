use std::sync::Arc;

use sqlx::Row as _;
use sync_core::id::{RecordId, RecordKey};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_server::access::Reader;
use sync_server::ports::store::{
    Batch, Epoch, RowAddress, RowRepository, RowWrite, ScopeHead, SerialGroup, Store,
    WriteTransaction,
};

use crate::database::{
    probe_registry, probe_scope, row_serials_table, row_write, serial_registry,
    with_registry_store, with_store,
};

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn row_serials_hold_the_set_serials_of_alive_rows_as_rows_are_renumbered_killed_and_spent() {
    let registry = serial_registry();
    with_registry_store("row_serials", Arc::clone(&registry), async |store, pool| {
        let john = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let jane = probe_scope("Jane Doe").with_seq(Seq::new(1).unwrap());
        let lap = |scope: &ScopeHead, id: &str, run: &str, life: &str, numbered: &str| {
            let row = format!(
                r#"{{"t": "lap", "id": "{id}", "life": ["{life}", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["{run}", "1200:0:r_aaaaaaaaaaaa"]}}{numbered},
                    "seq": 1, "rc": 1200, "ru": 1300}}"#
            );
            let row = Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()).unwrap();
            RowWrite::new(scope.key().clone(), &row)
        };
        let first_run = r#"{"t": "run", "id": "run00001", "life": ["alive", "1100:0:srv"], "born": "1100:0:srv",
            "f": {"startedAt": [1100, "1100:0:srv"]}, "seq": 1, "rc": 1100, "ru": 1100}"#;
        let spent_thin = r#"{"born":"1200:0:r_aaaaaaaaaaaa","id":"lap00003","life":["dead","1300:0:r_aaaaaaaaaaaa"],"seq":1,"t":"lap"}"#;
        let spent = RowWrite::spent(
            john.key().clone(),
            Arc::clone(registry.type_decl("lap").unwrap()),
            RecordId::new(&Json::String("lap00003".into())).unwrap(),
            Seq::new(1).unwrap(),
            Canonical::new(&Json::parse(spent_thin.as_bytes()).unwrap()),
        );

        let steps = [
            (
                "written",
                vec![
                    row_write(&registry, john.key(), first_run),
                    lap(&john, "lap00001", "run00001", "alive", r#", "v": {"no": 1}"#),
                    lap(&john, "lap00002", "run00001", "alive", r#", "v": {"no": 2}"#),
                    lap(&john, "lap00003", "run00002", "alive", r#", "v": {"no": 5}"#),
                    lap(&john, "lap00004", "run00002", "alive", ""),
                    lap(&jane, "lap00005", "run00001", "alive", r#", "v": {"no": 3}"#),
                ],
            ),
            (
                "renumbered",
                vec![
                    lap(&john, "lap00001", "run00001", "alive", r#", "v": {"no": 7}"#),
                    lap(&john, "lap00002", "run00002", "alive", r#", "v": {"no": 2}"#),
                    lap(&john, "lap00004", "run00002", "alive", r#", "v": {"no": 3}"#),
                ],
            ),
            (
                "killed",
                vec![lap(&john, "lap00002", "run00002", "dead", r#", "v": {"no": 2}"#)],
            ),
            ("spent", vec![spent]),
            (
                "revived",
                vec![lap(&john, "lap00002", "run00002", "alive", r#", "v": {"no": 2}"#)],
            ),
        ];

        let mut tables = Vec::new();
        for (step, rows) in steps {
            let mut batch = Batch::new();
            batch.put_scope(john.clone());
            batch.put_scope(jane.clone());
            for row in rows {
                batch.put_row(row);
            }
            store.maintain().await.unwrap().commit(batch).await.unwrap();

            let groups = [r#"{"runId":"run00001"}"#, r#"{"runId":"run00002"}"#];
            let entries = row_serials_table(&pool, &groups).await;
            tables.push(format!("{step}: {}", entries.join(", ")));
        }

        assert_eq!(
            tables,
            [
                r#"written: acct:Jane Doe/probe lap "lap00005" no 3 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00001" no 1 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00002" no 2 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00003" no 5 of {"runId":"run00002"}"#,
                r#"renumbered: acct:Jane Doe/probe lap "lap00005" no 3 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00001" no 7 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00002" no 2 of {"runId":"run00002"}, acct:John Doe/probe lap "lap00003" no 5 of {"runId":"run00002"}, acct:John Doe/probe lap "lap00004" no 3 of {"runId":"run00002"}"#,
                r#"killed: acct:Jane Doe/probe lap "lap00005" no 3 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00001" no 7 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00003" no 5 of {"runId":"run00002"}, acct:John Doe/probe lap "lap00004" no 3 of {"runId":"run00002"}"#,
                r#"spent: acct:Jane Doe/probe lap "lap00005" no 3 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00001" no 7 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00004" no 3 of {"runId":"run00002"}"#,
                r#"revived: acct:Jane Doe/probe lap "lap00005" no 3 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00001" no 7 of {"runId":"run00001"}, acct:John Doe/probe lap "lap00002" no 2 of {"runId":"run00002"}, acct:John Doe/probe lap "lap00004" no 3 of {"runId":"run00002"}"#,
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_memory_store_built_from_a_dump_finds_the_serials_the_children_and_the_alive_rows_postgres_finds()
 {
    let registry = serial_registry();
    with_registry_store("dumped_serials", Arc::clone(&registry), async |store, pool| {
        let john = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let lap = |id: &str, run: &str, no: u64| {
            let row = format!(
                r#"{{"t": "lap", "id": "{id}", "life": ["alive", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["{run}", "1200:0:r_aaaaaaaaaaaa"]}},
                    "v": {{"no": {no}}}, "seq": 1, "rc": 1200, "ru": 1300}}"#
            );
            Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()).unwrap()
        };

        let first = lap("lap00001", "run00001", 4);
        let second = lap("lap00002", "run00002", 2);
        for lap in [&second, &first] {
            let mut batch = Batch::new();
            batch.put_scope(john.clone());
            batch.put_row(RowWrite::new(john.key().clone(), lap));
            store.maintain().await.unwrap().commit(batch).await.unwrap();
        }

        let dump = store.read().await.unwrap().find_all().await.unwrap();
        let mut tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
        tables.apply(&dump);
        let memory = MemoryStore::new(Arc::clone(&registry), tables).unwrap();

        let no = first.type_decl().field("no").unwrap();
        let groups = [
            SerialGroup::new(john.key().clone(), first.record(), no),
            SerialGroup::new(john.key().clone(), second.record(), no),
        ];
        let run_type = registry.type_decl("run").unwrap().id();
        let run = |id: &str| {
            let id = RecordId::new(&Json::String(id.into())).unwrap();
            RowAddress::new(john.key().clone(), RecordKey::new(run_type, id))
        };
        let runs = [run("run00001"), run("run00002")];
        let lap_type = first.type_decl().id();

        // Analyzed, so few rows stored out of order are read through no index: each answer orders them.
        sqlx::raw_sql("analyze sync.rows").execute(&pool).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let serials_in_postgres = write.rows().find_max_serials(&groups).await.unwrap();
        let children_in_postgres = write.rows().find_children(&runs, lap_type).await.unwrap();
        let alive_in_postgres = write.rows().find_alive(john.key()).await.unwrap();

        let mut write = memory.maintain().await.unwrap();
        let serials_in_memory = write.rows().find_max_serials(&groups).await.unwrap();
        let children_in_memory = write.rows().find_children(&runs, lap_type).await.unwrap();
        let alive_in_memory = write.rows().find_alive(john.key()).await.unwrap();

        let greatest: Vec<u64> = serials_in_memory.values().map(|serial| serial.get()).collect();
        assert_eq!(serials_in_memory, serials_in_postgres);
        assert_eq!(children_in_memory, children_in_postgres);
        assert_eq!(alive_in_memory, alive_in_postgres);
        assert_eq!(alive_in_memory, children_in_memory);

        let children = children_in_memory.read_by(Reader::new(Some(john.owner())));
        let children: Vec<&str> =
            children.iter().map(|row| row.address().key().id().canonical().as_str()).collect();
        assert_eq!(greatest, [4, 2]);
        assert_eq!(children, [r#""lap00001""#, r#""lap00002""#]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_groups_greatest_serial_is_one_probe_of_the_groups_index_however_many_peers_it_has() {
    with_store("serial_probes", async |store, pool| {
        let registry = probe_registry();
        let no = registry.type_decl("lap").unwrap().field("no").unwrap();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = head.key().clone();
        let lap = |n: u64, run: &str, serial: u64| {
            let row = format!(
                r#"{{"t": "lap", "id": "lap{n:05}", "life": ["alive", "1200:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["{run}", "1200:0:r_aaaaaaaaaaaa"]}},
                    "v": {{"no": {serial}}}, "seq": 1, "rc": 1200, "ru": 1200}}"#
            );
            Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()).unwrap()
        };

        let mut batch = Batch::new();
        batch.put_scope(head);
        for n in 1..=1000 {
            batch.put_row(RowWrite::new(scope.clone(), &lap(n, "run00001", n)));
        }
        for n in 1..=10 {
            batch.put_row(RowWrite::new(scope.clone(), &lap(1000 + n, "run00002", n)));
        }
        for other in 1..40 {
            let other = probe_scope(&format!("Jane Doe {other:02}")).with_seq(Seq::new(1).unwrap());
            for n in 1..=50 {
                batch.put_row(RowWrite::new(other.key().clone(), &lap(n, "run00001", n)));
                batch.put_row(RowWrite::new(other.key().clone(), &lap(50 + n, "run00002", n)));
            }
            batch.put_scope(other);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
        sqlx::query("analyze sync.scopes, sync.rows, sync.row_serials")
            .execute(&pool)
            .await
            .unwrap();

        let groups = ["run00001", "run00002", "run00003", "run00001"]
            .map(|run| SerialGroup::new(scope.clone(), lap(1, run, 1).record(), no));

        // A backend's counters hold its earlier transactions' until it reports them: count a delta.
        let counters = "
            select pg_stat_get_xact_numscans('sync.row_serials_groups'::regclass) as probes,
                   pg_stat_get_xact_tuples_returned('sync.row_serials_groups'::regclass)
                     as entries,
                   pg_stat_get_xact_numscans('sync.row_serials'::regclass) as scans";
        let mut write = store.maintain().await.unwrap();
        let before = sqlx::query(counters).fetch_one(write.connection()).await.unwrap();
        let greatest = write.rows().find_max_serials(&groups).await.unwrap();
        let after = sqlx::query(counters).fetch_one(write.connection()).await.unwrap();

        let counted = |column: &str| after.get::<i64, _>(column) - before.get::<i64, _>(column);
        let probes = format!(
            "{} probes read {} entries, {} scans",
            counted("probes"),
            counted("entries"),
            counted("scans")
        );
        let greatest: Vec<String> = greatest
            .iter()
            .map(|(group, serial)| format!("{} {}", group.next().as_str(), serial.get()))
            .collect();
        assert_eq!(greatest, [r#"{"runId":"run00001"} 1000"#, r#"{"runId":"run00002"} 10"#]);
        assert_eq!(probes, "3 probes read 2 entries, 0 scans");
    })
    .await;
}
