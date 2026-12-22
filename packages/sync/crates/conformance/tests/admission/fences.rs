use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, ReplicaId, RequestId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::seq::{FenceOrder, NameOrder};
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_probe::binding::ProbeBinding;
use sync_server::actions::hello::Hello;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::client::ClientAddress;
use sync_server::envelope::{Answer, Received};
use sync_server::errors::{CallError, FenceError, PutAccountError, StoreFault};
use sync_server::fence::Released;
use sync_server::live::hub::LiveHub;
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::inverse::Inverses;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::{Commands, Elsewhere, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::{
    AccountState, Batch, Footprint, ReadTransaction, Replica, Request, RequestKey, Store,
    WriteTransaction,
};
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

// The account's footprint as the fence at `order` answers it, in a word, or why it was not asked.
async fn fence<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
    account: &str,
    order: u64,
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
    let order = FenceOrder::new(order).unwrap();
    match engine.engine().fence_account(&account, order).await {
        Ok(footprint) => footprint.name().to_string(),
        Err(FenceError::Superseded { sent, kept }) => {
            format!("superseded {} by {}", sent.get(), kept.get())
        }
        Err(FenceError::Store(StoreFault::Transient(_))) => "transient".to_string(),
        Err(FenceError::Store(fault)) => fault.to_string(),
    }
}

// What the release at `order` came to, in a word and the order it met.
async fn release<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
    account: &str,
    order: u64,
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
    let order = FenceOrder::new(order).unwrap();
    match engine.engine().release_fence(&account, order).await {
        Ok(Released::Lifted(_)) => "lifted".to_string(),
        Ok(Released::Recorded(_)) => "recorded".to_string(),
        Ok(Released::Older { standing }) => format!("older than {}", standing.get()),
        Ok(Released::Already { kept }) => format!("already at {}", kept.get()),
        Ok(Released::Erased) => "erased".to_string(),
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

// What a read finds of the account, as the service's footprint door asks it.
async fn footprint<S, R, C, I, E, P, Rt>(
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
    let footprint: Footprint = read.find_footprint(&account).await.unwrap();
    footprint.name().to_string()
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

// Every act on John before his fence, while it stands under one link and the next, and after the last one's release.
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

    let mut told = vec![
        ("Jane's fence", fence(engine, "Jane Doe", 1).await),
        ("Jane's account", state(engine, "Jane Doe").await),
        (
            "John's release before its fence",
            release(engine, "John Doe", 1).await,
        ),
        (
            "John's fence after its release",
            fence(engine, "John Doe", 1).await,
        ),
        ("John's account", state(engine, "John Doe").await),
    ];

    told.extend([
        ("John's fence", fence(engine, "John Doe", 2).await),
        ("John's fence again", fence(engine, "John Doe", 2).await),
        ("John's account", state(engine, "John Doe").await),
        ("John's push", push(engine, &card).await),
        ("John's hello", hello(engine).await),
        ("John's socket", upgrade(engine).await),
        ("John's call", call(engine).await),
        ("John's rename", rename(engine).await),
    ]);

    told.extend([
        (
            "John's next link's fence",
            fence(engine, "John Doe", 4).await,
        ),
        (
            "John's first link's late release",
            release(engine, "John Doe", 2).await,
        ),
        ("John's account", state(engine, "John Doe").await),
        ("John's push", push(engine, &card).await),
    ]);

    told.extend([
        ("John's release", release(engine, "John Doe", 4).await),
        ("John's release again", release(engine, "John Doe", 4).await),
        ("John's account", state(engine, "John Doe").await),
        ("John's push", push(engine, &card).await),
        ("John's hello", hello(engine).await),
        ("John's socket", upgrade(engine).await),
        ("John's fence", fence(engine, "John Doe", 5).await),
        ("John's late fence", fence(engine, "John Doe", 3).await),
        ("John's account", state(engine, "John Doe").await),
    ]);
    told
}

fn fenced_and_released_told() -> Vec<(&'static str, String)> {
    [
        ("Jane's fence", "holds"),
        ("Jane's account", "open"),
        ("John's release before its fence", "recorded"),
        ("John's fence after its release", "superseded 1 by 1"),
        ("John's account", "open"),
        ("John's fence", "empty"),
        ("John's fence again", "superseded 2 by 2"),
        ("John's account", "fenced"),
        ("John's push", "401 unauthenticated"),
        ("John's hello", "401 unauthenticated"),
        ("John's socket", "401 unauthenticated"),
        ("John's call", "fenced"),
        ("John's rename", "refused as fenced"),
        ("John's next link's fence", "empty"),
        ("John's first link's late release", "older than 4"),
        ("John's account", "fenced"),
        ("John's push", "401 unauthenticated"),
        ("John's release", "lifted"),
        ("John's release again", "already at 4"),
        ("John's account", "open"),
        ("John's push", "200 lastN 1: 1 ok 1"),
        ("John's hello", "200 John Doe"),
        ("John's socket", "open"),
        ("John's fence", "holds"),
        ("John's late fence", "superseded 3 by 5"),
        ("John's account", "open"),
    ]
    .map(|(act, answer)| (act, answer.to_string()))
    .to_vec()
}

// Kate's fence, then her erasure, which ends it.
async fn fenced_and_erased<S, R, C, I, E, P, Rt>(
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
    let kate = AccountId::new("Kate Doe").unwrap();

    let fenced = fence(engine, "Kate Doe", 1).await;
    let erased = engine.engine().erase_account(&kate).await.map(|_removals| "erased");
    vec![
        ("Kate's fence", fenced),
        ("Kate's erasure", erased.unwrap().to_string()),
        ("Kate's account", state(engine, "Kate Doe").await),
    ]
}

// A release and a fence that come after Kate's erasure write nothing: her erasure's mark refuses her for good.
async fn erased_then_released<S, R, C, I, E, P, Rt>(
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
    vec![
        ("Kate's release", release(engine, "Kate Doe", 1).await),
        ("Kate's fence", fence(engine, "Kate Doe", 2).await),
        ("Kate's account", state(engine, "Kate Doe").await),
    ]
}

fn erased_told() -> Vec<(&'static str, String)> {
    [
        ("Kate's fence", "empty"),
        ("Kate's erasure", "erased"),
        ("Kate's account", "erased"),
        ("Kate's release", "erased"),
        ("Kate's fence", "empty"),
        ("Kate's account", "erased"),
    ]
    .map(|(act, answer)| (act, answer.to_string()))
    .to_vec()
}

#[tokio::test(flavor = "current_thread")]
async fn a_fence_stands_only_over_an_empty_account_above_every_order_kept_and_lifts_only_by_its_own_release_or_a_later_one()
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
    let mut erased = fenced_and_erased(&engine).await;
    erased.extend(erased_then_released(&engine).await);

    assert_eq!(told, fenced_and_released_told());
    assert_eq!(erased, erased_told());
}

