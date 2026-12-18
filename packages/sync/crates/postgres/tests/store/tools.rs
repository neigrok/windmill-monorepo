use std::path::PathBuf;
use std::process::{self, Command};
use std::{env, fs};

use sqlx::{ConnectOptions, Executor, PgPool};
use sync_conformance::relay::{Break, Relay};
use sync_core::id::{AccountId, TreeId};
use sync_core::json::Json;
use sync_core::seq::Seq;
use sync_core::stamp::{ServerStamp, Stamp};
use sync_postgres::claims::{PgClaims, ServiceClaim};
use sync_postgres::meta::PgMeta;
use sync_postgres::rows::{PgRows, RowMark};
use sync_postgres::scopes::PgScopes;
use sync_postgres::store::PgStore;
use sync_postgres::tools::audit_digests::DigestAudit;
use sync_server::errors::OpenError;
use sync_server::ports::store::{Batch, Epoch, RowWrite, ScopeHead, Store, WriteTransaction};

use crate::database::{probe_scope, row_write, wait_for_lock_waiters, with_store};
use crate::measured::IndexReads;

// The probe as the one product of a composition, in a directory of its own.
fn composition(name: &str) -> PathBuf {
    let directory = env::temp_dir().join(format!("sync_pg_test_{name}_{}", process::id()));
    fs::create_dir_all(&directory).unwrap();

    let registry = include_str!("../../../../../api-contract/sync/probe.registry.json");
    fs::write(directory.join("probe.registry.json"), registry).unwrap();
    let composition = r#"{"composition": "probe", "registries": ["probe.registry.json"]}"#;
    fs::write(directory.join("composition.json"), composition).unwrap();
    directory
}

// A tool run as its operator runs it: the lines of its output, those of its errors and its exit code. It runs
// on a thread of its own, so a relay of the test's can carry its connection meanwhile.
async fn run(tool: &str, pool: Option<&PgPool>, arguments: &[&str]) -> Vec<String> {
    let mut command = Command::new(tool);
    command.args(arguments).env_remove("DATABASE_URL");
    if let Some(pool) = pool {
        command.env(
            "DATABASE_URL",
            pool.connect_options().to_url_lossy().as_str(),
        );
    }

    let output = tokio::task::spawn_blocking(move || command.output()).await.unwrap().unwrap();
    let told = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
    let exit = format!("exit {}", output.status.code().unwrap());
    told.lines().map(str::to_string).chain([exit]).collect()
}

async fn epoch(pool: &PgPool) -> String {
    sqlx::query_scalar("select epoch from sync.meta").fetch_one(pool).await.unwrap()
}

// John's four cards and a day, as five admissions leave them.
async fn fill(store: &PgStore) {
    let head = probe_scope("John Doe").with_seq(Seq::new(5).unwrap());
    let key = head.key().clone();
    let cards = [
        r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#,
        r#"{"t": "card", "id": "card0002", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Small task", "2000:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 2000, "ru": 2000}"#,
        r#"{"t": "card", "id": "card0003", "life": ["alive", "3000:0:r_aaaaaaaaaaaa"], "born": "3000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Last task", "3000:0:r_aaaaaaaaaaaa"]}, "seq": 3, "rc": 3000, "ru": 3000}"#,
        r#"{"t": "card", "id": "card0004", "life": ["alive", "4000:0:r_aaaaaaaaaaaa"], "born": "4000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Next task", "4000:0:r_aaaaaaaaaaaa"]}, "seq": 4, "rc": 4000, "ru": 4000}"#,
        r#"{"t": "day", "id": "2001-01-01", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
            "f": {"score": [5, "5000:0:r_aaaaaaaaaaaa"]}, "seq": 5, "rc": 5000, "ru": 5000}"#,
    ];
    let writes = cards.map(|card| row_write(store.registry(), &key, card));
    let digest = writes.iter().filter_map(|write| write.stored_row().hash());
    let digest = digest.fold(head.digest(), |digest, hash| digest.apply(None, Some(hash)));

    let mut batch = Batch::new();
    let card = store.registry().type_id("card").unwrap();
    batch.put_scope(head.with_digest(digest).with_counter(card, 4));
    for write in writes {
        batch.put_row(write);
    }
    store.maintain().await.unwrap().commit(batch).await.unwrap();
}

