use std::io::BufReader;

use sqlx::{Executor, PgPool};
use sync_core::clock::EpochMs;
use sync_core::digest::{Digest, RowHash};
use sync_core::id::{AccountId, AccountName, ProductName};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::{FenceOrder, NameOrder, Seq};
use sync_postgres::claims::ServiceClaim;
use sync_postgres::import::errors::ImportError;
use sync_postgres::import::form::{HeldCounts, ImportEntry, ImportWriter, ImportedScope};
use sync_postgres::import::import_store::{ImportStore, Imported};
use sync_postgres::scope_sums::ScopeSums;
use sync_postgres::store::PgStore;
use sync_postgres::tools::audit_digests::DigestAudit;
use sync_server::errors::OpenError;
use sync_server::ports::store::{
    Account, AccountFence, AccountRepository, AccountState, Batch, Epoch, ReadTransaction,
    ScopeHead, Store, Stored, WriteTransaction,
};

use crate::database::{probe_registry, with_store};

// The line of an entry, under its text's sha256.
fn line(entry: &str) -> String {
    let entry = Canonical::new(&Json::parse(entry.as_bytes()).unwrap());
    format!("{} {}\n", RowHash::new(&entry), entry.as_str())
}

// John's cards and nothing else. The one misdated was made in the future.
fn input(cards: u64, misdated: Option<u64>) -> String {
    let mut digest = Digest::ZERO;
    let mut rows = String::new();
    for seq in 1..=cards {
        let at = match misdated {
            Some(card) if card == seq => 9_000_000,
            Some(_) | None => 1_000 + seq,
        };
        let card = format!(
            r#"{{"t": "card", "id": "card{seq:05}", "life": ["alive", "{at}:0:r_aaaaaaaaaaaa"], "born": "{at}:0:r_aaaaaaaaaaaa",
                "f": {{"title": ["Big task", "{at}:0:r_aaaaaaaaaaaa"]}}, "seq": {seq}, "rc": {at}, "ru": {at}}}"#
        );
        digest = digest.add_hash(RowHash::new(&Canonical::new(
            &Json::parse(card.as_bytes()).unwrap(),
        )));
        rows.push_str(&line(&format!(r#"{{"row": {card}}}"#)));
    }

    let account = line(r#"{"account": {"id": "John Doe", "name": "John"}}"#);
    let scope = line(&format!(
        r#"{{"scope": {{"key": "acct:John Doe/probe", "state": "alive", "seq": {cards}, "counters": {{"card": {cards}}},
            "digest": "{digest}", "open": false, "clock": 0, "rows": {cards}, "spent": 0, "revisions": 0}}}}"#
    ));
    let end = line(r#"{"end": {"accounts": 1, "scopes": 1}}"#);
    format!("{account}{scope}{rows}{end}")
}

// An import committed as its caller commits it.
async fn import(store: &PgStore, input: &str) -> Result<Imported, ImportError> {
    let import = ImportStore::new(EpochMs::new(1_000_000).unwrap());
    let write = store.maintain().await.unwrap();
    let (write, imported) = import.run(write, &mut BufReader::new(input.as_bytes())).await?;
    write.commit(Batch::new()).await.unwrap();
    Ok(imported)
}