// In PostgreSQL the same, and Kate's erasure ends her fence: right after it only her erasure's mark names her.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_fence_in_postgres_stands_only_over_an_empty_account_above_every_order_kept_and_ends_with_its_erasure()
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

        let mut erased = fenced_and_erased(&engine).await;
        let named_after_erasure = naming(&pool, "Kate Doe").await;
        erased.extend(erased_then_released(&engine).await);
        let named_after_release = naming(&pool, "Kate Doe").await;

        assert_eq!(told, fenced_and_released_told());
        assert_eq!(erased, erased_told());
        assert_eq!(named_after_erasure, ["sync.erased_accounts"]);
        assert_eq!(named_after_release, ["sync.erased_accounts"]);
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
        let fenced = fence(engine, "John Doe", 1);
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
    watch.pause("find_footprint", valve);

    let fencing = fence(engine, "John Doe", 1);
    let pushing = async {
        watch.reach_pause().await;
        let (pushed, ()) = tokio::join!(push(engine, &card), let_go(held));
        pushed
    };
    let (fenced, pushed) = tokio::join!(fencing, pushing);

    let account = state(engine, "John Doe").await;
    let fenced_again = fence(engine, "John Doe", 2).await;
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

    // A push slower than the fence's wait for its turn makes the fence answer transient: either way nothing is fenced.
    let found_or_waited_out = [
        ["200 lastN 1: 1 ok 1", "holds", "open"],
        ["200 lastN 1: 1 ok 1", "transient", "open"],
    ];
    assert!(
        found_or_waited_out.iter().any(|safe| pushed_first == *safe),
        "{pushed_first:?}"
    );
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

