use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_probe::binding::ProbeBinding;
use sync_server::actions::sweep::Sweep;
use sync_server::runtimes::InlineRuntime;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::ProbeEngine;
use crate::swept::told;
use crate::watched::{Injected, Watch};

// A pass over a store with an entry of each kind past its horizon, each turn hindered, with the seconds it took,
// then the next pass's first turn, unhindered.
async fn turns(injected: Option<Injected>, held_at: Option<&'static str>) -> (u64, Vec<String>) {
    let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
        "scopes": {"tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "dead", "deadAt": 1, "seq": 1, "counters": {},
            "digest": "00000000000000000000000000000000000000000000000000000000000000aa", "governedBy": "acct:John Doe/probe#board#b_00000001"}},
        "rows": {"tree:b_00000001": [{"t": "meta", "id": "meta", "f": {"title": ["Plan", "1:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1, "ru": 1}]},
        "replicas": {"rp_0000000000000000000000000000000a": {"account": "John Doe", "lastN": 0}},
        "requests": {"John Doe": [{"requestId": "request 1", "digest": "d5b8194348de7a818ba3ab769faaf60754d2b8512a0957044fa2e96c278f736d",
            "state": "done", "startedAt": 1, "parts": [], "result": {"s": "ok", "seq": 1}}]}}"#;
    let now = EpochMs::new(40_000_000_000).unwrap();
    let watch = Arc::new(Watch::default());
    let binding = ProbeBinding::new().unwrap().into_binding();
    let engine = ProbeEngine::new(state, now, &watch, binding, InlineRuntime::new()).unwrap();
    let mut sweep = Sweep::new(engine.engine());

    watch.inject(injected);
    let valve = Arc::new(Mutex::new(()));
    let _never_let_go = valve.lock().await;
    if let Some(call) = held_at {
        watch.pause(call, Arc::clone(&valve));
    }
    let began = Instant::now();
    let mut swept = Vec::new();
    loop {
        let turn = sweep.run(now).await;
        swept.push(told(&turn).join("; "));
        if !turn.has_more() {
            break;
        }
    }
    let hindered_for = began.elapsed().as_secs();

    watch.inject(None);
    let next_pass = Sweep::new(engine.engine()).run(now).await;
    swept.push(told(&next_pass).join("; "));
    (hindered_for, swept)
}

#[tokio::test(start_paused = true)]
async fn a_batch_that_fails_panics_or_hangs_keeps_its_entries_for_the_next_pass_and_no_other_kind_back()
 {
    let (_, replicas_lost) = turns(Some(Injected::Transient("replicas.lock_all")), None).await;
    let (_, scopes_lost) = turns(Some(Injected::Transient("scopes.lock")), None).await;
    let (_, all_faulted) = turns(Some(Injected::Fault("count_removals")), None).await;
    let (_, product_panicked) = turns(Some(Injected::Panic("product.purge")), None).await;
    let (_, commits_lost) = turns(Some(Injected::Transient("commit")), None).await;
    let (hung_for, requests_hung) = turns(None, Some("requests.lock_started")).await;

    assert_eq!(
        replicas_lost,
        [
            "replicas: failed; requests: 1 requests; scopes: 1 scopes 1 rows, more",
            "scopes: nothing",
            "replicas: 1 replicas; requests: nothing; scopes: nothing",
        ]
    );
    assert_eq!(
        scopes_lost,
        [
            "replicas: 1 replicas; requests: 1 requests; scopes: failed, more",
            "scopes: failed",
            "replicas: nothing; requests: nothing; scopes: 1 scopes 1 rows, more",
        ]
    );
    assert_eq!(
        all_faulted,
        [
            "replicas: failed; requests: failed; scopes: failed, more",
            "scopes: failed",
            "replicas: 1 replicas; requests: 1 requests; scopes: 1 scopes 1 rows, more",
        ]
    );
    assert_eq!(
        product_panicked,
        [
            "replicas: 1 replicas; requests: 1 requests; scopes: failed, more",
            "scopes: failed",
            "replicas: nothing; requests: nothing; scopes: 1 scopes 1 rows, more",
        ]
    );
    assert_eq!(
        commits_lost,
        [
            "replicas: failed, maybe 1 replicas; requests: failed, maybe 1 requests; scopes: failed, maybe 1 scopes 1 rows, more",
            "scopes: failed, maybe nothing",
            "replicas: 1 replicas; requests: 1 requests; scopes: 1 scopes 1 rows, more",
        ]
    );
    assert_eq!(hung_for, 120);
    assert_eq!(
        requests_hung,
        [
            "replicas: 1 replicas; requests: failed; scopes: 1 scopes 1 rows, more",
            "scopes: nothing",
            "replicas: nothing; requests: 1 requests; scopes: nothing",
        ]
    );
}

// Silent from a scope's lock on: that batch gives up its lock and then its rollback, and the next one the
// transaction it cannot open, which ends the pass as it found no key. Silent from the first COMMIT on: that
// batch alone may stand, and no other kind opens its transaction.
#[tokio::test(start_paused = true)]
async fn a_store_that_goes_silent_ends_the_pass_at_the_next_batch() {
    let (lock_silent_for, lock_silent) = turns(Some(Injected::Silent("scopes.lock")), None).await;
    let (commit_silent_for, commit_silent) = turns(Some(Injected::Silent("commit")), None).await;

    assert_eq!((lock_silent_for, commit_silent_for), (360, 360));
    assert_eq!(
        lock_silent,
        [
            "replicas: 1 replicas; requests: 1 requests; scopes: failed, more",
            "scopes: failed",
            "replicas: nothing; requests: nothing; scopes: 1 scopes 1 rows, more",
        ]
    );
    assert_eq!(
        commit_silent,
        [
            "replicas: failed, maybe 1 replicas; requests: failed; scopes: failed",
            "replicas: 1 replicas; requests: 1 requests; scopes: 1 scopes 1 rows, more",
        ]
    );
}
