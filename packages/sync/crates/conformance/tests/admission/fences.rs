use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_core::seq::NameOrder;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_probe::binding::ProbeBinding;
use sync_server::actions::hello::Hello;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::client::ClientAddress;
use sync_server::envelope::{Answer, Received};
use sync_server::errors::{CallError, PutAccountError, StoreFault};
use sync_server::fence::Footprint;
use sync_server::live::hub::LiveHub;
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::inverse::Inverses;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::{Commands, Elsewhere, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::{AccountState, ReadTransaction, Store};
use sync_server::runtimes::TokioRuntime;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::time::sleep;

use crate::ProbeEngine;
use crate::commands::let_go_at_a_lock_wait;
use crate::database::with_database;
use crate::erasures::naming;
use crate::pushes::{PhonePush, added_card, push};
use crate::watched::{Watch, WatchedProductStorage};

// John and Kate hold nothing but their names; Jane holds her product scope.
fn names() -> &'static str {
    r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}, "Kate Doe": {"name": "Kate Doe"}},
        "scopes": {"acct:Jane Doe/probe": {"kind": "product", "owner": "Jane Doe", "state": "alive", "seq": 1,
            "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000a2"}}}"#
}

// The account's footprint as the fence answers it, in a word.
async fn fence<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
    account: &str,
) -> String
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let account = AccountId::new(account).unwrap();
    match engine.engine().fence_account(&account).await {
        Ok(Footprint::Holds) => "holds".to_string(),
        Ok(Footprint::Empty) => "empty".to_string(),
        Err(StoreFault::Transient(_)) => "transient".to_string(),
        Err(fault) => fault.to_string(),
    }
}

async fn release<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
    account: &str,
) -> String
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let account = AccountId::new(account).unwrap();
    match engine.engine().release_fence(&account).await {
        Ok(()) => "released".to_string(),
        Err(fault) => fault.to_string(),
    }
}

async fn state<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
    account: &str,
) -> String
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let account = AccountId::new(account).unwrap();
    let mut read = engine.engine().store().read().await.unwrap();
    let state: AccountState = read.find_account_state(&account).await.unwrap();
    state.name().to_string()
}

// John's phone, signed in for a second past the engine's now.
fn johns_phone<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
) -> MemoryCredentials
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let server_now = engine.engine().clock().server_now();
    let john = AccountId::new("John Doe").unwrap();
    let expires_at = EpochMs::new(server_now.get() + 1_000).unwrap();
    let session = Session::new(SessionId::new("s_john"), john, expires_at);
    let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(server_now)));
    credentials.with_session("john-phone", session)
}

// An answer as `<status> <as>` when it serves an account, else `<status> <error>`.
fn told(answer: &Answer) -> String {
    let body = Json::parse(answer.body().as_str().as_bytes()).unwrap();
    let served = body.get("as").and_then(Json::as_str);
    let told = served.or_else(|| body.get("error").and_then(Json::as_str)).unwrap();
    format!("{} {told}", answer.status().get())
}

async fn hello<S, R, C, I, E, P, Rt>(engine: &ProbeEngine<S, R, C, I, E, P, Rt>) -> String
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let engine_now = engine.engine().clock().server_now();
    let credentials = johns_phone(engine);
    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let version = engine.engine().binding().registry().version().to_string();
    let received = Received::new(Some(&version), &headers, b"{}");

    let hello = Hello::new(engine.engine().store(), &credentials);
    let answer = hello.run(&received, engine_now).await.unwrap();
    told(&answer)
}

// John's phone opening a live socket: `open`, or the refusal it is answered.
async fn upgrade<S, R, C, I, E, P, Rt>(engine: &ProbeEngine<S, R, C, I, E, P, Rt>) -> String
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let engine_now = engine.engine().clock().server_now();
    let credentials = johns_phone(engine);
    let hub = Arc::new(LiveHub::new(Arc::new(MemoryClock::new(engine_now))));
    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let version = engine.engine().binding().registry().version().to_string();
    let received = Received::new(Some(&version), &headers, &[]);
    let nearby = ClientAddress::new(Ipv4Addr::new(192, 0, 2, 10).into());

    let open_live = OpenLive::new(engine.engine().store(), &credentials, &hub);
    match open_live.run(&received, nearby, engine_now).await.unwrap() {
        Upgrade::Open(..) => "open".to_string(),
        Upgrade::Refused(answer) => told(&answer),
    }
}