// A's fence, refused its BEGIN by John's standing one, decides by what B's release and push left once it holds his key.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_fence_decides_by_what_it_reads_under_the_accounts_key_not_by_what_its_refused_begin_saw()
{
    with_database("fence_under_the_key", async |options, _pool| {
        let first = Arc::new(Watch::default());
        let a = ProbeEngine::in_postgres(
            options.clone(),
            names(),
            EpochMs::new(1_000_000).unwrap(),
            &first,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .await
        .unwrap();
        let second = Arc::new(Watch::default());
        let b = ProbeEngine::beside(
            options,
            sqlx::postgres::PgPoolOptions::new(),
            EpochMs::new(1_000_000).unwrap(),
            &second,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .await
        .unwrap();
        let card = PhonePush::new(1, 1..=1, added_card).body();

        let fenced = fence(&a, "John Doe", 1).await;
        let valve = Arc::new(Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        first.pause("accounts.lock", valve);
        let fencing = fence(&a, "John Doe", 2);
        let releasing = async {
            first.reach_pause().await;
            let released = release(&b, "John Doe", 1).await;
            drop(held);
            released
        };
        let (fenced_again, released) = tokio::join!(fencing, releasing);
        let over_empty = [
            fenced,
            released,
            fenced_again,
            state(&a, "John Doe").await,
            push(&b, &card).await,
        ];

        let valve = Arc::new(Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        first.pause("accounts.lock", valve);
        let fencing = fence(&a, "John Doe", 3);
        let releasing = async {
            first.reach_pause().await;
            let released = release(&b, "John Doe", 2).await;
            let pushed = push(&b, &card).await;
            drop(held);
            [released, pushed]
        };
        let (fenced_last, [released, pushed]) = tokio::join!(fencing, releasing);
        let over_a_card = [released, pushed, fenced_last, state(&a, "John Doe").await];

        assert_eq!(
            over_empty,
            ["empty", "lifted", "empty", "fenced", "401 unauthenticated"]
        );
        assert_eq!(
            over_a_card,
            ["lifted", "200 lastN 1: 1 ok 1", "holds", "open"]
        );
        a.engine().store().store().pool().close().await;
        b.engine().store().store().pool().close().await;
    })
    .await;
}

// A's release and fence decide by what B's later link left once they hold John's key, and B's waits out A's release.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_release_and_a_fence_meet_a_later_links_fence_in_another_process_under_the_accounts_key()
{
    with_database("release_under_the_key", async |options, pool| {
        let first = Arc::new(Watch::default());
        let a = ProbeEngine::in_postgres(
            options.clone(),
            names(),
            EpochMs::new(1_000_000).unwrap(),
            &first,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .await
        .unwrap();
        let second = Arc::new(Watch::default());
        let b = ProbeEngine::beside(
            options,
            sqlx::postgres::PgPoolOptions::new(),
            EpochMs::new(1_000_000).unwrap(),
            &second,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .await
        .unwrap();

        fence(&a, "John Doe", 1).await;
        let valve = Arc::new(Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        first.pause("accounts.lock", valve);
        let (late_release, overtaking) = tokio::join!(release(&a, "John Doe", 1), async {
            first.reach_pause().await;
            let fenced = fence(&b, "John Doe", 2).await;
            drop(held);
            fenced
        });

        let valve = Arc::new(Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        first.pause("accounts.lock", valve);
        let (late_fence, overtaking_again) = tokio::join!(fence(&a, "John Doe", 3), async {
            first.reach_pause().await;
            let fenced = fence(&b, "John Doe", 4).await;
            drop(held);
            fenced
        });

        let valve = Arc::new(Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        first.pause("commit", valve);
        let (released, next_fence) = tokio::join!(release(&a, "John Doe", 4), async {
            first.reach_pause().await;
            let waited = let_go_at_a_lock_wait(&pool, &["advisory"], held);
            tokio::join!(fence(&b, "John Doe", 5), waited).0
        });

        assert_eq!([overtaking, late_release], ["empty", "older than 2"]);
        assert_eq!(
            [overtaking_again, late_fence],
            ["empty", "superseded 3 by 4"]
        );
        assert_eq!([released, next_fence], ["lifted", "empty"]);
        assert_eq!(state(&a, "John Doe").await, "fenced");

        a.engine().store().store().pool().close().await;
        b.engine().store().store().pool().close().await;
    })
    .await;
}

// John holds a request alone, Kate a replica alone: the footprint door finds each, and neither is fenced.
async fn fenced_holding_a_request_or_a_replica<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
) -> [String; 6]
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
    let kate = AccountId::new("Kate Doe").unwrap();
    let seen_at = EpochMs::new(1_000).unwrap();
    let request = RequestKey::new(john, RequestId::new("Big request").unwrap());
    let digest = PayloadDigest::new(&Canonical::new(&Json::Null));
    let replica = ReplicaId::new(&format!("rp_{:032x}", 1)).unwrap();

    let mut batch = Batch::new();
    batch.put_request(Request::new(request, digest, seen_at));
    batch.put_replica(Replica::new(replica, kate, seen_at));
    engine.engine().store().maintain().await.unwrap().commit(batch).await.unwrap();

    [
        footprint(engine, "John Doe").await,
        footprint(engine, "Kate Doe").await,
        fence(engine, "John Doe", 1).await,
        fence(engine, "Kate Doe", 1).await,
        state(engine, "John Doe").await,
        state(engine, "Kate Doe").await,
    ]
}

#[tokio::test(flavor = "current_thread")]
async fn a_fence_finds_an_account_holding_only_a_request_or_only_a_replica() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        names(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    )
    .unwrap();

    let told = fenced_holding_a_request_or_a_replica(&engine).await;

    assert_eq!(told, ["holds", "holds", "holds", "holds", "open", "open"]);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_fence_in_postgres_finds_an_account_holding_only_a_request_or_only_a_replica() {
    with_database("fence_footprint", async |options, _pool| {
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

        let told = fenced_holding_a_request_or_a_replica(&engine).await;

        assert_eq!(told, ["holds", "holds", "holds", "holds", "open", "open"]);
        engine.engine().store().store().pool().close().await;
    })
    .await;
}

// Kate renamed while John's fence is in flight: what John's fence answers, Kate's rename, and John's account after.
async fn fence_beside_another_accounts_write<S, R, C, I, E, P, Rt>(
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
    let valve = Arc::new(Mutex::new(()));
    let held = Arc::clone(&valve).lock_owned().await;
    watch.pause("find_footprint", valve);

    let kate = AccountId::new("Kate Doe").unwrap();
    let fencing = fence(engine, "John Doe", 1);
    let renaming = async {
        watch.reach_pause().await;
        let renamed =
            engine.engine().put_account(&kate, "Kate Q. Doe", NameOrder::new(1).unwrap()).await;
        drop(held);
        match renamed {
            Ok(_) => "renamed".to_string(),
            Err(error) => error.to_string(),
        }
    };
    let (fenced, renamed) = tokio::join!(fencing, renaming);
    let account = state(engine, "John Doe").await;
    [fenced, renamed, account]
}

// The memory store is optimistic: a fence in flight loses to any account's commit, and its link asks again.
#[tokio::test(flavor = "current_thread")]
async fn a_fence_in_memory_loses_as_transient_to_any_accounts_commit_in_flight() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        names(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    )
    .unwrap();

    let told = fence_beside_another_accounts_write(&engine, &watch).await;

    assert_eq!(told, ["transient", "renamed", "open"]);
}

// PostgreSQL holds the fence's account alone, so another account's commit in flight leaves it standing.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_fence_in_postgres_stands_beside_another_accounts_commit_in_flight() {
    with_database("fence_beside_kate", async |options, _pool| {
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

        let told = fence_beside_another_accounts_write(&engine, &watch).await;

        assert_eq!(told, ["empty", "renamed", "fenced"]);
        engine.engine().store().store().pool().close().await;
    })
    .await;
}
