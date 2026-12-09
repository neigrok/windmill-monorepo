mod support;

use analytics_service::cycle::{self, Health, Liveness};
use analytics_service::telemetry;
use sentry::protocol::EnvelopeItem;
use sentry::test::TestTransport;
use sentry::{ClientOptions, Envelope, Hub};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};
use support::{Lines, unique, until, without_timestamp};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::prelude::*;

#[tokio::test]
async fn the_cycle_checks_in_only_while_the_lock_is_held_and_every_loop_makes_progress_within_its_bound()
 {
    let lines = Lines::default();
    let writer = lines.clone();
    let _logs = tracing::subscriber::set_default(
        tracing_subscriber::registry()
            .with(filter_fn(|metadata| {
                telemetry::is_service_target(metadata.target())
            }))
            .with(telemetry::json_lines(move || writer.clone())),
    );
    let transport = TestTransport::new();
    let mut options = ClientOptions::new();
    options.dsn = Some("https://public@sentry.invalid/1".parse().unwrap());
    options.transport = Some(Arc::new(transport.clone()));
    Hub::current().bind_client(Some(Arc::new(options.into())));
    let check_ins = || {
        transport
            .fetch_and_clear_envelopes()
            .iter()
            .flat_map(Envelope::items)
            .filter(|item| matches!(item, EnvelopeItem::MonitorCheckIn(_)))
            .count()
    };
    let every = Duration::from_millis(50);
    let liveness = Arc::new(Liveness::default());
    let progress = liveness.register("source", every * 2);
    let working = Arc::new(AtomicBool::new(true));
    let stop = CancellationToken::new();
    let source = tokio::spawn({
        let working = working.clone();
        let stop = stop.clone();
        async move {
            while !stop.is_cancelled() {
                if working.load(Ordering::Relaxed) {
                    progress.made();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    });
    let path = std::env::temp_dir().join(unique("analytics_health"));
    let health = Health::at(path.clone());
    let unrecorded = health.fresh(SystemTime::now());
    let (held, holding) = watch::channel(false);
    let cycle = tokio::spawn(cycle::run(
        every,
        liveness,
        holding,
        Health::at(path.clone()),
        stop.clone(),
    ));

    until(
        "the cycle records its progress",
        Duration::from_secs(5),
        || health.fresh(SystemTime::now()),
    )
    .await;
    tokio::time::sleep(every * 4).await;
    let unheld = check_ins();
    held.send_replace(true);
    let mut checked_in = 0;
    until("a check-in arrives", Duration::from_secs(5), || {
        checked_in += check_ins();
        checked_in > 0
    })
    .await;
    working.store(false, Ordering::Relaxed);
    tokio::time::sleep(every * 4).await;
    check_ins();
    tokio::time::sleep(every * 4).await;
    let stalled = check_ins();
    working.store(true, Ordering::Relaxed);
    let mut resumed = 0;
    until("a check-in arrives again", Duration::from_secs(5), || {
        resumed += check_ins();
        resumed > 0
    })
    .await;
    stop.cancel();
    cycle.await.unwrap();
    source.await.unwrap();

    let warnings: Vec<_> = lines.parsed().into_iter().map(without_timestamp).collect();
    assert!(!unrecorded);
    assert_eq!(unheld, 0);
    assert_eq!(stalled, 0);
    assert!(!warnings.is_empty());
    assert_eq!(
        warnings.first(),
        Some(&json!({
            "level": "WARN",
            "message": "a loop made no progress within its bound, so the cycle does not check in",
            "operation": "cycle.stalled",
            "product": "analytics",
            "stalled": "source",
        }))
    );
    assert!(warnings.iter().all(|warning| warning == &warnings[0]));
    assert!(health.fresh(SystemTime::now()));
    assert!(!health.fresh(SystemTime::now() + every * 3));
    std::fs::remove_file(path).unwrap();
}