// John's call scoring a day: `ok`, or why it was not answered.
async fn call<S, R, C, I, E, P, Rt>(engine: &ProbeEngine<S, R, C, I, E, P, Rt>) -> String
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let john = AccountId::new("John Doe").unwrap();
    let day = r#"{"scope": "self/probe", "d": [{"t": "day", "id": "2001-01-01", "life": ["alive", null],
        "f": {"score": [5, null]}}]}"#;
    let day = Json::parse(day.as_bytes()).unwrap();
    let args = Json::parse(b"{}").unwrap();
    let admits = InOrder::new(FixedIntent::new(&day));

    match engine.engine().call(&john, Some("John's request"), "score", &args, &admits).await {
        Ok(answer) => answer.to_json().get("s").and_then(Json::as_str).unwrap().to_string(),
        Err(CallError::Fenced) => "fenced".to_string(),
        Err(error @ (CallError::Transient(_) | CallError::Unrecorded { .. })) => error.to_string(),
    }
}

async fn rename<S, R, C, I, E, P, Rt>(engine: &ProbeEngine<S, R, C, I, E, P, Rt>) -> String
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let john = AccountId::new("John Doe").unwrap();
    let order = NameOrder::new(2).unwrap();
    match engine.engine().put_account(&john, "Johnny Doe", order).await {
        Ok(_) => "renamed".to_string(),
        Err(PutAccountError::Fenced) => "refused as fenced".to_string(),
        Err(error) => error.to_string(),
    }
}

// Every act on John while his fence stands, after its release, and Kate's fence ended by her erasure.
async fn fenced_and_released<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
) -> Vec<(&'static str, String)>
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let card = PhonePush::new(1, 1..=1, added_card).body();
    let kate = AccountId::new("Kate Doe").unwrap();

    let mut told = vec![
        ("Jane's fence", fence(engine, "Jane Doe").await),
        ("John's fence", fence(engine, "John Doe").await),
        ("John's fence again", fence(engine, "John Doe").await),
        ("John's account", state(engine, "John Doe").await),
    ];

    told.extend([
        ("John's push", push(engine, &card).await),
        ("John's hello", hello(engine).await),
        ("John's socket", upgrade(engine).await),
        ("John's call", call(engine).await),
        ("John's rename", rename(engine).await),
    ]);

    told.extend([
        ("John's release", release(engine, "John Doe").await),
        ("John's release again", release(engine, "John Doe").await),
        ("John's account", state(engine, "John Doe").await),
        ("John's push", push(engine, &card).await),
        ("John's hello", hello(engine).await),
        ("John's socket", upgrade(engine).await),
        ("John's fence", fence(engine, "John Doe").await),
    ]);

    told.push(("Kate's fence", fence(engine, "Kate Doe").await));
    let erased = engine.engine().erase_account(&kate).await.map(|_removals| "erased");
    told.extend([
        ("Kate's erasure", erased.unwrap().to_string()),
        ("Kate's account", state(engine, "Kate Doe").await),
        ("Kate's release", release(engine, "Kate Doe").await),
        ("Kate's account", state(engine, "Kate Doe").await),
        ("Kate's fence", fence(engine, "Kate Doe").await),
    ]);
    told
}

fn fenced_and_released_told() -> Vec<(&'static str, String)> {
    [
        ("Jane's fence", "holds"),
        ("John's fence", "empty"),
        ("John's fence again", "empty"),
        ("John's account", "fenced"),
        ("John's push", "401 unauthenticated"),
        ("John's hello", "401 unauthenticated"),
        ("John's socket", "401 unauthenticated"),
        ("John's call", "fenced"),
        ("John's rename", "refused as fenced"),
        ("John's release", "released"),
        ("John's release again", "released"),
        ("John's account", "open"),
        ("John's push", "200 lastN 1: 1 ok 1"),
        ("John's hello", "200 John Doe"),
        ("John's socket", "open"),
        ("John's fence", "holds"),
        ("Kate's fence", "empty"),
        ("Kate's erasure", "erased"),
        ("Kate's account", "erased"),
        ("Kate's release", "released"),
        ("Kate's account", "erased"),
        ("Kate's fence", "empty"),
    ]
    .map(|(act, answer)| (act, answer.to_string()))
    .to_vec()
}

#[tokio::test(flavor = "current_thread")]
async fn a_fence_stands_only_over_an_empty_account_refuses_all_it_sends_until_released_and_ends_with_its_erasure()
 {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        names(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    )
    .unwrap();

    let told = fenced_and_released(&engine).await;

    assert_eq!(told, fenced_and_released_told());
}

