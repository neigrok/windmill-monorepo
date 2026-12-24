use std::time::Duration;

use sync_core::clock::EpochMs;
use tokio::time::timeout;

use crate::played_services::PlayedServices;
use crate::support::{Served, clock, with_database};

#[tokio::test]
async fn a_service_told_to_stop_waits_for_no_model_and_the_next_one_finishes_its_page() {
    with_database("stopped_at_work", async |database_url| {
        let (services, played) = PlayedServices::serve().await;
        let clock = clock();
        let served = Served::new(database_url, &played, &clock).await;
        served.answer_echoes("John", true, 1).await;
        served
            .save(
                "John",
                1,
                "2026-10-01",
                "",
                "marta sold her cello. it rained.",
            )
            .await;
        clock.set(EpochMs::new(1_790_812_808_000).unwrap());

        services.hold("cut");
        timeout(Duration::from_secs(20), services.reached()).await.unwrap();
        timeout(Duration::from_secs(8), served.stop()).await.unwrap();
        services.let_go();

        let next = Served::new(database_url, &played, &clock).await;
        let explained = next.explained("2026-10-01", "derived").await;
        next.stop().await;
        assert_eq!(services.asked(), ["cut 2", "cut 2"]);
        assert_eq!(explained["page"]["unanswered"], 0);
    })
    .await;
}
