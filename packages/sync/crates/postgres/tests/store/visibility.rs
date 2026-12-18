use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};
use sync_conformance::relay::Relay;
use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ProductName};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::seq::Seq;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_postgres::claims::{PgClaims, ServiceClaim};
use sync_postgres::migrate::{Migration, Migrator};
use sync_postgres::store::PgStore;
use sync_postgres::tools::rebuild_visibility::{RebuildVisibility, RebuiltVisibility};
use sync_postgres::tools::rotate_epoch::RotateEpoch;
use sync_server::actions::hello::Hello;
use sync_server::envelope::Received;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::store::{Batch, Epoch, ScopeHead, Store, WriteTransaction};

use crate::database::{probe_registry, probe_scope, row_write, with_registry_store, with_store};

// The journal, whose pages are visible while one of these fields holds a value.
fn journal(visible_when: &str) -> Arc<Registry> {
    let document = include_str!("../../../../../api-contract/sync/journal.registry.json");
    let declared = document.replace(
        "\"visibleWhen\": [\n        \"body\"\n      ]",
        &format!("\"visibleWhen\": {visible_when}"),
    );
    assert_ne!(declared, document, "a page is declared as read here");
    Arc::new(Registry::load(&Json::parse(declared.as_bytes()).unwrap()).unwrap())
}

// The same database as another service opens it, by its own registry.
fn beside(store: &PgStore, registry: &Arc<Registry>) -> PgStore {
    let options = store.pool().connect_options().as_ref().clone();
    PgStore::new(options, PgPoolOptions::new(), Arc::clone(registry))
}

// John's journal of so many days: every third page has a body, the others a mood alone. Its state is of a
// type whose rule no registry here changes.
async fn fill(store: &PgStore, days: u32) {
    let john = AccountId::new("John Doe").unwrap();
    let head = ScopeHead::product(john, ProductName::new("journal").unwrap());
    let key = head.key().clone();

    let mut batch = Batch::new();
    batch.put_scope(head.with_seq(Seq::new(u64::from(days) + 1).unwrap()));
    for day in 1..=days {
        let id = format!(
            "{:04}-{:02}-{:02}",
            2000 + day / 336,
            1 + day / 28 % 12,
            1 + day % 28
        );
        let value = match day % 3 {
            0 => {
                format!(r#""x": {{"body": {{"text": "Big day", "rev": {day}, "merged": false}}}}"#)
            }
            _ => r#""f": {"mood": [5, "1000:0:srv"]}"#.to_string(),
        };
        let page = format!(
            r#"{{"t": "page", "id": "{id}", {value}, "seq": {day}, "rc": 1000, "ru": {}}}"#,
            1000 + day
        );
        batch.put_row(row_write(store.registry(), &key, &page));
    }

    let state = format!(
        r#"{{"t": "journalState", "id": "journalState", "f": {{"scales": ["retired", "1000:0:r_aaaaaaaaaaaa"]}},
            "seq": {}, "rc": 1000, "ru": 1000}}"#,
        days + 1
    );
    batch.put_row(row_write(store.registry(), &key, &state));
    store.maintain().await.unwrap().commit(batch).await.unwrap();
}

// What hello tells John of his pages.
async fn hello(store: &PgStore) -> String {
    let now = EpochMs::new(1_000_000).unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let session = Session::new(
        SessionId::new("s_john"),
        john,
        EpochMs::new(2_000_000).unwrap(),
    );
    let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(now)));
    let credentials = credentials.with_session("john-phone", session);

    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let version = store.registry().version().to_string();
    let received = Received::new(Some(&version), &headers, b"{}");
    let hello = Hello::new(store, &credentials).run(&received, now).await.unwrap();
    let told = Json::parse(hello.body().as_str().as_bytes()).unwrap();
    let count = told.get("holdings").and_then(|held| held.get("journal")).unwrap();
    Canonical::new(count).as_str().to_string()
}

