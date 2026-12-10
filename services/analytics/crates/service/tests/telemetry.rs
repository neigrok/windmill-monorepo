mod support;

use analytics_domain::Source;
use analytics_service::telemetry::{Cadence, Door, Failure};
use analytics_service::{Config, SentryConfig, telemetry};
use serde_json::json;
use std::time::{Duration, Instant};
use support::{Collector, Lines, until, without_timestamp};

#[tokio::test]
async fn a_panic_reports_its_place_to_the_logs_and_to_sentry_and_never_its_message() {
    let collector = Collector::start();
    let lines = Lines::default();
    let writer = lines.clone();
    let config = Config {
        database_url: "postgresql://unused".to_owned(),
        sentry: Some(SentryConfig {
            dsn: collector.dsn().parse().unwrap(),
            environment: "test".to_owned(),
        }),
        release: Some("0123abcd".to_owned()),
        ai: None,
        backend: None,
        sink: None,
        report: None,
    };
    let sentry = telemetry::start(&config, move || writer.clone());

    let line = line!() + 2;
    let panicked = std::thread::spawn(|| {
        panic!("the request to https://api.telegram.org/bot123456:SECRET-TOKEN/getUpdates failed")
    })
    .join();
    // The default hook again, so this test's own failed assertions print their message.
    drop(std::panic::take_hook());
    drop(sentry);
    until(
        "the panic reaches the collector",
        Duration::from_secs(10),
        || !collector.events().is_empty(),
    )
    .await;

    let location = format!("{}:{line}", file!());
    let events = collector.events();
    let event = &events[0];
    let event_id = event["event_id"].as_str().unwrap().replace('-', "");
    assert!(panicked.is_err());
    assert_eq!(events.len(), 1);
    assert_eq!(
        (
            &event["tags"],
            &event["release"],
            &event["environment"],
            &event["exception"]["values"][0]["type"],
            &event["exception"]["values"][0]["value"],
            &event["exception"]["values"][0]["mechanism"],
        ),
        (
            &json!({"operation": "service.panic"}),
            &json!("0123abcd"),
            &json!("test"),
            &json!("panic"),
            &json!(format!("panicked at {location}")),
            &json!({"type": "panic", "handled": false}),
        )
    );
    assert_eq!(
        lines
            .parsed()
            .into_iter()
            .map(without_timestamp)
            .collect::<Vec<_>>(),
        [json!({
            "level": "ERROR",
            "message": "panicked",
            "operation": "service.panic",
            "product": "analytics",
            "location": location,
            "sentry_event_id": event_id,
        })]
    );
    for leak in ["SECRET-TOKEN", "api.telegram.org", "request to"] {
        assert!(!lines.text().contains(leak), "the log line carries {leak}");
        assert!(!collector.text().contains(leak), "Sentry receives {leak}");
    }
}

#[test]
fn a_failure_reports_at_once_and_then_at_most_once_an_hour_for_each_operation_label_and_cause_and_a_change_unsent_for_its_name_alone()
 {
    let mut cadence = Cadence::default();
    let start = Instant::now();
    let read = Failure::SourceRead(Source::Ai);
    let connect = Failure::StoreConnect;
    let mut due = |failure, cause, minutes: u64| {
        cadence.due(failure, cause, start + Duration::from_secs(minutes * 60))
    };

    let reports = [
        due(read, "status_401", 0),
        due(read, "status_401", 1),
        due(read, "timeout", 30),
        due(connect(Door::Poll), "status_401", 30),
        due(connect(Door::Clock), "status_401", 30),
        due(connect(Door::Poll), "status_401", 31),
        due(read, "timeout", 31),
        due(read, "status_401", 59),
        due(read, "status_401", 60),
        due(read, "status_401", 119),
        due(read, "timeout", 90),
        due(read, "status_401", 120),
        due(Failure::SinkUnsent, "timeout", 0),
        due(Failure::SinkUnsent, "connect", 5),
        due(Failure::SinkUnsent, "status_502", 61),
    ];

    assert_eq!(
        reports,
        [
            true, false, true, true, true, false, false, false, true, false, true, true, true,
            false, true
        ]
    );
}