// John's board with its open tree, a dead one, a card, a run with its lap, and Jane's mark over the tree.
async fn fill_tree(store: &PgStore) {
    let registry = store.registry();
    let [john, jane] = ["John Doe", "Jane Doe"].map(|name| AccountId::new(name).unwrap());
    let tree = TreeId::new("b_00000001").unwrap();
    let product = probe_scope("John Doe").with_seq(Seq::new(5).unwrap());
    let board = registry.type_id("board").unwrap();
    let governed = ScopeHead::tree(tree.clone(), john, product.key().clone(), board).unwrap();
    let overlay = ScopeHead::overlay(jane, tree).with_seq(Seq::new(1).unwrap());

    let stamped = |ms: &str| {
        let stamp = Stamp::decode(&Json::String(format!("{ms}:0:srv").into())).unwrap();
        ServerStamp::new(stamp).unwrap()
    };
    let scopes = [
        (
            product
                .with_counter(registry.type_id("card").unwrap(), 1)
                .with_server_stamp(&stamped("1000")),
            vec![
                r#"{"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {"parent": [null, "1000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000}"#,
                r#"{"t": "board", "id": "b_00000002", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "seq": 5, "rc": 1000, "ru": 5000}"#,
                r#"{"t": "card", "id": "card0001", "life": ["alive", "4000:0:r_aaaaaaaaaaaa"], "born": "4000:0:r_aaaaaaaaaaaa",
                    "f": {"title": ["Big task", "4000:0:r_aaaaaaaaaaaa"]}, "seq": 4, "rc": 4000, "ru": 4000}"#,
                r#"{"t": "run", "id": "run00001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa",
                    "f": {"startedAt": [2000, "2000:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 2000, "ru": 2000}"#,
                r#"{"t": "lap", "id": "lap00001", "life": ["alive", "3000:0:r_aaaaaaaaaaaa"], "born": "3000:0:r_aaaaaaaaaaaa",
                    "f": {"at": [3000, "3000:0:r_aaaaaaaaaaaa"], "runId": ["run00001", "3000:0:r_aaaaaaaaaaaa"]}, "v": {"no": 1},
                    "seq": 3, "rc": 3000, "ru": 3000}"#,
            ],
        ),
        (
            governed
                .with_seq(Seq::new(1).unwrap())
                .with_open(true)
                .with_server_stamp(&stamped("2000")),
            vec![
                r#"{"t": "meta", "id": "meta", "f": {"visibility": ["public", "2000:0:srv"]}, "seq": 1, "rc": 2000, "ru": 2000}"#,
            ],
        ),
        (
            overlay,
            vec![
                r#"{"t": "mark", "id": "big-task", "f": {"done": [true, "3000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 3000, "ru": 3000}"#,
            ],
        ),
    ];

    let mut batch = Batch::new();
    for (head, rows) in scopes {
        let writes = rows.iter().map(|row| row_write(registry, head.key(), row));
        let writes: Vec<RowWrite> = writes.collect();
        let digest = writes.iter().fold(head.digest(), |digest, write| {
            digest.apply(None, write.stored_row().hash())
        });
        batch.put_scope(head.with_digest(digest));
        for write in writes {
            batch.put_row(write);
        }
    }
    store.maintain().await.unwrap().commit(batch).await.unwrap();
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn sync_epoch_rotates_the_epoch_it_is_told_and_no_other() {
    with_store("rotate_tool", async |store, pool| {
        pool.execute("insert into sync.meta (epoch) values ('ep-1')").await.unwrap();
        let tool = env!("CARGO_BIN_EXE_sync-epoch");

        assert_eq!(run(tool, Some(&pool), &["rotate"]).await, ["sync-epoch: usage: DATABASE_URL=<url> sync-epoch rotate --expect <epoch>", "exit 2"]);
        assert_eq!(
            run(tool, None, &["rotate", "--expect", "ep-1"]).await,
            ["sync-epoch: DATABASE_URL is not set", "exit 2"]
        );
        assert_eq!(
            run(tool, Some(&pool), &["rotate", "--expect", "ep-2"]).await,
            ["sync-epoch: the store's epoch is ep-1, not the ep-2 expected; nothing is changed", "exit 1"]
        );
        let service = ServiceClaim::new(&store).await.unwrap();
        assert_eq!(
            run(tool, Some(&pool), &["rotate", "--expect", "ep-1"]).await,
            ["sync-epoch: a service or another tool has the store; this one runs while neither does", "exit 1"]
        );
        service.release().await.unwrap();
        assert_eq!(epoch(&pool).await, "ep-1");

        let told = run(tool, Some(&pool), &["rotate", "--expect", "ep-1"]).await;
        let rotated = epoch(&pool).await;
        assert_eq!(
            told,
            [
                format!("rotated the epoch to {rotated}"),
                "exit 0".to_string()
            ]
        );
        assert_eq!(rotated.len(), 32);
    })
    .await;
}

// The proof reads a snapshot taken once the store's lock is held, so it meets the epoch the rotation drew.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_write_that_waited_for_a_rotation_is_refused_by_the_epoch_it_drew() {
    with_store("rotated_waiter", async |store, pool| {
        pool.execute("insert into sync.meta (epoch) values ('ep-1')").await.unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let held = Epoch::new("ep-1");

        let mut rotation = pool.begin().await.unwrap();
        assert!(PgClaims::new(&mut rotation).take_for_transaction().await.unwrap());

        let waiting = store.write(&john, &held);
        let rotating = async {
            wait_for_lock_waiters(&pool, 1).await;
            let rotated = PgMeta::new(&mut rotation).rotate(&held).await.unwrap().unwrap();
            rotation.commit().await.unwrap();
            rotated
        };
        let (waited, rotated) = tokio::join!(waiting, rotating);

        let refused = match waited {
            Ok(_) => "opens".to_string(),
            Err(OpenError::Erased) => "refused as erased".to_string(),
            Err(OpenError::Store(fault)) => fault.to_string(),
        };

        let opened = store.write(&john, &rotated).await.unwrap();
        opened.rollback().await.unwrap();

        assert_eq!(
            refused,
            format!(
                "transient epoch change (the engine serves under epoch ep-1, the store holds {})",
                rotated.as_str()
            )
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn sync_digest_tells_each_scope_and_row_the_engine_would_not_have_left_so() {
    with_store("audit_tool", async |store, pool| {
        fill(&store).await;
        let tool = env!("CARGO_BIN_EXE_sync-digest");
        let directory = composition("audit_tool");
        let audit = ["audit", "--composition", directory.to_str().unwrap()];
        let nowhere = ["audit", "--composition", "nowhere"];

        assert_eq!(run(tool, Some(&pool), &audit).await, ["audited 1 scopes, 5 rows: 0 findings", "exit 0"]);
        assert_eq!(run(tool, Some(&pool), &nowhere).await, ["sync-digest: nowhere/composition.json cannot be read: entity not found", "exit 2"]);

        // A card under the hash of its new text, one under the hash of its old, one that is no record, one
        // whose text is not canonical, and a day past its scope's head.
        pool.execute(
            r#"update sync.rows set wire = replace(wire::text, encode('Big', 'hex'), encode('Bad', 'hex'))::bytea
               where convert_from(id, 'UTF8') = '"card0001"';
               update sync.rows set wire = replace(wire::text, encode('Small', 'hex'), encode('Short', 'hex'))::bytea
               where convert_from(id, 'UTF8') = '"card0002"';
               update sync.rows set wire = '{}' where convert_from(id, 'UTF8') = '"card0003"';
               update sync.rows set wire = wire || ' ' where convert_from(id, 'UTF8') = '"card0004"';
               update sync.rows set hash = sha256(wire) where convert_from(id, 'UTF8') <> '"card0002"';
               update sync.scopes set seq = 4"#,
        )
        .await
        .unwrap();
        assert_eq!(run(tool, Some(&pool), &audit).await, [r#"acct:John Doe/probe card "card0002": fault: the stored card row "card0002" in acct:John Doe/probe holds a wire that is not the text its hash was kept for: it hashes to 2ddb194a871d0ca2240eb7c928afd1a0a0a0bfa9b4c42355b549933b87d7be03, not fe0dc8c8868d809a4aa238ee2cf14ed1386408ee0e6740eaaeac3724e3a47065"#, r#"acct:John Doe/probe card "card0003": fault: the stored card row "card0003" in acct:John Doe/probe names another record: t absent, id absent"#, r#"acct:John Doe/probe card "card0004": the engine reads it and would write it otherwise"#, r#"acct:John Doe/probe day "2001-01-01": its seq is 5, past its head's 4"#, "acct:John Doe/probe: its digest is df5935077822681d5e615509223077cff4eed3f12c38ea55db459c5550eb8f22, its alive rows sum to 173e504c8f91cf7204a5cd0647936ffab5593171cd12d728b088e3352a717e9a", "audited 1 scopes, 5 rows: 5 findings", "sync-digest: the store is not as the engine would have left it: 5 findings", "exit 1"]);

        pool.execute(r#"update sync.scopes set counters = '{"widget": 1}'"#).await.unwrap();
        assert_eq!(run(tool, Some(&pool), &audit).await, [r#"acct:John Doe/probe card "card0002": fault: the stored card row "card0002" in acct:John Doe/probe holds a wire that is not the text its hash was kept for: it hashes to 2ddb194a871d0ca2240eb7c928afd1a0a0a0bfa9b4c42355b549933b87d7be03, not fe0dc8c8868d809a4aa238ee2cf14ed1386408ee0e6740eaaeac3724e3a47065"#, r#"acct:John Doe/probe card "card0003": fault: the stored card row "card0003" in acct:John Doe/probe names another record: t absent, id absent"#, r#"acct:John Doe/probe card "card0004": the engine reads it and would write it otherwise"#, r#"acct:John Doe/probe: fault: postgres: sync.scopes.counters holds "widget", a type the registry does not declare"#, "audited 1 scopes, 5 rows: 4 findings", "sync-digest: the store is not as the engine would have left it: 4 findings", "exit 1"]);

        // The audit's fifth statement, which asks for the scopes past the only one, runs out of time: what was found is
        // told, then the fault.
        let relay = Relay::new(&pool.connect_options()).await.unwrap();
        let relayed = PgPool::connect_lazy_with(relay.options().clone());
        relay.break_at(5, Break::Failed("57014"));
        assert_eq!(run(tool, Some(&relayed), &audit).await, [r#"acct:John Doe/probe card "card0002": fault: the stored card row "card0002" in acct:John Doe/probe holds a wire that is not the text its hash was kept for: it hashes to 2ddb194a871d0ca2240eb7c928afd1a0a0a0bfa9b4c42355b549933b87d7be03, not fe0dc8c8868d809a4aa238ee2cf14ed1386408ee0e6740eaaeac3724e3a47065"#, r#"acct:John Doe/probe card "card0003": fault: the stored card row "card0003" in acct:John Doe/probe names another record: t absent, id absent"#, r#"acct:John Doe/probe card "card0004": the engine reads it and would write it otherwise"#, r#"acct:John Doe/probe: fault: postgres: sync.scopes.counters holds "widget", a type the registry does not declare"#, "audited 1 scopes, 5 rows before the fault: 4 findings", "sync-digest: fault: statement timeout (postgres: 57014 a statement broken on its way)", "exit 2"]);
        fs::remove_dir_all(directory).unwrap();
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn sync_digest_holds_each_head_and_each_derived_column_against_the_rows() {
    with_store("audit_heads", async |store, pool| {
        fill_tree(&store).await;
        pool.execute("create table kept_scopes as table sync.scopes; create table kept_rows as table sync.rows")
            .await
            .unwrap();
        let damages = [
            "update sync.scopes set seq = seq",
            "update sync.scopes set open = false where kind = 'tree'",
            "update sync.scopes set open = true where kind = 'overlay'",
            "update sync.scopes set counters = '{}'",
            r#"update sync.scopes set counters = '{"card": 1, "run": 3}' where kind = 'product'"#,
            "update sync.scopes set clock_ms = 999 where kind = 'product'",
            "update sync.scopes set owner = 'Jane Doe' where kind = 'product'",
            "update sync.scopes set owner = 'Jane Doe' where kind = 'tree'",
            "update sync.scopes set owner = 'John Doe' where kind = 'overlay'",
            "update sync.scopes set tree = 'b_00000002' where kind <> 'product'",
            "update sync.scopes set governor_scope = 'acct:Jane Doe/probe' where kind = 'tree'",
            "update sync.scopes set governor_type = 'card' where kind = 'tree'",
            "update sync.scopes set kind = 'overlay', governor_scope = null, governor_type = null where kind = 'tree'",
            "update sync.rows set visible = not visible where type in ('mark', 'meta')",
            "update sync.rows set boot = not boot where state = 'dead'",
            "update sync.rows set parent = null where type = 'lap'",
            "update sync.rows set wire = '{}' where type = 'meta'; update sync.scopes set open = false where kind = 'tree'",
        ];

        // Nothing, and a count of a type without a cap, which nobody reads, are no damage.
        let mut told = Vec::new();
        for damage in damages {
            pool.execute(damage).await.unwrap();
            let mut audit = DigestAudit::new(&store).await.unwrap();
            while audit.next().await.unwrap() {}
            told.push(audit.findings().to_string());

            pool.execute(
                "update sync.scopes s set (kind, owner, tree, governor_scope, governor_type, counters, open, clock_ms)
                   = (select k.kind, k.owner, k.tree, k.governor_scope, k.governor_type, k.counters, k.open, k.clock_ms
                      from kept_scopes k where k.id = s.id);
                 update sync.rows r set (wire, boot, visible, parent)
                   = (select k.wire, k.boot, k.visible, k.parent from kept_rows k
                      where k.scope_id = r.scope_id and k.type = r.type and k.id = r.id)",
            )
            .await
            .unwrap();
        }

        assert_eq!(
            told,
            [
                "",
                "tree:b_00000001: open is false, where what it holds makes it true\n",
                "acct:Jane Doe/overlay/b_00000001: open is true, where what it holds makes it false\n",
                "acct:John Doe/probe: its counter of card is 0, it holds 1 alive\n",
                "",
                "acct:John Doe/probe: its clock is 999, behind the server's stamp at 1000 it holds\n",
                "acct:John Doe/probe: fault: postgres: sync.scopes.owner holds Jane Doe, where its key names John Doe\n",
                "tree:b_00000001: fault: postgres: sync.scopes.governor_scope holds acct:John Doe/probe, where its owner Jane Doe makes it acct:Jane Doe/probe\n",
                "acct:Jane Doe/overlay/b_00000001: fault: postgres: sync.scopes.owner holds John Doe, where its key names Jane Doe\n",
                "acct:Jane Doe/overlay/b_00000001: fault: postgres: sync.scopes.tree holds b_00000002, where its key names b_00000001\n\
                 tree:b_00000001: fault: postgres: sync.scopes.tree holds b_00000002, where its key names b_00000001\n",
                "tree:b_00000001: fault: postgres: sync.scopes.governor_scope holds acct:Jane Doe/probe, where its owner John Doe makes it acct:John Doe/probe\n",
                "tree:b_00000001: fault: postgres: sync.scopes.governor_type holds card, where the registry's governor makes it board\n",
                "tree:b_00000001: fault: postgres: sync.scopes.kind holds overlay, where its key names tree\n",
                "acct:Jane Doe/overlay/b_00000001 mark \"big-task\": its visible is not what its record makes it\n\
                 tree:b_00000001 meta \"meta\": its visible is not what its record makes it\n",
                "acct:John Doe/probe board \"b_00000002\": its boot is not what its record makes it\n",
                "acct:John Doe/probe lap \"lap00001\": its parent is not what its record makes it\n",
                "tree:b_00000001 meta \"meta\": fault: the stored meta row \"meta\" in tree:b_00000001 holds a wire that is not the text its hash was kept for: it hashes to 44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a, not 4ab9f7fe5fce284d8cea4266cca043eb6c9cb3e4e8238ca9dd3f3937481433b5\n",
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn sync_visibility_derives_every_flag_anew_but_those_of_rows_it_cannot_read() {
    with_store("rebuild_tool", async |store, pool| {
        pool.execute("insert into sync.meta (epoch) values ('ep-1')").await.unwrap();
        fill(&store).await;
        pool.execute("update sync.rows set visible = false where type = 'card'").await.unwrap();
        let tool = env!("CARGO_BIN_EXE_sync-visibility");
        let directory = composition("rebuild_tool");
        let rebuild = ["rebuild", "--composition", directory.to_str().unwrap()];

        assert_eq!(run(tool, Some(&pool), &["rebuild"]).await, ["sync-visibility: usage: DATABASE_URL=<url> sync-visibility rebuild --composition <directory>", "exit 2"]);
        assert_eq!(run(tool, Some(&pool), &rebuild).await, [r#"card by "alive", where the store's rule is none on record"#, r#"day by "alive", where the store's rule is none on record"#, "read 5 rows, changed 4 flags", "exit 0"]);
        assert_eq!(run(tool, Some(&pool), &rebuild).await, ["read 5 rows, changed 0 flags", "exit 0"]);

        // A flag changed by hand under a rule on record, one of a row that no longer is its hash's text, and
        // every rule taken off the record.
        pool.execute(
            r#"update sync.rows set visible = false where type = 'day';
               update sync.rows set wire = wire || ' ', visible = false where convert_from(id, 'UTF8') = '"card0002"'"#,
        )
        .await
        .unwrap();
        assert_eq!(run(tool, Some(&pool), &rebuild).await, [r#"acct:John Doe/probe card "card0002": fault: the stored card row "card0002" in acct:John Doe/probe holds a wire that is not the text its hash was kept for: it hashes to 28542536acf55430bd08f0c669b655f6bae7ed5388a9af7f1977b9e75ac381dc, not fe0dc8c8868d809a4aa238ee2cf14ed1386408ee0e6740eaaeac3724e3a47065"#, "read 5 rows, changed 1 flags", "sync-visibility: 1 rows cannot be read, and each keeps the flag it had", "exit 1"]);
        pool.execute("update sync.meta set visibility = '{}'").await.unwrap();
        assert_eq!(run(tool, Some(&pool), &rebuild).await, [r#"card by "alive", where the store's rule is none on record"#, r#"day by "alive", where the store's rule is none on record"#, r#"acct:John Doe/probe card "card0002": fault: the stored card row "card0002" in acct:John Doe/probe holds a wire that is not the text its hash was kept for: it hashes to 28542536acf55430bd08f0c669b655f6bae7ed5388a9af7f1977b9e75ac381dc, not fe0dc8c8868d809a4aa238ee2cf14ed1386408ee0e6740eaaeac3724e3a47065"#, "read 5 rows, changed 0 flags", "sync-visibility: 1 rows cannot be read, and each keeps the flag it had", "exit 1"]);
        ServiceClaim::new(&store).await.unwrap().release().await.unwrap();

        let visible = "select string_agg(convert_from(id, 'UTF8'), ' ' order by id) from sync.rows where visible";
        let visible: String = sqlx::query_scalar(visible).fetch_one(&pool).await.unwrap();
        assert_eq!(visible, r#""2001-01-01" "card0001" "card0003" "card0004""#);

        // A fault after a row it cannot read: what the rebuild found is told, then the fault.
        pool.execute(
            "update sync.rows set visible = false where type = 'day';
             create function cut() returns trigger language plpgsql as $$ begin raise exception 'the rebuild is cut'; end $$;
             create trigger cut before update on sync.rows for each row execute function cut()",
        )
        .await
        .unwrap();
        assert_eq!(run(tool, Some(&pool), &rebuild).await, [r#"acct:John Doe/probe card "card0002": fault: the stored card row "card0002" in acct:John Doe/probe holds a wire that is not the text its hash was kept for: it hashes to 28542536acf55430bd08f0c669b655f6bae7ed5388a9af7f1977b9e75ac381dc, not fe0dc8c8868d809a4aa238ee2cf14ed1386408ee0e6740eaaeac3724e3a47065"#, "read 5 rows, changed 0 flags before the fault", "sync-visibility: fault: postgres: P0001 the rebuild is cut", "exit 2"]);
        fs::remove_dir_all(directory).unwrap();
    })
    .await;
}

// A slice of the tools' walks among 6,000 scopes and 60,000 rows, its rows without statistics too, as an
// import leaves a store: the planner reads an entry or two more, at the ends of the index, and the last
// scope's rows end at the fourth of 1 MiB.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_slice_reads_no_more_than_its_bounds_whatever_the_store_holds() {
    with_store("tool_reads", async |store, pool| {
        let fill = "
            insert into sync.scopes (key, kind, owner, state, seq, counters, digest, open, clock_ms)
            select 'acct:Account ' || i || '/probe', 'product', 'Account ' || i, 'alive', 1, '{}', sha256(''), false, 0
            from generate_series(1, 6000) i;
            insert into sync.rows (scope_id, type, id, seq, state, wire, hash, rc, ru, boot, visible)
            select s.id, 'lap', convert_to(to_json('lap' || n)::text, 'UTF8'), n, 'present',
                   case when s.id = 6000 and n <= 6 then convert_to(repeat('a', 1048576), 'UTF8') else '{}' end,
                   sha256('{}'), 1, 1, true, true
            from sync.scopes s, generate_series(1, 10) n";
        pool.execute(fill).await.unwrap();

        let mut reads = Vec::new();
        for statistics in ["", "analyze"] {
            pool.execute(statistics).await.unwrap();
            let mut session = pool.begin().await.unwrap();

            for after in [RowMark::new(0, "", &[]), RowMark::new(3000, "lap", b"\"lap5\""), RowMark::new(5999, "lap", b"\"lap9\"")] {
                let before = IndexReads::new(&mut session, "sync", &["rows"]).await;
                let mut rows = PgRows::new(&mut session, store.registry());
                let slice = rows.read_slice(&after, i64::MAX).await.unwrap().len();
                let read = IndexReads::new(&mut session, "sync", &["rows"]).await;
                reads.push(format!("{slice} rows of {}", read.since(&before)));
            }

            let before = IndexReads::new(&mut session, "sync", &["rows"]).await;
            let mut rows = PgRows::new(&mut session, store.registry());
            let held = rows.find_held_types(&["card", "day", "lap"]).await.unwrap();
            let read = IndexReads::new(&mut session, "sync", &["rows"]).await;
            reads.push(format!("{held:?} of {}", read.since(&before)));

            session.rollback().await.unwrap();
        }

        let mut session = pool.begin().await.unwrap();
        let before = IndexReads::new(&mut session, "sync", &["scopes"]).await;
        let mut scopes = PgScopes::new(&mut session, store.registry());
        let heads = scopes.read_slice(0).await.unwrap();
        let read = IndexReads::new(&mut session, "sync", &["scopes"]).await;
        reads.push(format!("{} heads of {}", heads.len(), read.since(&before)));

        assert_eq!(
            reads,
            [
                "1000 rows of rows 1000",
                "1000 rows of rows 1000",
                "5 rows of rows 10",
                r#"{"lap"} of rows 1"#,
                "1000 rows of rows 1002",
                "1000 rows of rows 1001",
                "5 rows of rows 10",
                r#"{"lap"} of rows 1"#,
                "500 heads of scopes 501",
            ]
        );
    })
    .await;
}
