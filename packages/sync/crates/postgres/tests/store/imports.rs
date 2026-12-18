use std::io::BufReader;

use sqlx::{Executor, PgPool};
use sync_core::clock::EpochMs;
use sync_core::digest::{Digest, RowHash};
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_postgres::claims::ServiceClaim;
use sync_postgres::import::errors::ImportError;
use sync_postgres::import::import_store::{ImportStore, Imported};
use sync_postgres::store::PgStore;
use sync_server::errors::OpenError;
use sync_server::ports::store::{
    AccountRepository, Batch, Epoch, ReadTransaction, Store, WriteTransaction,
};

use crate::database::with_store;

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

// An erasure that came before the import, of an account the import's source still holds: the import is
// refused, naming the account's line, and writes nothing, so the account stays erased and nothing of it
// comes back beside its mark. Its operator copies again from a source taken after the erasure.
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
            Err(OpenError::Store(fault)) => fault.to_string(),
        };
        let is_erased = store.read().await.unwrap().is_erased(&john).await.unwrap();

        assert_eq!(
            refused,
            "the import has 1 faults\nline 1: account John Doe is erased in this store"
        );
        assert_eq!(
            held(&pool).await,
            ["ep-1", "{}", "accounts 0", "scopes 0", "visible rows 0"]
        );
        assert_eq!((opened.as_str(), is_erased), ("refused as erased", true));
    })
    .await;
}
