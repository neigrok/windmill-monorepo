use std::sync::Arc;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, RecordId, ScopeKey, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::postgres::{MIGRATOR, PgProbeTables};
use sync_probe::tables::{Finding, ProbeTables, ProbeWrite};
use sync_server::ports::store::{Batch, Epoch, Store, WriteTransaction};

use crate::database::with_database;
use crate::measured::IndexReads;

// Each batch of writes committed on its own, then what the commands find in the scopes.
async fn found_after_each<S>(
    store: &S,
    batches: &[Vec<ProbeWrite>],
    scopes: &[ScopeKey],
) -> Vec<String>
where
    S: Store<ProductStorage: ProbeTables>,
{
    let started_by = EpochMs::new(2000).unwrap();
    let plan = Canonical::new(&Json::String("Plan".into()));
    let text = |id: &RecordId| id.canonical().as_str().to_string();

    let mut found = Vec::new();
    for writes in batches {
        let mut write = store.maintain().await.unwrap();
        write.product_storage().write(writes).await.unwrap();
        write.commit(Batch::new()).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        for scope in scopes {
            let storage = write.product_storage();
            let open = storage.find_open_run(scope).await.unwrap();
            let started = storage.find_runs_started_by(scope, started_by).await.unwrap();
            let tag = storage.find_by_value(scope, "tag", &plan).await.unwrap();
            let board = storage.find_by_value(scope, "board", &plan).await.unwrap();

            let open = open.as_ref().map_or_else(|| "none".to_string(), text);
            let started: Vec<String> = started.iter().map(text).collect();
            let started = started.join(" ");
            let tag = tag.as_ref().map_or_else(|| "none".to_string(), text);
            let board = board.as_ref().map_or_else(|| "none".to_string(), text);
            found.push(format!(
                "open {open}, started [{started}], tag {tag}, board {board}"
            ));
        }
        write.rollback().await.unwrap();
    }
    found
}