// The store's epoch, its rules, and how many accounts, scopes, visible rows and proven hashes it has.
async fn held(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "select epoch from sync.meta union all select visibility from sync.meta
         union all select 'accounts ' || count(*) from sync.accounts
         union all select 'scopes ' || count(*) from sync.scopes
         union all select 'visible rows ' || count(*) from sync.rows where visible and hash = sha256(wire)",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_import_fills_an_empty_store_whole_or_leaves_it_as_it_was() {
    with_store("import", async |store, pool| {
        pool.execute("insert into sync.meta (epoch) values ('ep-1')").await.unwrap();
        let empty = ["ep-1", "{}", "accounts 0", "scopes 0", "visible rows 0"];

        let service = ServiceClaim::new(&store).await.unwrap();
        pool.execute("update sync.meta set visibility = '{}'").await.unwrap();
        let claimed = import(&store, &input(1, None)).await.unwrap_err().to_string();
        assert_eq!(claimed, "a service or a tool has the store; an import runs while neither does");
        service.release().await.unwrap();

        // The fault stands in the third slice, after two were written.
        let refused = import(&store, &input(2_500, Some(2_200))).await.unwrap_err().to_string();
        assert_eq!(refused, "the import has 3 faults\nline 2202, acct:John Doe/probe, card \"card02200\": its rc is at 9000000, past now, 1000000, by more than clocks differ\nline 2202, acct:John Doe/probe, card \"card02200\": its ru is at 9000000, past now, 1000000, by more than clocks differ\nline 2202, acct:John Doe/probe, card \"card02200\": its stamp is at 9000000, past now, 1000000, by more than clocks differ");
        assert_eq!(held(&pool).await, empty);

        // An account told twice, which the store would refuse as it is written: the import tells it instead.
        let account = line(r#"{"account": {"id": "John Doe", "name": "John"}}"#);
        let doubled = account + &input(2_500, None);
        let refused = import(&store, &doubled).await.unwrap_err().to_string();
        assert_eq!(refused, "the import has 1 faults\nline 2: stands after John Doe, which it equals or comes before");
        assert_eq!(held(&pool).await, empty);

        let imported = import(&store, &input(2_500, None)).await.unwrap();
        let filled = held(&pool).await;
        assert_ne!(filled[0], "ep-1", "a client's cursors are of the old epoch");
        assert_eq!(filled[0], imported.epoch().as_str());
        assert_eq!(filled[1..], [r#"{"board":"alive","card":"alive","day":"alive","fact":"alive","lap":"alive","link":"alive","mark":{"set":["done","memo"]},"meta":"always","run":"alive","tag":"alive"}"#, "accounts 1", "scopes 1", "visible rows 2500"]);

        let occupied = import(&store, &input(1, None)).await.unwrap_err().to_string();
        assert_eq!(occupied, "the store holds a scope; an import fills one that holds none");
        assert_eq!(held(&pool).await, filled);
        ServiceClaim::new(&store).await.unwrap().release().await.unwrap();
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_import_keeps_another_and_a_service_out_until_it_is_committed() {
    with_store("two_imports", async |store, pool| {
        let input = input(1, None);
        let first = ImportStore::new(EpochMs::new(1_000_000).unwrap());
        let write = store.maintain().await.unwrap();
        let (write, _) = first.run(write, &mut BufReader::new(input.as_bytes())).await.unwrap();

        let second = store.maintain().await.err().unwrap().to_string();
        let service = ServiceClaim::new(&store).await.err().unwrap().to_string();
        assert_eq!(
            [second.as_str(), service.as_str()],
            [
                "transient lock timeout (postgres: 55P03 canceling statement due to lock timeout)",
                "a tool has the store to itself; a service serves it once that ends"
            ]
        );
        assert_eq!(
            held(&pool).await,
            ["accounts 0", "scopes 0", "visible rows 0"]
        );

        write.commit(Batch::new()).await.unwrap();
        let held = held(&pool).await;
        assert_eq!(held[2..], ["accounts 1", "scopes 1", "visible rows 1"]);

        // A write under way shares the store, as the import's own transaction does.
        let write = store.maintain().await.unwrap();
        let beside_it = import(&store, &input).await.unwrap_err().to_string();
        write.rollback().await.unwrap();
        let after_it = import(&store, &input).await.unwrap_err().to_string();
        assert_eq!(
            [beside_it.as_str(), after_it.as_str()],
            [
                "a service or a tool has the store; an import runs while neither does",
                "the store holds a scope; an import fills one that holds none"
            ]
        );
    })
    .await;
}

// A fence stands over John while the platform links him away: an import of his scope is refused as his erasure's is.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_import_of_an_account_the_store_fenced_is_refused_and_writes_nothing() {
    with_store("import_fenced", async |store, pool| {
        pool.execute("insert into sync.meta (epoch) values ('ep-1')").await.unwrap();
        let john = AccountId::new("John Doe").unwrap();

        let mut fence = store.maintain().await.unwrap();
        fence.accounts().lock(&john).await.unwrap();
        let mut batch = Batch::new();
        batch.put_fence(AccountFence::new(
            john.clone(),
            FenceOrder::new(1).unwrap(),
            true,
        ));
        fence.commit(batch).await.unwrap();

        let refused = import(&store, &input(3, None))
            .await
            .map(|_| "imported")
            .map_err(|error| error.to_string());
        let state = store.read().await.unwrap().find_account_state(&john).await.unwrap();

        assert_eq!(
            refused,
            Err(
                "the import has 1 faults\nline 1: account John Doe is fenced in this store"
                    .to_string()
            )
        );
        assert_eq!(
            held(&pool).await,
            ["ep-1", "{}", "accounts 0", "scopes 0", "visible rows 0"]
        );
        assert_eq!(state, AccountState::Fenced);
    })
    .await;
}

// The account stays erased with nothing of it beside its mark; its operator copies again from a source taken after.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_import_of_an_account_the_store_erased_is_refused_and_writes_nothing() {
    with_store("import_erased", async |store, pool| {
        pool.execute("insert into sync.meta (epoch) values ('ep-1')").await.unwrap();
        let john = AccountId::new("John Doe").unwrap();

        let mut erasure = store.maintain().await.unwrap();
        erasure.accounts().lock(&john).await.unwrap();
        let mut batch = Batch::new();
        batch.erase_account(john.clone());
        erasure.commit(batch).await.unwrap();

        let refused = import(&store, &input(3, None)).await.unwrap_err().to_string();
        let opened = match store.write(&john, &Epoch::new("ep-1").unwrap()).await {
            Ok(_) => "opens".to_string(),
            Err(OpenError::Erased) => "refused as erased".to_string(),
            Err(error @ (OpenError::Fenced | OpenError::Store(_))) => error.to_string(),
        };
        let state = store.read().await.unwrap().find_account_state(&john).await.unwrap();

        assert_eq!(
            refused,
            "the import has 1 faults\nline 1: account John Doe is erased in this store"
        );
        assert_eq!(
            held(&pool).await,
            ["ep-1", "{}", "accounts 0", "scopes 0", "visible rows 0"]
        );
        assert_eq!(
            (opened.as_str(), state),
            ("refused as erased", AccountState::Erased)
        );
    })
    .await;
}

// An import takes a head summed from its rows, reads back its own before it commits, and leaves none after a rollback.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_import_reads_its_own_rows_before_it_commits_and_none_after_a_rollback() {
    with_store("import_own", async |store, pool| {
        pool.execute("insert into sync.meta (epoch) values ('ep-1')").await.unwrap();
        let registry = probe_registry();

        let cards = [
            r#"{"t": "card", "id": "card00001", "life": ["alive", "1001:0:r_aaaaaaaaaaaa"], "born": "1001:0:r_aaaaaaaaaaaa",
                "f": {"title": ["Big task", "1001:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1001, "ru": 1001}"#,
            r#"{"t": "card", "id": "card00002", "life": ["alive", "1500:0:srv"], "born": "1500:0:srv",
                "f": {"title": ["Small task", "1500:0:srv"]}, "seq": 2, "rc": 1500, "ru": 1500}"#,
        ];
        let rows: Vec<Row> =
            cards.iter().map(|card| Row::decode(&registry, &Json::parse(card.as_bytes()).unwrap()).unwrap()).collect();
        let mut sums = ScopeSums::new(&registry);
        for row in &rows {
            sums.add(row.record(), row.page_form().hash());
        }
        let account = AccountId::new("John Doe").unwrap();
        let head = ScopeHead::product(account.clone(), ProductName::new("probe").unwrap()).with_seq(Seq::new(2).unwrap());
        let head = sums.summed_head(head);

        let mut writer = ImportWriter::new(Vec::new(), &registry);
        writer.write(&ImportEntry::Account(Account::new(account, AccountName::new("John").unwrap(), NameOrder::ZERO))).unwrap();
        writer.write(&ImportEntry::Scope(ImportedScope::new(head.clone(), HeldCounts::new().with_rows(2)))).unwrap();
        for row in rows {
            writer.write(&ImportEntry::Record(Stored::Row(row))).unwrap();
        }
        let text = writer.finish().unwrap();

        let write = store.maintain().await.unwrap();
        let import = ImportStore::new(EpochMs::new(1_000_000).unwrap());
        let (mut write, _) = import.run(write, &mut text.as_slice()).await.unwrap();
        let mut audit = DigestAudit::new(write.read_own());
        while audit.next().await.unwrap() {}
        let audited = (audit.scopes(), audit.rows(), audit.findings().found());
        let own_scopes = write.read_own().find_all().await.unwrap().scopes().len();
        write.rollback().await.unwrap();

        let card = registry.type_decl("card").unwrap().id();
        let digest = cards
            .iter()
            .map(|card| RowHash::new(&Canonical::new(&Json::parse(card.as_bytes()).unwrap())))
            .fold(Digest::ZERO, Digest::add_hash);
        assert_eq!((head.digest(), head.counter(card), head.clock_ms()), (digest, 2, 1_500));
        assert_eq!((audited, own_scopes), ((1, 2, 0), 1));
        assert_eq!(held(&pool).await, ["ep-1", "{}", "accounts 0", "scopes 0", "visible rows 0"]);
    })
    .await;
}
