use std::fmt::Write;
use std::ops::RangeInclusive;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_server::actions::push::{Push, PushLimits};
use sync_server::envelope::{Answer, Received};
use sync_server::ports::inverse::Inverses;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::{Commands, Elsewhere, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;

use crate::ProbeEngine;
use crate::watched::WatchedProductStorage;

// A push of John Doe's phone as one of its replicas: an intent for each of its numbers, all writing the
// same kind of row.
#[derive(Clone)]
pub(crate) struct PhonePush {
    replica: u64,
    ack_through: u64,
    intents: RangeInclusive<u64>,
    delta: fn(u64, u64) -> String,
}

impl PhonePush {
    pub(crate) fn new(
        replica: u64,
        intents: RangeInclusive<u64>,
        delta: fn(u64, u64) -> String,
    ) -> Self {
        Self {
            replica,
            ack_through: 0,
            intents,
            delta,
        }
    }

    pub(crate) fn acknowledging(self, ack_through: u64) -> Self {
        Self {
            ack_through,
            ..self
        }
    }

    pub(crate) fn body(&self) -> String {
        let intents = self.intents.clone().map(|n| {
            let delta = (self.delta)(self.replica, n);
            format!(r#"{{"n": {n}, "scope": "self/probe", "d": [{delta}]}}"#)
        });
        let intents: Vec<String> = intents.collect();
        format!(
            r#"{{"replica": "rp_{:032x}", "account": "John Doe", "ackThrough": {}, "intents": [{}]}}"#,
            self.replica,
            self.ack_through,
            intents.join(",")
        )
    }
}

// A card of the replica's own; an account holds three of them alive.
pub(crate) fn added_card(replica: u64, n: u64) -> String {
    format!(
        r#"{{"t": "card", "id": "card{replica:02}{n:02}", "born": "5000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {{"title": ["Task {n}", "5000:0:r_aaaaaaaaaaaa"]}}}}"#
    )
}

// A day of the replica's own year, with room for its first 336 intents.
pub(crate) fn scored_day(replica: u64, n: u64) -> String {
    let (month, day) = ((n - 1) / 28 + 1, (n - 1) % 28 + 1);
    format!(
        r#"{{"t": "day", "id": "{}-{month:02}-{day:02}", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
            "f": {{"score": [5, "5000:0:r_aaaaaaaaaaaa"]}}}}"#,
        2000 + replica
    )
}

// What a push John Doe's phone sends was answered, told whole.
pub(crate) async fn push<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
    body: &str,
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
    let answer = answered(engine, body).await;
    told_answer(&answer)
}

// A push's whole answer, as `<status> lastN <n>: <n> <result>, …; retry <n> in <ms>` or `<status> <error>`.
pub(crate) fn told_answer(answer: &Answer) -> String {
    let status = answer.status().get();
    let body = Json::parse(answer.body().as_str().as_bytes()).unwrap();
    let Some(results) = body.get("results") else {
        return format!("{status} {}", body.get("error").unwrap().as_str().unwrap());
    };
    let last_n = Canonical::new(body.get("lastN").unwrap());
    let mut told = format!("{status} lastN {}: {}", last_n.as_str(), told(results));
    if let Some(retry) = body.get("retry") {
        let [n, after] = ["n", "retryAfterMs"].map(|name| Canonical::new(retry.get(name).unwrap()));
        write!(told, "; retry {} in {}", n.as_str(), after.as_str()).unwrap();
    }
    told
}

// The whole answer to a push John Doe's phone sends, under a session that outlives it.
pub(crate) async fn answered<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
    body: &str,
) -> Answer
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let engine = engine.engine();
    let server_now = engine.clock().server_now();
    let john = AccountId::new("John Doe").unwrap();
    let expires_at = EpochMs::new(server_now.get() + 1_000).unwrap();
    let session = Session::new(SessionId::new("s_john"), john, expires_at);
    let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(server_now)));
    let credentials = credentials.with_session("john-phone", session);
    let session_replicas = MemorySessionReplicas::new();

    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let version = engine.binding().registry().version().to_string();
    let received = Received::new(Some(&version), &headers, body.as_bytes());
    let push = Push::new(engine, &credentials, &session_replicas, PushLimits::new());
    push.run(&received, server_now).await.unwrap()
}

// Results as `<n> ok <seq>`, `<n> <code>` or, for an intent only its faults are counted of, `<n> faults`.
pub(crate) fn told(results: &Json) -> String {
    let results = results.as_array().unwrap().iter().map(|result| {
        let n = Canonical::new(result.get("n").unwrap());
        let answer = result.get("result").unwrap_or(result);
        let seq = answer.get("seq").map(|seq| format!("ok {}", Canonical::new(seq).as_str()));
        let code = answer.get("code").and_then(Json::as_str).map(str::to_string);
        let answer = seq.or(code).unwrap_or_else(|| "faults".to_string());
        format!("{} {answer}", n.as_str())
    });
    results.collect::<Vec<String>>().join(", ")
}

// A dumped state's every replica and its results, then every card by its seq.
pub(crate) fn bookkeeping(state: &str) -> Vec<String> {
    let state = Json::parse(state.as_bytes()).unwrap();
    let section = |name: &str| match state.get(name) {
        Some(section) => section.as_object().unwrap().members().to_vec(),
        None => Vec::new(),
    };

    let results = section("results");
    let replicas = section("replicas").into_iter().map(|(replica, bound)| {
        let last_n = Canonical::new(bound.get("lastN").unwrap());
        let stored = results.iter().find(|(id, _)| *id == replica);
        let stored = stored.map_or_else(String::new, |(_, results)| told(results));
        format!(
            "{} lastN {}: {stored}",
            replica.trim_start_matches("rp_").trim_start_matches('0'),
            last_n.as_str()
        )
    });
    let rows = section("rows").into_iter().flat_map(|(_, rows)| {
        let rows = rows.as_array().unwrap().to_vec();
        rows.into_iter().map(|row| {
            let seq = Canonical::new(row.get("seq").unwrap());
            format!(
                "{} {}",
                seq.as_str(),
                row.get("id").unwrap().as_str().unwrap()
            )
        })
    });
    replicas.chain(rows).collect()
}