async fn recorded_rules(pool: &PgPool) -> String {
    sqlx::query_scalar("select visibility from sync.meta").fetch_one(pool).await.unwrap()
}

// Starts a service and stops it: what refused it, or that it would serve.
async fn serve(store: &PgStore) -> String {
    match ServiceClaim::new(store).await {
        Ok(claim) => {
            claim.release().await.unwrap();
            "serves".to_string()
        }
        Err(refusal) => refusal.to_string(),
    }
}

// Whether a tool takes the store whole, giving it up again at once.
async fn tool_takes(tool: &mut PgConnection) -> bool {
    let taken = PgClaims::new(tool).take().await.unwrap();
    PgClaims::new(tool).give_up().await.unwrap();
    taken
}

// Why a service does not serve pages whose flags follow another rule than its own.
fn refusal(declared: &str, recorded: &str) -> String {
    format!(
        "the store's visible flags follow other rules than this registry's, until sync-visibility rebuild has \
         run: page by {declared}, where the store's rule is {recorded}"
    )
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_service_waits_for_a_whole_rebuild_before_it_counts_by_a_new_rule() {
    with_registry_store(
        "visible_rule",
        journal(r#"["body"]"#),
        async |store, pool| {
            sqlx::query("insert into sync.meta (epoch) values ('ep-1')")
                .execute(&pool)
                .await
                .unwrap();
            let changed = beside(&store, &journal(r#"["body", "mood"]"#));
            let by_body = r#"{"set":["body"]}"#;
            let by_mood = r#"{"set":["body","mood"]}"#;

            let empty = [
                serve(&store).await,
                serve(&changed).await,
                serve(&store).await,
            ];
            assert_eq!(empty, ["serves", "serves", "serves"]);

            fill(&store, 3_000).await;
            assert_eq!(
                hello(&store).await,
                r#"{"count":1000,"lastWrittenAt":4000}"#
            );
            assert_eq!(serve(&changed).await, refusal(by_mood, by_body));

            sqlx::raw_sql(
                "create function cut() returns trigger language plpgsql as
                 $$ begin raise exception 'the rebuild is cut'; end $$;
             create trigger cut before update on sync.rows
                 for each row when (new.seq = 2500) execute function cut()",
            )
            .execute(&pool)
            .await
            .unwrap();
            let mut cut_short = RebuiltVisibility::new();
            let rebuild = RebuildVisibility::new(&changed).await.unwrap();
            let cut = rebuild.run(&mut cut_short).await.unwrap_err().to_string();
            assert_eq!(cut, "fault: postgres: P0001 the rebuild is cut");
            assert_eq!((cut_short.rows(), cut_short.changed()), (3000, 1333));
            assert_eq!(recorded_rules(&pool).await, r#"{"journalState":"always"}"#);
            assert_eq!(
                [serve(&store).await, serve(&changed).await],
                [
                    refusal(by_body, "none on record"),
                    refusal(by_mood, "none on record")
                ]
            );

            sqlx::raw_sql("drop trigger cut on sync.rows").execute(&pool).await.unwrap();
            let mut rebuilt = RebuiltVisibility::new();
            let rebuild = RebuildVisibility::new(&changed).await.unwrap();
            rebuild.run(&mut rebuilt).await.unwrap();
            assert_eq!((rebuilt.rows(), rebuilt.changed()), (3001, 667));
            assert_eq!(
                [serve(&store).await, serve(&changed).await],
                [refusal(by_body, by_mood), "serves".to_string()]
            );
            assert_eq!(
                hello(&changed).await,
                r#"{"count":3000,"lastWrittenAt":4000}"#
            );

            let mut again = RebuiltVisibility::new();
            let rebuild = RebuildVisibility::new(&changed).await.unwrap();
            rebuild.run(&mut again).await.unwrap();
            assert_eq!(
                (again.stale(), again.rows(), again.changed()),
                (&[][..], 3001, 0)
            );

            // The rules there and back over a page that is not its hash's text any more: it keeps the flag it
            // had under the rules before, and everyone else is served.
            sqlx::raw_sql("update sync.rows set wire = wire || ' ' where seq = 1")
                .execute(&pool)
                .await
                .unwrap();
            let mut over_damage = Vec::new();
            for store in [&store, &changed] {
                let before = serve(store).await;
                let mut rebuilt = RebuiltVisibility::new();
                let rebuild = RebuildVisibility::new(store).await.unwrap();
                rebuild.run(&mut rebuilt).await.unwrap();
                let after = serve(store).await;
                let unreadable = rebuilt.unreadable().found();
                over_damage.push((before, unreadable, after, hello(store).await));
            }
            assert_eq!(
                over_damage,
                [
                    (
                        refusal(by_body, by_mood),
                        1,
                        "serves".to_string(),
                        r#"{"count":1001,"lastWrittenAt":4000}"#.to_string()
                    ),
                    (
                        refusal(by_mood, by_body),
                        1,
                        "serves".to_string(),
                        r#"{"count":3000,"lastWrittenAt":4000}"#.to_string()
                    )
                ]
            );

            changed.pool().close().await;
        },
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_tool_has_the_store_alone_and_services_of_one_rule_share_it() {
    with_registry_store("claims", journal(r#"["body"]"#), async |store, pool| {
        sqlx::query("insert into sync.meta (epoch) values ('ep-1')").execute(&pool).await.unwrap();
        let expected = Epoch::new("ep-1").unwrap();

        let first = ServiceClaim::new(&store).await.unwrap();
        let second = ServiceClaim::new(&store).await.unwrap();
        let other_product = beside(&store, &probe_registry());
        let third = ServiceClaim::new(&other_product).await.unwrap();
        let changed = beside(&store, &journal(r#"["body", "mood"]"#));
        assert_eq!(
            serve(&changed).await,
            "another service serves the store by other visibility rules than this registry's; this one \
             serves it once that stops"
        );

        first.release().await.unwrap();
        second.release().await.unwrap();
        let rotated = RotateEpoch::new(&pool).run(&expected).await.unwrap_err().to_string();
        let rebuilt = RebuildVisibility::new(&store).await.err().unwrap().to_string();
        let claimed = "a service or another tool has the store; this one runs while neither does";
        assert_eq!([rotated, rebuilt], [claimed, claimed]);

        third.release().await.unwrap();
        let mut tool = pool.acquire().await.unwrap();
        sqlx::query("select pg_advisory_lock(hashtext('serve'), hashtext('sync'))")
            .execute(&mut *tool)
            .await
            .unwrap();
        let write = store.maintain().await.err().unwrap().to_string();
        assert_eq!(
            [serve(&store).await, write],
            [
                "a tool has the store to itself; a service serves it once that ends",
                "transient lock timeout (postgres: 55P03 canceling statement due to lock timeout)"
            ]
        );
        sqlx::query("select pg_advisory_unlock_all()").execute(&mut *tool).await.unwrap();

        let mut lost = ServiceClaim::new(&store).await.unwrap();
        lost.confirm().await.unwrap();
        sqlx::query(
            "select pg_terminate_backend(pid) from pg_locks where locktype = 'advisory'
                 and database = (select oid from pg_database where datname = current_database())",
        )
        .execute(&mut *tool)
        .await
        .unwrap();
        assert!(lost.confirm().await.is_err());

        // The service that lost its claim still writes, and no tool runs beside that either.
        let write = store.maintain().await.unwrap();
        let beside_it = RotateEpoch::new(&pool).run(&expected).await.unwrap_err().to_string();
        assert_eq!(beside_it, claimed);
        write.rollback().await.unwrap();
        RotateEpoch::new(&pool).run(&expected).await.unwrap();
        changed.pool().close().await;
        other_product.pool().close().await;
    })
    .await;
}

// As when the database's host is lost: the service's end of the connection stays open and hears nothing.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_claim_whose_session_does_not_answer_is_lost_within_the_lock_timeout() {
    with_store("silent_claim", async |store, pool| {
        sqlx::query("insert into sync.meta (epoch) values ('ep-1')").execute(&pool).await.unwrap();
        let relay = Relay::new(&store.pool().connect_options()).await.unwrap();
        let relayed = PgStore::new(
            relay.options().clone(),
            PgPoolOptions::new(),
            Arc::clone(store.registry()),
        );
        let mut claim = ServiceClaim::new(&relayed).await.unwrap();
        claim.confirm().await.unwrap();

        relay.fall_silent();
        let asked_at = Instant::now();
        let lost = claim.confirm().await.unwrap_err().to_string();
        let not_released = claim.release().await.unwrap_err().to_string();
        let waited = asked_at.elapsed();

        let silence = "transient connection failure (postgres: no answer within 2000 ms)";
        assert_eq!([lost, not_released], [silence, silence]);
        assert!(waited < Duration::from_secs(20), "{waited:?}");
    })
    .await;
}

// PostgreSQL ends a session some time after its client let it go, here 200 ms after. A refused or a released
// service, a rebuild and a migration give the store up before, so a tool started the moment they end has it.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_tool_started_the_moment_another_ends_has_the_store() {
    with_store("given_up", async |store, pool| {
        sqlx::query("insert into sync.meta (epoch) values ('ep-1')").execute(&pool).await.unwrap();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let big_task = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let mut batch = Batch::new();
        batch.put_row(row_write(store.registry(), head.key(), big_task));
        batch.put_scope(head);
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let relay = Relay::new(&pool.connect_options()).await.unwrap();
        relay.hold_farewells(Duration::from_millis(200));
        let relayed = PgStore::new(
            relay.options().clone(),
            PgPoolOptions::new(),
            Arc::clone(store.registry()),
        );
        let mut tool = pool.acquire().await.unwrap();
        let mut told = Vec::new();

        let refusal = ServiceClaim::new(&relayed).await.err().unwrap().to_string();
        told.push(("a refused service", tool_takes(&mut tool).await));

        let mut rebuilt = RebuiltVisibility::new();
        let rebuild = RebuildVisibility::new(&relayed).await.unwrap();
        rebuild.run(&mut rebuilt).await.unwrap();
        told.push(("a rebuild", tool_takes(&mut tool).await));

        ServiceClaim::new(&relayed).await.unwrap().release().await.unwrap();
        told.push(("a released service", tool_takes(&mut tool).await));

        let pending = Migrator::new(
            "given_up",
            const { &[Migration::new(1, "nothing", "select 1")] },
        );
        pending.run(relayed.pool()).await.unwrap();
        told.push(("a migration", tool_takes(&mut tool).await));

        let mut session = PgConnection::connect_with(relay.options()).await.unwrap();
        assert!(PgClaims::new(&mut session).take().await.unwrap());
        PgClaims::new(&mut session).give_up().await.unwrap();
        session.close().await.unwrap();
        told.push(("a session that gives up first", tool_takes(&mut tool).await));

        let mut session = PgConnection::connect_with(relay.options()).await.unwrap();
        assert!(PgClaims::new(&mut session).take().await.unwrap());
        session.close().await.unwrap();
        told.push(("a session that only closes", tool_takes(&mut tool).await));

        assert_eq!(
            refusal,
            "the store's visible flags follow other rules than this registry's, until sync-visibility rebuild has \
             run: card by \"alive\", where the store's rule is none on record"
        );
        assert_eq!(
            told,
            [
                ("a refused service", true),
                ("a rebuild", true),
                ("a released service", true),
                ("a migration", true),
                ("a session that gives up first", true),
                ("a session that only closes", false),
            ]
        );
        relayed.pool().close().await;
    })
    .await;
}
