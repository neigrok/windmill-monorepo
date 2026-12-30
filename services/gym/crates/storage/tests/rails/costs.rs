use std::sync::Arc;

use sync_conformance::families::admit::{AdmitProduct, AdmitVector};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::postgres::InPostgres;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::envelope::Received;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::{NothingElsewhere, Origin};

use crate::log::Log;
use crate::postgres::{tables, with_postgres};
use crate::section::GymSection;
use crate::support::GymAdmission;

// What one write into John's log answers, and the statements and rows it took through the relay.
async fn logged(stores: &InPostgres, log: Log, intent: &str) -> (String, usize, usize) {
    let admission = GymAdmission::new(&Json::parse(Log::SEEDS.as_bytes()).unwrap(), tables);
    let now = EpochMs::new(log.next_start() + 600_000).unwrap();
    let binding = admission.binding().unwrap();
    let engine: CorpusEngine<'_, _, _, _, _, _, _, GymSection> =
        CorpusEngine::new(stores, &Log::state(&[log]), binding, now).await.unwrap();
    let account = AccountId::new("john").unwrap();
    let origin = Origin::Replica {
        replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
        n: IntentNumber::parse(&Json::parse(b"1").unwrap()).unwrap(),
    };
    let intent = Json::parse(intent.as_bytes()).unwrap();

    stores.relay().take();
    let admitted = SentIntent::new(&account, &origin, &intent).admit(engine.engine()).await;
    let sent = stores.relay().take();

    let (_, answer) = AdmitVector::answer(&admitted);
    let answer = Canonical::new(answer.get("s").unwrap()).as_str().to_owned();
    (answer, sent.statements(), sent.rows())
}

#[tokio::test]
async fn a_set_costs_the_same_in_an_account_of_ten_workouts_and_of_two_thousand() {
    let costs = with_postgres("set_cost", async |stores| {
        let mut costs = Vec::new();
        for workouts in [10, 2_000] {
            let log = Log::new("john", workouts, true);
            let at = log.next_start() + 500_000;
            let stamp = format!("{at}:0:r_aaaaaaaaaaaa");
            let intent = format!(
                r#"{{"scope": "self/gym", "d": [{{"t": "set", "id": "john-set-new", "born": "{stamp}", "life": ["alive", "{stamp}"], "f": {{
                    "sessionId": ["john-workout-{workouts:05}", "{stamp}"], "exerciseId": ["back-squat", "{stamp}"], "weightKg": [85, "{stamp}"],
                    "reps": [5, "{stamp}"], "note": ["", "{stamp}"], "completedAt": [{at}, "{stamp}"]}}}}]}}"#
            );
            costs.push(logged(stores, log, &intent).await);
        }
        costs
    })
    .await;

    assert_eq!(costs[0].0, r#""ok""#);
    assert_eq!(costs[0], costs[1]);
}

#[tokio::test]
async fn a_pull_with_no_open_workout_has_a_fixed_cost() {
    let costs = with_postgres("idle_pull", async |stores| {
        let mut costs = Vec::new();
        for workouts in [10, 2_000] {
            let log = Log::new("john", workouts, false);
            let now = EpochMs::new(log.next_start()).unwrap();
            let seeds = Json::parse(Log::SEEDS.as_bytes()).unwrap();
            let binding = GymAdmission::new(&seeds, tables).binding().unwrap();
            let engine: CorpusEngine<'_, _, _, _, _, _, _, GymSection> =
                CorpusEngine::new(stores, &Log::state(&[log]), binding, now).await.unwrap();

            let expires_at = EpochMs::new(now.get() + 1_000).unwrap();
            let session = Session::new(
                SessionId::new("phone"),
                AccountId::new("john").unwrap(),
                expires_at,
            );
            let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(now)));
            let credentials = credentials.with_session("phone", session);

            let mut cursor = Json::Null;
            loop {
                stores.relay().take();
                let from = Canonical::new(&cursor);
                let body = format!(
                    r#"{{"scopes": [{{"scope": "self/gym", "cursor": {}}}]}}"#,
                    from.as_str()
                );
                let headers = [("Authorization", b"Bearer phone".as_slice())];
                let version = engine.engine().binding().registry().version().to_string();
                let received = Received::new(Some(&version), &headers, body.as_bytes());
                let store = engine.engine().store();
                let pull = Pull::new(
                    store,
                    &credentials,
                    engine.engine(),
                    &NothingElsewhere,
                    PullLimits::new(),
                );
                let answer = pull.run(&received, now).await.unwrap();
                let sent = stores.relay().take();

                let answer = Json::parse(answer.body().as_str().as_bytes()).unwrap();
                let page = &answer.get("pages").and_then(Json::as_array).unwrap()[0];
                let rows = page.get("rows").and_then(Json::as_array).unwrap().len();
                cursor = page.get("cursor").unwrap().clone();
                if rows == 0 {
                    costs.push((sent.statements(), sent.rows()));
                    break;
                }
            }
        }
        costs
    })
    .await;

    assert_eq!(costs, [(14, 8), (14, 8)]);
}
