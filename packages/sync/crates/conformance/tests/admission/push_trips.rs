use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_probe::binding::ProbeBinding;
use sync_server::runtimes::InlineRuntime;

use crate::ProbeEngine;
use crate::database::with_database;
use crate::measured::RoundTrips;
use crate::pushes::{PhonePush, push, scored_day};
use crate::watched::Watch;

// Eight trips read the epoch and bind the replica, eleven admit an intent, five answer a stored one and
// four prune, however many results are stored. The first replica's pushes prepare every statement.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_push_takes_the_same_round_trips_for_each_intent_and_for_the_rest_of_it() {
    with_database("push_trips", async |options, _| {
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#;
        let now = EpochMs::new(1_000_000).unwrap();
        let watch = Arc::new(Watch::default());
        let seeded =
            ProbeEngine::in_postgres(options.clone(), state, now, &watch, binding(), InlineRuntime::new());
        seeded.await.unwrap();

        let round_trips = RoundTrips::new(&options).await;
        let engine = ProbeEngine::beside(
            round_trips.options().clone(),
            PgPoolOptions::new().max_connections(1),
            now,
            &watch,
            binding(),
            InlineRuntime::new(),
        );
        let engine = engine.await.unwrap();
        let pool = engine.engine().store().store().pool();

        push(&engine, &PhonePush::new(1, 1..=2, scored_day).body()).await;
        push(&engine, &PhonePush::new(1, 1..=2, scored_day).acknowledging(1).body()).await;
        round_trips.take_once_released(pool).await;

        let mut trips = Vec::new();
        for (replica, intents) in [(2, 1), (3, 8), (4, 64)] {
            let fresh = PhonePush::new(replica, 1..=intents, scored_day);
            push(&engine, &fresh.body()).await;
            let admitted = round_trips.take_once_released(pool).await;

            push(&engine, &fresh.body()).await;
            let resent = round_trips.take_once_released(pool).await;

            let nothing_new = PhonePush::new(replica, intents + 1..=intents, scored_day);
            push(&engine, &nothing_new.acknowledging(intents).body()).await;
            let pruned = round_trips.take_once_released(pool).await;
            trips.push(format!(
                "{intents} intents: {admitted} admitted, {resent} resent, {pruned} pruned"
            ));
        }

        assert_eq!(
            trips,
            [
                "1 intents: 19 admitted, 13 resent, 12 pruned",
                "8 intents: 96 admitted, 48 resent, 12 pruned",
                "64 intents: 712 admitted, 328 resent, 12 pruned",
            ]
        );
    })
    .await;
}