// John's findings of `each` a kind beside other scopes' as many, analyzed, then his commands' reads.
async fn found_beside(pool: &PgPool, store: &PgStore, scopes: i32, each: i32) -> Vec<String> {
    let john = AccountId::new("John Doe").unwrap();
    let product = ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(&john)).unwrap();
    sqlx::query(
        r#"insert into probe.findings (scope, type, id, value, started_at)
           select s.key, 'run', convert_to(format('"run%s"', lpad(n::text, 5, '0')), 'UTF8'), null, 1000 * n
           from (select 'acct:John Doe/probe' as key
                 union all select format('acct:Reader %s/probe', g) from generate_series(1, $1) g) s,
                generate_series(1, $2) n
           union all
           select s.key, t.type, convert_to(format('"%s%s"', t.type, lpad(n::text, 5, '0')), 'UTF8'),
                  convert_to(format('"Label %s"', n), 'UTF8'), null
           from (select 'acct:John Doe/probe' as key
                 union all select format('acct:Reader %s/probe', g) from generate_series(1, $1) g) s,
                (values ('tag'), ('board')) t(type),
                generate_series(1, $2) n"#,
    )
    .bind(scopes)
    .bind(each)
    .execute(pool)
    .await
    .unwrap();
    sqlx::raw_sql("analyze").execute(pool).await.unwrap();

    let mut write = store.maintain().await.unwrap();
    let mut reads = Vec::new();

    let before = IndexReads::new(write.connection(), "probe", &["findings"]).await;
    write.product_storage().find_open_run(&product).await.unwrap().unwrap();
    let after = IndexReads::new(write.connection(), "probe", &["findings"]).await;
    reads.push(format!("find_open_run: {}", after.since(&before)));

    let before = IndexReads::new(write.connection(), "probe", &["findings"]).await;
    let started_by = EpochMs::new(2000).unwrap();
    let storage = write.product_storage();
    let started = storage.find_runs_started_by(&product, started_by).await.unwrap();
    let after = IndexReads::new(write.connection(), "probe", &["findings"]).await;
    reads.push(format!(
        "find_runs_started_by, {} runs: {}",
        started.len(),
        after.since(&before)
    ));

    let before = IndexReads::new(write.connection(), "probe", &["findings"]).await;
    let label = Canonical::new(&Json::String("Label 3".into()));
    write.product_storage().find_by_value(&product, "tag", &label).await.unwrap().unwrap();
    let after = IndexReads::new(write.connection(), "probe", &["findings"]).await;
    reads.push(format!("find_by_value: {}", after.since(&before)));

    reads
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn postgres_finds_what_memory_finds_as_records_are_found_otherwise_and_no_more() {
    with_database("findings_parity", async |options, pool| {
        migrate(&pool).await.unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
        let postgres = PgStore::new(options, PgPoolOptions::new(), Arc::clone(&registry));
        let tables = Tables::new(
            Epoch::new("ep-1").unwrap(),
            AccountTable::default(),
            MemoryProbeTables::default(),
        );
        let memory = MemoryStore::new(registry, tables).unwrap();

        let scopes = ["John Doe", "Jane Doe"].map(|name| {
            let account = AccountId::new(name).unwrap();
            ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(&account)).unwrap()
        });
        let [john, jane] = &scopes;
        let finding = |scope: &ScopeKey, type_name: &str, id: &str, finding: Option<Finding>| {
            ProbeWrite::Finding {
                scope: scope.clone(),
                type_name: type_name.into(),
                id: RecordId::named(id),
                finding,
            }
        };
        let started = |at: u64| {
            Some(Finding::OpenRun {
                started_at: EpochMs::new(at),
            })
        };
        let undated = Some(Finding::OpenRun { started_at: None });
        let value = |text: &str| Some(Finding::Value(Canonical::new(&Json::String(text.into()))));
        let batches = [
            vec![
                finding(john, "run", "run00003", started(2000)),
                finding(john, "run", "run00002", started(2001)),
                finding(john, "run", "run00001", undated.clone()),
                finding(john, "tag", "oak", value("Plan")),
                finding(john, "tag", "elm", value("Plan")),
                finding(john, "board", "b_00000002", value("Plan")),
                finding(jane, "run", "run00004", started(1000)),
                finding(jane, "tag", "ash", value("Trip")),
            ],
            vec![
                finding(john, "run", "run00001", None),
                finding(john, "run", "run00002", started(2000)),
                finding(john, "run", "run00003", started(1000)),
                finding(john, "tag", "elm", value("Trip")),
                finding(john, "board", "b_00000002", None),
                finding(jane, "run", "run00004", undated),
                finding(jane, "tag", "ash", value("Plan")),
            ],
            vec![
                finding(john, "run", "run00002", None),
                finding(john, "run", "run00002", started(1000)),
                finding(john, "run", "run00003", started(1000)),
                finding(john, "run", "run00003", None),
                finding(john, "tag", "oak", None),
                finding(jane, "run", "run00004", None),
                finding(jane, "run", "run00009", None),
            ],
        ];

        let in_memory = found_after_each(&memory, &batches, &scopes).await;
        let in_postgres = found_after_each(&postgres, &batches, &scopes).await;
        let mut read = postgres.read().await.unwrap();
        let stored = PgProbeTables::new(read.connection()).find_all().await.unwrap();

        assert_eq!(
            in_memory,
            [
                r#"open "run00001", started ["run00003"], tag "elm", board "b_00000002""#,
                r#"open "run00004", started ["run00004"], tag none, board none"#,
                r#"open "run00002", started ["run00002" "run00003"], tag "oak", board none"#,
                r#"open "run00004", started [], tag "ash", board none"#,
                r#"open "run00002", started ["run00002"], tag none, board none"#,
                r#"open none, started [], tag "ash", board none"#,
            ]
        );
        assert_eq!(in_postgres, in_memory);
        assert_eq!(stored, memory.snapshot().unwrap().product().writes());
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn the_commands_reads_walk_only_what_they_find_beside_few_large_scopes_or_thousands_of_small_ones()
 {
    let mut beside = Vec::new();
    for (name, scopes, each) in [
        ("few_large_findings", 4, 5000),
        ("many_small_findings", 4000, 5),
    ] {
        with_database(name, async |options, pool| {
            migrate(&pool).await.unwrap();
            MIGRATOR.run(&pool).await.unwrap();
            let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
            let store = PgStore::new(options, PgPoolOptions::new(), registry);

            beside.push(found_beside(&pool, &store, scopes, each).await);
        })
        .await;
    }

    let only_what_they_find = [
        "find_open_run: findings 1",
        "find_runs_started_by, 2 runs: findings 2",
        "find_by_value: findings 1",
    ];
    assert_eq!(beside, [only_what_they_find, only_what_they_find]);
}
