use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use sentry::protocol::{
    EnvelopeItem, MonitorCheckIn, MonitorCheckInStatus, MonitorIntervalUnit, MonitorSchedule,
};
use serde_json::{Value, json};
use server::telemetry::{SERVICE_CRATES, json_lines, report_failure, start_monitor_check_in};
use tracing_subscriber::prelude::*;

#[derive(Clone)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn every_crate_and_binary_of_the_workspace_is_one_of_the_service_s_own() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();

    let mut names: Vec<String> = fs::read_dir(crates)
        .unwrap()
        .map(|entry| entry.unwrap().path().join("Cargo.toml"))
        .filter(|manifest| manifest.exists())
        .flat_map(|manifest| {
            fs::read_to_string(manifest)
                .unwrap()
                .lines()
                .filter_map(|line| line.strip_prefix("name = \""))
                .map(|name| name.trim_end_matches('"').to_owned())
                .collect::<Vec<_>>()
        })
        .collect();
    names.sort();

    assert_eq!(names, SERVICE_CRATES);
}

#[test]
fn a_failure_reaches_sentry_as_its_operation_and_code_and_writes_one_line() {
    let captured = Captured(Arc::new(Mutex::new(Vec::new())));
    let writer = captured.clone();
    let _logs = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(json_lines(move || writer.clone())),
    );

    let events = sentry::test::with_captured_events(|| {
        report_failure("ledger.open", "refused", Some("28000"));
    });

    assert_eq!(events.len(), 1);
    let event = &events[0];
    assert_eq!(
        (
            event.level,
            event.message.as_deref(),
            &event.fingerprint[..],
            event.exception.values.len()
        ),
        (
            sentry::Level::Error,
            Some("ledger.open"),
            &["ledger.open".into(), "refused".into()][..],
            0
        )
    );
    assert_eq!(
        event.tags,
        [
            ("code", "refused"),
            ("operation", "ledger.open"),
            ("sqlstate", "28000")
        ]
        .map(|(tag, value)| (tag.to_owned(), value.to_owned()))
        .into()
    );
    let output = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    let mut line: Value = serde_json::from_str(output.trim_end()).unwrap();
    assert!(
        line.as_object_mut()
            .unwrap()
            .remove("timestamp")
            .unwrap()
            .is_string()
    );
    assert_eq!(
        line,
        json!({
            "level": "ERROR",
            "message": "ledger.open failed",
            "operation": "ledger.open",
            "code": "refused",
            "sqlstate": "28000",
            "sentry_event_id": event.event_id.simple().to_string(),
        })
    );
}

#[test]
fn a_monitor_check_in_sends_in_progress_then_ok_or_error() {
    let collect = |envelopes: Vec<sentry::Envelope>| -> Vec<MonitorCheckIn> {
        envelopes
            .into_iter()
            .flat_map(|envelope| envelope.items().cloned().collect::<Vec<_>>())
            .filter_map(|item| match item {
                EnvelopeItem::MonitorCheckIn(check_in) => Some(check_in),
                _ => None,
            })
            .collect()
    };

    let mut options = sentry::ClientOptions::new();
    options.environment = Some("production".into());
    let envelopes = sentry::test::with_captured_envelopes_options(
        || {
            let ok = start_monitor_check_in("subscriptions-hourly-sweep", 60);
            ok.finish(true);
            let failed = start_monitor_check_in("subscriptions-hourly-sweep", 60);
            failed.finish(false);
            let dropped = start_monitor_check_in("subscriptions-hourly-sweep", 60);
            drop(dropped);
        },
        options,
    );

    let check_ins = collect(envelopes);
    assert_eq!(check_ins.len(), 6);
    assert_eq!(check_ins[0].check_in_id, check_ins[1].check_in_id);
    assert_eq!(check_ins[2].check_in_id, check_ins[3].check_in_id);
    assert_eq!(check_ins[4].check_in_id, check_ins[5].check_in_id);
    assert_ne!(check_ins[0].check_in_id, check_ins[2].check_in_id);
    assert_eq!(
        check_ins
            .iter()
            .map(|check_in| (
                check_in.monitor_slug.as_str(),
                check_in.environment.as_deref(),
                check_in.status,
                check_in.duration.is_some(),
                check_in
                    .monitor_config
                    .as_ref()
                    .map(|config| config.schedule.clone()),
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                "subscriptions-hourly-sweep",
                Some("production"),
                MonitorCheckInStatus::InProgress,
                false,
                Some(MonitorSchedule::Interval {
                    value: 60,
                    unit: MonitorIntervalUnit::Minute,
                }),
            ),
            (
                "subscriptions-hourly-sweep",
                Some("production"),
                MonitorCheckInStatus::Ok,
                true,
                Some(MonitorSchedule::Interval {
                    value: 60,
                    unit: MonitorIntervalUnit::Minute,
                }),
            ),
            (
                "subscriptions-hourly-sweep",
                Some("production"),
                MonitorCheckInStatus::InProgress,
                false,
                Some(MonitorSchedule::Interval {
                    value: 60,
                    unit: MonitorIntervalUnit::Minute,
                }),
            ),
            (
                "subscriptions-hourly-sweep",
                Some("production"),
                MonitorCheckInStatus::Error,
                true,
                Some(MonitorSchedule::Interval {
                    value: 60,
                    unit: MonitorIntervalUnit::Minute,
                }),
            ),
            (
                "subscriptions-hourly-sweep",
                Some("production"),
                MonitorCheckInStatus::InProgress,
                false,
                Some(MonitorSchedule::Interval {
                    value: 60,
                    unit: MonitorIntervalUnit::Minute,
                }),
            ),
            (
                "subscriptions-hourly-sweep",
                Some("production"),
                MonitorCheckInStatus::Error,
                true,
                Some(MonitorSchedule::Interval {
                    value: 60,
                    unit: MonitorIntervalUnit::Minute,
                }),
            ),
        ]
    );
}