// In PostgreSQL the same, and nothing of Kate's fence outlives her erasure: only her erasure's mark names her.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_fence_in_postgres_stands_only_over_an_empty_account_refuses_all_it_sends_until_released_and_ends_with_its_erasure()
 {
    with_database("fenced_and_released", async |options, pool| {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options,
            names(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .await
        .unwrap();

        let told = fenced_and_released(&engine).await;

        assert_eq!(told, fenced_and_released_told());
        assert_eq!(naming(&pool, "Kate Doe").await, ["sync.erased_accounts"]);
        engine.engine().store().store().pool().close().await;
    })
    .await;
}

// John's first push held inside its write, with the account's turn, while the fence comes: the fence waits for it.
async fn push_first<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
    watch: &Watch,
) -> [String; 3]
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let card = PhonePush::new(1, 1..=1, added_card).body();
    let valve = Arc::new(Mutex::new(()));
    let held = Arc::clone(&valve).lock_owned().await;
    watch.pause("scopes.lock", valve);

    let pushing = push(engine, &card);
    let fencing = async {
        watch.reach_pause().await;
        let fenced = fence(engine, "John Doe");
        let letting_go = async {
            sleep(Duration::from_millis(100)).await;
            drop(held);
        };
        let (fenced, ()) = tokio::join!(fenced, letting_go);
        fenced
    };
    let (pushed, fenced) = tokio::join!(pushing, fencing);

    let account = state(engine, "John Doe").await;
    [pushed, fenced, account]
}

// The fence held inside its write, with the account's turn, while John's first push comes; `let_go` frees it.
async fn fence_first<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
    watch: &Watch,
    let_go: impl AsyncFnOnce(OwnedMutexGuard<()>),
) -> [String; 4]
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let card = PhonePush::new(1, 1..=1, added_card).body();
    let valve = Arc::new(Mutex::new(()));
    let held = Arc::clone(&valve).lock_owned().await;
    watch.pause("scopes.holds_owned", valve);

    let fencing = fence(engine, "John Doe");
    let pushing = async {
        watch.reach_pause().await;
        let (pushed, ()) = tokio::join!(push(engine, &card), let_go(held));
        pushed
    };
    let (fenced, pushed) = tokio::join!(fencing, pushing);

    let account = state(engine, "John Doe").await;
    let fenced_again = fence(engine, "John Doe").await;
    [fenced, pushed, account, fenced_again]
}

// A push that lands first makes the fence find it; in memory one that lands while the fence is in flight makes it lose.
#[tokio::test(flavor = "current_thread")]
async fn a_push_racing_the_fence_lands_and_is_found_or_the_fence_loses_never_both() {
    let first = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        names(),
        EpochMs::new(1_000_000).unwrap(),
        &first,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    )
    .unwrap();
    let pushed_first = push_first(&engine, &first).await;

    let second = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        names(),
        EpochMs::new(1_000_000).unwrap(),
        &second,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    )
    .unwrap();
    let bound = async |held: OwnedMutexGuard<()>| {
        while !second.calls().contains(&"commit") {
            sleep(Duration::from_millis(1)).await;
        }
        drop(held);
    };
    let fenced_first = fence_first(&engine, &second, bound).await;

    assert_eq!(pushed_first, ["200 lastN 1: 1 ok 1", "holds", "open"]);
    assert_eq!(
        fenced_first,
        ["transient", "200 lastN 1: 1 ok 1", "open", "holds"]
    );
}

// In PostgreSQL a push waits out the fence's lock: one that comes first is found, one that comes after is refused.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_push_racing_the_fence_in_postgres_lands_and_is_found_or_is_refused_after_it_never_both()
{
    let mut pushed_first = Vec::new();
    with_database("fence_after_push", async |options, _| {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options,
            names(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .await
        .unwrap();

        pushed_first.extend(push_first(&engine, &watch).await);

        engine.engine().store().store().pool().close().await;
    })
    .await;

    let mut fenced_first = Vec::new();
    with_database("push_after_fence", async |options, pool| {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options,
            names(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .await
        .unwrap();
        let waited = async |held: OwnedMutexGuard<()>| {
            let_go_at_a_lock_wait(&pool, &["advisory"], held).await;
        };

        fenced_first.extend(fence_first(&engine, &watch, waited).await);
        fenced_first.push(push(&engine, &PhonePush::new(1, 1..=1, added_card).body()).await);

        engine.engine().store().store().pool().close().await;
    })
    .await;

    assert_eq!(pushed_first, ["200 lastN 1: 1 ok 1", "holds", "open"]);
    assert_eq!(
        fenced_first,
        [
            "empty",
            "401 unauthenticated",
            "fenced",
            "empty",
            "401 unauthenticated"
        ]
    );
}
