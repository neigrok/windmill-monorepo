use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use sync_conformance::budgets::{BUDGETS, Budgets, PushBudget};
use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::families::cut_store::Cuts;
use sync_conformance::families::probe_server::ProbeServer;
use sync_conformance::families::sent::SentRequest;
use sync_conformance::ledger::LEDGER;
use sync_conformance::postgres::InPostgres;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::stores::CorpusStore;
use sync_core::json::Json;
use sync_probe::memory::MemoryProbeTables;
use sync_server::actions::push::PushLimits;

use crate::database::with_database;

// John Doe's push of one day to each intent, through what it acknowledges.
pub(crate) fn sent_days(intents: usize, ack_through: usize) -> Json {
    let days = (ack_through + 1..=intents).map(|n| {
        format!(
            r#"{{"n": {n}, "scope": "self/probe", "d": [{{"t": "day", "id": "2000-{:02}-{:02}",
                "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {{"score": [5, "5000:0:r_aaaaaaaaaaaa"]}}}}]}}"#,
            (n - 1) / 28 + 1,
            (n - 1) % 28 + 1
        )
    });
    let days: Vec<String> = days.collect();
    let sent = format!(
        r#"{{"account": "John Doe", "serverNow": 1000000, "request": {{"replica": "rp_0000000000000000000000000000000a",
            "account": "John Doe", "ackThrough": {ack_through}, "intents": [{}]}}}}"#,
        days.join(",")
    );
    Json::parse(sent.as_bytes()).unwrap()
}

// A push's statements at 1, 8 and 64 intents on a server holding its epoch: admitted, resent, then acknowledged.
async fn counted_pushes(stores: &InPostgres) -> Vec<PushBudget> {
    let state = Json::parse(
        br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
    )
    .unwrap();

    let mut admitted = BTreeMap::new();
    let mut resent = BTreeMap::new();
    let mut acknowledged = BTreeMap::new();
    for intents in [1, 8, 64] {
        let server = ProbeServer::new(stores, &state).await.unwrap();
        for (counts, ack_through) in [
            (&mut admitted, 0),
            (&mut resent, 0),
            (&mut acknowledged, intents),
        ] {
            let request = sent_days(intents, ack_through);
            let sent = SentRequest::new(&request).unwrap();
            let pushed = server.push(&sent, PushLimits::new(), Cuts::new()).await.unwrap();
            let statements =
                CorpusStore::<MemoryProbeTables>::take_statements(stores).await.unwrap();

            let answered = pushed.get("body").and_then(|body| body.get("results")).unwrap();
            assert_eq!(answered.as_array().unwrap().len(), intents - ack_through);
            counts.insert(intents, statements);
        }
    }

    [
        ("a push of new intents", admitted),
        ("a push of intents it resends", resent),
        ("a push that acknowledges every intent", acknowledged),
    ]
    .map(|(push, counts)| {
        let fitted = PushBudget::fitted(push, &counts);
        fitted.unwrap_or_else(|| panic!("{push} grows unevenly with its intents: {counts:?}"))
    })
    .to_vec()
}

// SYNC_WRITE_BUDGETS=1 writes budgets.json anew from what is counted here.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn every_vector_served_over_postgres_passes_and_every_operation_costs_its_budget() {
    with_database("corpus_served", async |options, _| {
        let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        let service = LEDGER.serve(&corpus, &stores).await.unwrap();
        assert_eq!(service.findings(), []);

        let pushes = counted_pushes(&stores).await;
        let budgets = Budgets::parse(&fs::read(BUDGETS).unwrap()).unwrap();
        let counted = budgets.counted(&service, pushes).unwrap();
        if env::var_os("SYNC_WRITE_BUDGETS").is_some() {
            fs::write(BUDGETS, counted.to_text()).unwrap();
        }

        let budgets = Budgets::parse(&fs::read(BUDGETS).unwrap()).unwrap();
        assert_eq!(budgets.differences(&counted), Vec::<String>::new());
        assert_eq!(budgets, counted);
        stores.close().await;
    })
    .await;
}
