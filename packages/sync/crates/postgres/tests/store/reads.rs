use std::slice;
use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, AccountName, RecordId, RecordKey, ReplicaId};
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::seq::{IntentNumber, NameOrder, Seq};
use sync_postgres::store::PgStore;
use sync_server::access::Reader;
use sync_server::ports::store::{
    Account, Batch, FeedMark, FoundRows, ReadTransaction, ResultKey, ResultRepository, Revision,
    RevisionKey, RevisionRepository, RowAddress, RowRepository, ScopeHead, ScopeRepository, Store,
    StoredResult, StoredRow, TextField, WriteTransaction,
};

use crate::database::{probe_registry, probe_scope, row_write, with_store};

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_sees_one_snapshot_and_writes_nothing() {
    with_store("snapshot", async |store, _pool| {
        let head = probe_scope("John Doe");

        let mut batch = Batch::new();
        batch.put_scope(head.clone());
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut read = store.read().await.unwrap();
        let before = read.find_scopes(slice::from_ref(head.key())).await.unwrap();

        let mut batch = Batch::new();
        batch.put_scope(head.clone().with_seq(Seq::new(5).unwrap()));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let after = read.find_scopes(slice::from_ref(head.key())).await.unwrap();

        assert_eq!(before, [head]);
        assert_eq!(after, before);

        let emptied = sqlx::query("delete from sync.scopes").execute(read.connection()).await;
        let refused = emptied.unwrap_err();
        assert_eq!(
            refused.as_database_error().unwrap().code().unwrap(),
            "25006"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_keyed_read_answers_each_key_once_in_key_order_however_often_it_is_asked() {
    with_store("keyed_reads", async |store, _pool| {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = head.key().clone();
        let janes_head = probe_scope("jane doe").with_seq(Seq::new(1).unwrap());
        let janes_scope = janes_head.key().clone();

        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let digest = PayloadDigest::parse(
            "d5b8194348de7a818ba3ab769faaf60754d2b8512a0957044fa2e96c278f736d",
        )
        .unwrap();

        let big_task = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let johns_task = row_write(&registry, &scope, big_task);
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let address = RowAddress::new(scope.clone(), RecordKey::new(card.id(), id.clone()));
        let janes_task = row_write(&registry, &janes_scope, big_task);
        let janes_address = RowAddress::new(janes_scope, RecordKey::new(card.id(), id));

        let title = TextField::new(address.clone(), card.field("title").unwrap().id());
        let revision = Revision::new(
            RevisionKey::new(title.clone(), Seq::new(1).unwrap()),
            "Big task",
            Object::default(),
            EpochMs::new(1000).unwrap(),
        );

        let result_key = ResultKey::new(replica, IntentNumber::new(1).unwrap());
        let result = StoredResult::new(result_key, digest, None, 1);

        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_scope(janes_head);
        batch.put_row(johns_task.clone());
        batch.put_row(janes_task.clone());
        batch.keep_revision(revision.clone());
        batch.put_result(result.clone());
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let addresses = [janes_address.clone(), address.clone(), janes_address, address];
        let rows = write.rows().lock(&addresses).await.unwrap();
        let revision_key = revision.key().clone();
        let revisions =
            write.revisions().find(&[revision_key.clone(), revision_key]).await.unwrap();
        let results = write.results().find(&[result_key, result_key]).await.unwrap();

        assert_eq!(rows, [johns_task.stored_row().clone(), janes_task.stored_row().clone()]);
        assert_eq!(revisions, [revision]);
        assert_eq!(results, [result]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_answers_a_row_as_stored_and_only_a_decoded_read_decodes_it() {
    with_store("undecoded_reads", async |store, pool| {
        let registry = probe_registry();
        let lap = registry.type_decl("lap").unwrap();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = head.key().clone();
        let numbered_lap = r#"{"t": "lap", "id": "lap00001", "life": ["alive", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
            "f": {"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["run00001", "1200:0:r_aaaaaaaaaaaa"]}, "v": {"no": 1}, "seq": 1, "rc": 1200, "ru": 1300}"#;

        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_row(row_write(&registry, &scope, numbered_lap));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let stampless = r#"{"born":"1200:0:r_aaaaaaaaaaaa","f":{"at":[1200,"1200:0:r_aaaaaaaaaaaa"],"runId":"run00001"},"id":"lap00001","life":["alive","1300:0:r_aaaaaaaaaaaa"],"rc":1200,"ru":1300,"seq":1,"t":"lap","v":{"no":1}}"#;
        let update = "update sync.rows set wire = convert_to($1, 'UTF8'),
            hash = sha256(convert_to($1, 'UTF8')) where type = 'lap'";
        sqlx::query(update).bind(stampless).execute(&pool).await.unwrap();

        let id = RecordId::new(&Json::String("lap00001".into())).unwrap();
        let address = RowAddress::new(scope.clone(), RecordKey::new(lap.id(), id));
        let run_id = RecordId::new(&Json::String("run00001".into())).unwrap();
        let run = RecordKey::new(registry.type_id("run").unwrap(), run_id);
        let run = RowAddress::new(scope.clone(), run);
        let mut write = store.maintain().await.unwrap();
        let locked = write.rows().lock(slice::from_ref(&address)).await.unwrap();
        let children = write.rows().find_children(slice::from_ref(&run), lap.id()).await.unwrap();

        let mut read = store.read().await.unwrap();
        let decoded = read.find_rows(&scope, lap).await.unwrap_err();

        let john = AccountId::new("John Doe").unwrap();
        let children = children.read_by(Reader::new(Some(&john)));
        let answered: Vec<&str> =
            locked.iter().chain(&children).map(|row| row.wire().as_str()).collect();
        assert_eq!(answered, [stampless, stampless]);
        assert_eq!(
            decoded.to_string(),
            r#"fault: the stored lap row "lap00001" in acct:John Doe/probe is no lap record: f.runId: a string is not a register [value, stamp]"#
        );
    })
    .await;
}

// Read whole and merged, from rows written last key first, only the statement orders an answer.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_answers_what_it_is_asked_and_no_more_in_key_order_however_its_tables_are_read() {
    with_store("scanned_reads", async |indexed, pool| {
        let registry = probe_registry();
        let options = pool.connect_options().as_ref().clone().options([
            ("enable_indexscan", "off"),
            ("enable_indexonlyscan", "off"),
            ("enable_bitmapscan", "off"),
            ("enable_nestloop", "off"),
            ("enable_hashjoin", "off"),
        ]);
        let one_connection = PgPoolOptions::new().max_connections(1);
        let store = PgStore::new(options, one_connection, Arc::clone(&registry));

        let names = ["John Doe", "jane doe"];
        let scopes = names.map(|name| probe_scope(name).with_seq(Seq::new(1).unwrap()));
        let accounts = names.map(|name| AccountId::new(name).unwrap());
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let digest = PayloadDigest::parse(
            "d5b8194348de7a818ba3ab769faaf60754d2b8512a0957044fa2e96c278f736d",
        )
        .unwrap();
        let type_id = |name: &str| registry.type_id(name).unwrap();
        let record_id = |id: &str| RecordId::new(&Json::String(id.into())).unwrap();
        let address = |head: &ScopeHead, type_name: &str, id: &str| {
            let key = RecordKey::new(type_id(type_name), record_id(id));
            RowAddress::new(head.key().clone(), key)
        };

        let title = registry.type_decl("card").unwrap().field("title").unwrap().id();
        let revision_key = |head: &ScopeHead, rev: u64| {
            let field = TextField::new(address(head, "card", "card0001"), title);
            RevisionKey::new(field, Seq::new(rev).unwrap())
        };
        let result_key = |n: u64| ResultKey::new(replica, IntentNumber::new(n).unwrap());

        for (head, account) in scopes.iter().zip(&accounts).rev() {
            let mut batch = Batch::new();
            batch.put_scope(head.clone());
            let mut write = indexed.maintain().await.unwrap();
            write.accounts().put(&[Account::new(account.clone(), AccountName::new("John Doe").unwrap(), NameOrder::ZERO)]).await.unwrap();
            write.commit(batch).await.unwrap();
        }

        for n in [3, 2, 1] {
            for head in scopes.iter().rev() {
                let mut batch = Batch::new();
                for (type_name, field) in [
                    ("run", r#""startedAt": [1000, "1000:0:srv"]"#),
                    ("lap", r#""at": [1000, "1000:0:r_aaaaaaaaaaaa"], "runId": ["run00002", "1000:0:r_aaaaaaaaaaaa"]"#),
                    ("card", r#""title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]"#),
                ] {
                    let row = format!(
                        r#"{{"t": "{type_name}", "id": "{type_name:0<7}{n}", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                            "born": "1000:0:r_aaaaaaaaaaaa", "f": {{{field}}}, "seq": 1, "rc": 1000, "ru": 1000}}"#
                    );
                    batch.put_row(row_write(&registry, head.key(), &row));
                }

                batch.keep_revision(Revision::new(
                    revision_key(head, n),
                    "Big task",
                    Object::default(),
                    EpochMs::new(1000).unwrap(),
                ));
                batch.put_result(StoredResult::new(result_key(n), digest, None, 1));

                indexed.maintain().await.unwrap().commit(batch).await.unwrap();
            }
        }

        let described = |address: &RowAddress| {
            let key = address.key();
            let type_name = registry.type_decl_by_id(key.type_id()).name();
            format!("{} {type_name} {}", address.scope(), key.id().canonical().as_str())
        };
        let placed = |rows: &[StoredRow]| -> Vec<String> {
            rows.iter().map(|row| described(row.address())).collect()
        };
        let told = |found: FoundRows| -> Vec<String> {
            let readers = accounts.iter().map(|account| Reader::new(Some(account)));
            readers.flat_map(|reader| placed(&found.clone().read_by(reader))).collect()
        };
        let asked = [
            address(&scopes[1], "run", "run00002"),
            address(&scopes[0], "run", "run00002"),
            address(&scopes[0], "card", "card0003"),
            address(&scopes[0], "card", "card0001"),
        ];
        let asked_in_order = [
            r#"acct:John Doe/probe card "card0001""#,
            r#"acct:John Doe/probe card "card0003""#,
            r#"acct:John Doe/probe run "run00002""#,
            r#"acct:jane doe/probe run "run00002""#,
        ];

        let mut write = store.maintain().await.unwrap();
        let heads = write.scopes().find(&[scopes[1].key().clone(), scopes[0].key().clone()]).await;
        assert_eq!(heads.unwrap(), scopes);

        assert_eq!(told(write.rows().find(&asked).await.unwrap()), asked_in_order);
        assert_eq!(placed(&write.rows().lock(&asked).await.unwrap()), asked_in_order);

        assert_eq!(
            told(write.rows().find_children(&asked, type_id("lap")).await.unwrap()),
            [
                r#"acct:John Doe/probe lap "lap00001""#,
                r#"acct:John Doe/probe lap "lap00002""#,
                r#"acct:John Doe/probe lap "lap00003""#,
                r#"acct:jane doe/probe lap "lap00001""#,
                r#"acct:jane doe/probe lap "lap00002""#,
                r#"acct:jane doe/probe lap "lap00003""#,
            ]
        );
        assert_eq!(
            told(write.rows().find_alive(scopes[1].key()).await.unwrap()),
            [
                r#"acct:jane doe/probe card "card0001""#,
                r#"acct:jane doe/probe card "card0002""#,
                r#"acct:jane doe/probe card "card0003""#,
                r#"acct:jane doe/probe lap "lap00001""#,
                r#"acct:jane doe/probe lap "lap00002""#,
                r#"acct:jane doe/probe lap "lap00003""#,
                r#"acct:jane doe/probe run "run00001""#,
                r#"acct:jane doe/probe run "run00002""#,
                r#"acct:jane doe/probe run "run00003""#,
            ]
        );

        let ids = [asked[1].key().clone(), asked[3].key().clone()];
        let holders = write.rows().find_holders(&ids).await.unwrap();
        let holders: Vec<String> = holders.iter().map(described).collect();
        assert_eq!(
            holders,
            [
                r#"acct:John Doe/probe card "card0001""#,
                r#"acct:jane doe/probe card "card0001""#,
                r#"acct:John Doe/probe run "run00002""#,
                r#"acct:jane doe/probe run "run00002""#,
            ]
        );

        let keys = [(1, 1), (0, 3), (0, 1)].map(|(at, rev)| revision_key(&scopes[at], rev));
        let kept = write.revisions().find(&keys).await.unwrap();
        let kept: Vec<String> = kept
            .iter()
            .map(|revision| {
                let key = revision.key();
                format!("{} {}", key.field().row().scope(), key.rev().get())
            })
            .collect();
        assert_eq!(
            kept,
            ["acct:John Doe/probe 1", "acct:John Doe/probe 3", "acct:jane doe/probe 1"]
        );

        let results = write.results().find(&[result_key(3), result_key(1)]).await.unwrap();
        let results: Vec<u64> = results.iter().map(|result| result.key().n().get()).collect();
        assert_eq!(results, [1, 3]);
        write.rollback().await.unwrap();

        let mut read = store.read().await.unwrap();
        let found = read.find_accounts(&[accounts[1].clone(), accounts[0].clone()]).await.unwrap();
        let found: Vec<&str> = found.iter().map(|account| account.id().as_str()).collect();
        assert_eq!(found, names);

        let lap = registry.type_decl("lap").unwrap();
        let laps = read.find_rows(scopes[0].key(), lap).await.unwrap();
        let laps: Vec<&str> = laps.iter().map(|row| row.id().canonical().as_str()).collect();
        assert_eq!(laps, [r#""lap00001""#, r#""lap00002""#, r#""lap00003""#]);

        let ids = ["lap00003", "lap00001"].map(record_id);
        let laps = read.find_rows_by_ids(scopes[0].key(), lap, &ids).await.unwrap();
        let laps: Vec<&str> = laps.iter().map(|row| row.id().canonical().as_str()).collect();
        assert_eq!(laps, [r#""lap00001""#, r#""lap00003""#]);

        let start = FeedMark::new(Seq::ZERO, None);
        let page = read.read_live_page(scopes[0].key(), &start, ByteCount::new(1_000_000)).await;
        let page = Json::parse(format!("[{}]", page.unwrap().wire()).as_bytes()).unwrap();
        let sent = page.as_array().unwrap().iter().map(|row| row.get("id")?.as_str());
        let sent: Option<Vec<&str>> = sent.collect();
        assert_eq!(
            sent.unwrap(),
            [
                "card0001", "card0002", "card0003", "lap00001", "lap00002", "lap00003", "run00001",
                "run00002", "run00003",
            ]
        );

        drop(read);
        store.pool().close().await;
    })
    .await;
}

// A lock and a page hand over any text its hash proves; a read that decodes it says what is wrong.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_proven_text_that_is_no_record_of_its_row_is_a_fault_where_it_is_decoded() {
    with_store("damaged_rows", async |store, pool| {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = head.key().clone();
        let original_card = r#"{"t": "card", "id": "card0001", "life": ["alive", "1200:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1200:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1200, "ru": 1200}"#;

        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_row(row_write(&registry, &scope, original_card));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let address = RowAddress::new(scope.clone(), RecordKey::new(card.id(), id));
        let start = FeedMark::new(Seq::ZERO, None);
        let budget = ByteCount::new(4_096);
        let read_stored = async |id: &[u8], wire: &[u8]| {
            let stored = "update sync.rows set id = $1, wire = $2, hash = sha256($2)";
            sqlx::query(stored).bind(id).bind(wire).execute(&pool).await.unwrap();

            let mut write = store.maintain().await.unwrap();
            let locked = write.rows().lock(slice::from_ref(&address)).await;
            write.rollback().await.unwrap();
            let mut read = store.read().await.unwrap();
            let page = read.read_live_page(&scope, &start, budget).await;
            let mut read = store.read().await.unwrap();
            let decoded = read.find_rows(&scope, card).await;

            let locked = locked.map(|rows| {
                let wires: Vec<&str> = rows.iter().map(|row| row.wire().as_str()).collect();
                wires.join(", ")
            });
            let decoded = decoded.map(|rows| format!("{} rows", rows.len()));
            [
                locked.unwrap_or_else(|fault| fault.to_string()),
                page.map_or_else(|fault| fault.to_string(), |page| page.wire().to_owned()),
                decoded.unwrap_or_else(|fault| fault.to_string()),
            ]
        };

        let id = br#""card0001""#;
        let spaced = r#"{"t": "card", "id": "card0001", "life": ["alive", "1200:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1200, "ru": 1200}"#;
        assert_eq!(read_stored(id, spaced.as_bytes()).await, [spaced, spaced, "1 rows"]);

        let cut_short = r#"{"born":"1200:0:r_aaaa"#;
        assert_eq!(
            read_stored(id, cut_short.as_bytes()).await,
            [
                cut_short,
                cut_short,
                r#"fault: the stored card row "card0001" in acct:John Doe/probe is not JSON: the string opened at byte 8 never closes"#,
            ]
        );

        let another_card = r#"{"born":"1200:0:r_aaaaaaaaaaaa","id":"card0002","life":["alive","1200:0:r_aaaaaaaaaaaa"],"seq":1,"t":"card"}"#;
        assert_eq!(
            read_stored(id, another_card.as_bytes()).await,
            [
                another_card,
                another_card,
                r#"fault: the stored card row "card0001" in acct:John Doe/probe names another record: t "card", id "card0002""#,
            ]
        );

        let a_run = r#"{"born":"1200:0:r_aaaaaaaaaaaa","id":"card0001","life":["alive","1200:0:r_aaaaaaaaaaaa"],"seq":1,"t":"run"}"#;
        assert_eq!(
            read_stored(id, a_run.as_bytes()).await,
            [
                a_run,
                a_run,
                r#"fault: the stored card row "card0001" in acct:John Doe/probe names another record: t "run", id "card0001""#,
            ]
        );

        let no_text = r#"fault: the stored card row "card0001" in acct:John Doe/probe holds a wire that is not JSON: the text is not UTF-8 from byte 0"#;
        assert_eq!(read_stored(id, b"\xff\xfe").await, [no_text; 3]);

        let another_spelling = br#""card000\u0031""#;
        let misspelled = r#"fault: postgres: sync.rows.id holds "card000\u0031", not a record id in its canonical form"#;
        assert_eq!(
            read_stored(another_spelling, spaced.as_bytes()).await,
            ["", misspelled, misspelled]
        );
    })
    .await;
}

// D-18 bounds what a store's epoch can be, so one outside it is a fault where it is read, never an epoch.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_epoch_past_d18_is_a_fault_where_the_store_reads_it() {
    with_store("epoch_past_d18", async |store, pool| {
        let read_epoch = async |stored: &str| {
            let put = "insert into sync.meta (epoch) values ($1)
                       on conflict (singleton) do update set epoch = excluded.epoch";
            sqlx::query(put).bind(stored).execute(&pool).await.unwrap();

            let mut read = store.read().await.unwrap();
            let epoch = read.find_epoch().await;
            epoch.map_or_else(|fault| fault.to_string(), |epoch| epoch.as_str().to_owned())
        };

        let widest = "Epoch one, written sixty-four bytes long: the most D-18 lets it.";
        let longer = "Epoch one, written sixty-five bytes long: one past what D-18 lets";
        let read = [
            read_epoch(widest).await,
            read_epoch("").await,
            read_epoch(longer).await,
            read_epoch("Epoch\u{1}one").await,
        ];

        assert_eq!(
            read,
            [
                widest,
                "fault: postgres: sync.meta.epoch holds no epoch: an empty text is no epoch",
                "fault: postgres: sync.meta.epoch holds no epoch: an epoch of 65 bytes is longer than 64",
                "fault: postgres: sync.meta.epoch holds no epoch: an epoch holds U+0001, which jcs escapes",
            ]
        );
    })
    .await;
}
