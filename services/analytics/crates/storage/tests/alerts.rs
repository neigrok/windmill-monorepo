use analytics_domain::{
    Acknowledgement, Alert, AlertId, ChatDigest, Event, Facts, Firing, Metric, Pool, Provider,
    RuleId, Sample, Sent, Severity, State, UnixMillis, Verdict,
};
use analytics_storage::{Alerts, Batch, Lock, LockAttempt, Shown, Store, StoreError, Stored};
use sqlx::{Connection, PgConnection};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Database {
    name: String,
    url: String,
    source: String,
}

impl Database {
    async fn new() -> Self {
        let source = std::env::var("ANALYTICS_TEST_DATABASE_URL")
            .expect("storage tests need a disposable PostgreSQL in ANALYTICS_TEST_DATABASE_URL");
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("analytics_alerts_{}_{nanos}_{next}", std::process::id());
        let mut admin = PgConnection::connect(&source).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut admin)
            .await
            .unwrap();
        let (base, _) = source.rsplit_once('/').unwrap();
        Self {
            url: format!("{base}/{name}"),
            name,
            source,
        }
    }

    // A store over the migrated database, and the lock taken on it.
    async fn locked(&self) -> (Store, Lock) {
        let store = Store::new(&self.url).unwrap();
        let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
        session.migrate().await.unwrap();
        let LockAttempt::Held(lock) = session.try_lock().await.unwrap() else {
            panic!("the lock is free");
        };
        (store, lock)
    }

    async fn admin(&self) -> PgConnection {
        PgConnection::connect(&self.url).await.unwrap()
    }

    async fn finish(self) {
        let mut admin = PgConnection::connect(&self.source).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {} WITH (FORCE)",
            self.name
        )))
        .execute(&mut admin)
        .await
        .unwrap();
    }
}

fn minute(minutes: i64) -> UnixMillis {
    UnixMillis(1_796_774_400_000 + minutes * 60_000)
}

fn alert(rule: &str, subject: Metric, severity: Severity, facts: Facts) -> Alert {
    Alert::open(
        RuleId::new(rule).unwrap(),
        subject,
        Firing::new(severity, facts, minute(0)),
        minute(0),
    )
}

fn level() -> Facts {
    Facts::Level {
        spent: 960_000_000,
        held: 15_000_000,
        limit: 1_000_000_000,
        resets_at: minute(1440),
    }
}

async fn committed(lock: &mut Lock, alerts: Vec<Alert>) -> Vec<AlertId> {
    let mut batch = Batch::default();
    for alert in alerts {
        batch.open(alert);
    }
    lock.commit(batch).await.unwrap()
}

#[tokio::test]
async fn an_alert_round_trips_through_its_row_with_each_kind_of_facts_and_what_was_last_sent() {
    let database = Database::new().await;
    let (store, mut lock) = database.locked().await;
    let runway = Facts::Runway {
        spent: 400_000_000,
        limit: 1_000_000_000,
        resets_at: minute(1440),
        reaches_at: Some(minute(300)),
    };
    let unreached = Facts::Runway {
        spent: 100_000_000,
        limit: 1_000_000_000,
        resets_at: minute(1440),
        reaches_at: None,
    };
    let mut lived = alert(
        "ai.free_day.level",
        Metric::PoolSpent(Pool::FreeDay),
        Severity::Warning,
        level(),
    );
    lived.update(
        Verdict::Firing(Firing {
            lower: 2,
            clear: 255,
            ..Firing::new(Severity::Critical, level(), minute(5))
        }),
        minute(5),
    );
    lived.acknowledge(Severity::Critical, minute(6));
    let alerts = vec![
        lived,
        alert(
            "ai.free_month.runway",
            Metric::PoolSpent(Pool::FreeMonth),
            Severity::Warning,
            runway,
        ),
        alert(
            "ai.background_month.runway",
            Metric::PoolSpent(Pool::BackgroundMonth),
            Severity::Critical,
            unreached,
        ),
        alert(
            "ai.fuse.open",
            Metric::FusePaused(Provider::OpenAi),
            Severity::Critical,
            Facts::Flag,
        ),
        alert(
            "one.refund",
            Metric::OnePeriodsRefunded,
            Severity::Warning,
            Facts::Count { counted: 3 },
        ),
    ];
    let ids = committed(&mut lock, alerts.clone()).await;
    let sent = Sent {
        state: State::Acknowledged,
        severity: Severity::Critical,
        highest: Severity::Critical,
        repeat_at: Some(minute(36)),
    };
    let mut delivery = Batch::default();
    delivery.deliver(
        ids[0],
        sent,
        Some(Shown {
            message: 501,
            severity: Severity::Critical,
            button: false,
        }),
    );
    lock.commit(delivery).await.unwrap();
    let open = lock.open_alerts().await.unwrap();
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let unfinished = session.unfinished().await.unwrap();
    session.close().await;
    lock.release().await;

    let expected: Vec<Stored> = ids
        .iter()
        .zip(alerts)
        .enumerate()
        .map(|(index, (id, alert))| Stored {
            id: *id,
            alert: Alert {
                sent: (index == 0).then_some(sent),
                ..alert
            },
            message: (index == 0).then_some(501),
        })
        .collect();
    assert_eq!(ids, (1..=5).map(AlertId).collect::<Vec<_>>());
    assert_eq!((open.stored, open.undecodable), (expected.clone(), 0));
    assert_eq!(
        expected[0].alert.acknowledged,
        Some(Acknowledgement {
            at: minute(6),
            severity: Severity::Critical
        })
    );
    // The earliest change first: the acknowledgement at minute 6 put the first alert last.
    assert_eq!(
        unfinished
            .stored
            .iter()
            .map(|stored| stored.id.0)
            .collect::<Vec<_>>(),
        [2, 3, 4, 5, 1]
    );
    database.finish().await;
}

#[tokio::test]
async fn a_second_open_alert_for_a_rule_and_subject_is_refused_and_one_resolved_makes_room() {
    let database = Database::new().await;
    let (_, mut lock) = database.locked().await;
    let fuse = |provider| {
        alert(
            "ai.fuse.open",
            Metric::FusePaused(provider),
            Severity::Critical,
            Facts::Flag,
        )
    };
    let refund = || {
        alert(
            "one.refund",
            Metric::OnePeriodsRefunded,
            Severity::Warning,
            Facts::Count { counted: 1 },
        )
    };
    let first = committed(
        &mut lock,
        vec![fuse(Provider::Anthropic), fuse(Provider::OpenAi), refund()],
    )
    .await;

    let mut twice = Batch::default();
    twice.open(fuse(Provider::Anthropic));
    let anthropic_again = lock.commit(twice).await;
    let mut beside = Batch::default();
    beside.open(fuse(Provider::OpenAi));
    beside.open(refund());
    let with_an_open_one = lock.commit(beside).await;
    let mut resolved = lock.open_alerts().await.unwrap().stored[2].alert.clone();
    resolved.update(Verdict::Clear, minute(9));
    let mut resolve = Batch::default();
    resolve.change(first[2], &resolved);
    resolve.open(refund());
    let after_resolving = lock.commit(resolve).await;
    let open = lock.open_alerts().await.unwrap();
    lock.release().await;

    assert_eq!(first, [AlertId(1), AlertId(2), AlertId(3)]);
    assert_eq!(
        [anthropic_again, with_an_open_one]
            .map(|refused| refused.map_err(|error| error.cause().to_owned())),
        [Err("23505".to_owned()), Err("23505".to_owned())]
    );
    // The identity a refused transaction drew is spent, so the alert opened after it is the sixth.
    assert_eq!(after_resolving, Ok(vec![AlertId(6)]));
    assert_eq!(
        open.stored
            .iter()
            .map(|stored| stored.id.0)
            .collect::<Vec<_>>(),
        [1, 2, 6]
    );
    database.finish().await;
}

#[tokio::test]
async fn a_commit_on_a_lock_whose_session_ended_fails_and_writes_nothing() {
    let database = Database::new().await;
    let (store, mut lock) = database.locked().await;
    let id = committed(
        &mut lock,
        vec![alert(
            "ai.fuse.open",
            Metric::FusePaused(Provider::OpenAi),
            Severity::Critical,
            Facts::Flag,
        )],
    )
    .await[0];
    let mut admin = database.admin().await;
    sqlx::query(
        "SELECT pg_terminate_backend(pid) FROM pg_locks \
         WHERE locktype = 'advisory' AND granted AND database = (SELECT oid FROM pg_database WHERE datname = $1)",
    )
    .bind(&database.name)
    .execute(&mut admin)
    .await
    .unwrap();

    let mut batch = Batch::default();
    batch.open(alert(
        "one.refund",
        Metric::OnePeriodsRefunded,
        Severity::Warning,
        Facts::Count { counted: 1 },
    ));
    batch.deliver(
        id,
        Sent {
            state: State::Open,
            severity: Severity::Critical,
            highest: Severity::Critical,
            repeat_at: None,
        },
        None,
    );
    batch.offset(77);
    let lost = lock.commit(batch).await;
    let LockAttempt::Held(next) = store
        .connect(Duration::from_secs(2))
        .await
        .unwrap()
        .try_lock()
        .await
        .unwrap()
    else {
        panic!("the lock is free once its session ended");
    };
    let rows: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM alerts), (SELECT count(*) FROM alerts WHERE sent_state IS NOT NULL), \
         (SELECT count(*) FROM telegram_offset)",
    )
    .fetch_one(&mut admin)
    .await
    .unwrap();
    next.release().await;
    admin.close().await.unwrap();

    assert_eq!(
        lost.map_err(|error| error.cause().to_owned()),
        Err("57P01".to_owned())
    );
    assert_eq!(rows, (1, 0, 0));
    database.finish().await;
}

#[tokio::test]
async fn a_delivery_writes_only_what_was_sent_and_the_severity_its_message_shows() {
    let database = Database::new().await;
    let (_, mut lock) = database.locked().await;
    let opened = alert(
        "ai.free_day.level",
        Metric::PoolSpent(Pool::FreeDay),
        Severity::Warning,
        level(),
    );
    let id = committed(&mut lock, vec![opened.clone()]).await[0];
    let sent = |severity, repeat_at| Sent {
        state: State::Open,
        severity,
        highest: Severity::Critical,
        repeat_at,
    };
    // The sender records an escalation it loaded before the evaluation's acknowledgement committed.
    let mut acknowledged = opened.clone();
    acknowledged.acknowledge(Severity::Warning, minute(3));
    let mut acknowledgement = Batch::default();
    acknowledgement.change(id, &acknowledged);
    lock.commit(acknowledgement).await.unwrap();
    let mut first = Batch::default();
    first.deliver(
        id,
        sent(Severity::Warning, None),
        Some(Shown {
            message: 501,
            severity: Severity::Warning,
            button: true,
        }),
    );
    lock.commit(first).await.unwrap();
    let mut escalation = Batch::default();
    escalation.deliver(
        id,
        sent(Severity::Critical, Some(minute(35))),
        Some(Shown {
            message: 502,
            severity: Severity::Critical,
            button: true,
        }),
    );
    lock.commit(escalation).await.unwrap();
    let mut fell = Batch::default();
    fell.deliver(
        id,
        sent(Severity::Warning, Some(minute(35))),
        Some(Shown {
            message: 502,
            severity: Severity::Warning,
            button: true,
        }),
    );
    lock.commit(fell).await.unwrap();
    let last = Sent {
        state: State::Acknowledged,
        severity: Severity::Warning,
        highest: Severity::Critical,
        repeat_at: None,
    };
    // The acknowledgement's edit found its message gone and was sent anew, without a button.
    let mut sent_anew = Batch::default();
    sent_anew.deliver(
        id,
        last,
        Some(Shown {
            message: 503,
            severity: Severity::Warning,
            button: false,
        }),
    );
    lock.commit(sent_anew).await.unwrap();
    let mut resolution = Batch::default();
    resolution.deliver(id, last, None);
    lock.commit(resolution).await.unwrap();
    let pressed = [
        lock.pressed(id, 501).await.unwrap(),
        lock.pressed(id, 502).await.unwrap(),
        lock.pressed(id, 503).await.unwrap(),
        lock.pressed(AlertId(9), 501).await.unwrap(),
        lock.pressed(AlertId(u64::MAX), 501).await.unwrap(),
    ];
    let stored = lock.open_alerts().await.unwrap().stored.remove(0);
    lock.release().await;

    let expected = Stored {
        id,
        alert: Alert {
            sent: Some(last),
            ..acknowledged
        },
        message: Some(503),
    };
    assert_eq!(stored, expected);
    assert_eq!(
        pressed,
        [
            Some((expected.clone(), Some(Severity::Warning))),
            Some((expected.clone(), Some(Severity::Warning))),
            Some((expected, None)),
            None,
            None,
        ]
    );
    database.finish().await;
}

#[tokio::test]
async fn the_offset_moves_only_with_the_acknowledgements_it_covers() {
    let database = Database::new().await;
    let (store, mut lock) = database.locked().await;
    let opened = alert(
        "ai.fuse.open",
        Metric::FusePaused(Provider::OpenAi),
        Severity::Critical,
        Facts::Flag,
    );
    let id = committed(&mut lock, vec![opened.clone()]).await[0];
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let before = session.telegram_offset().await;
    let mut acknowledged = opened;
    acknowledged.acknowledge(Severity::Critical, minute(2));
    let mut taken = Batch::default();
    taken.change(id, &acknowledged);
    taken.offset(41);
    lock.commit(taken).await.unwrap();
    let after = session.telegram_offset().await;
    // A batch whose change fails moves neither.
    let mut refused = Batch::default();
    refused.change(AlertId(99), &acknowledged);
    refused.offset(42);
    let failed = lock.commit(refused).await;
    let after_failure = session.telegram_offset().await;
    let mut alone = Batch::default();
    alone.offset(43);
    lock.commit(alone).await.unwrap();
    let last = session.telegram_offset().await;
    let stored = lock.open_alerts().await.unwrap();
    session.close().await;
    lock.release().await;

    assert_eq!(
        [before, after, after_failure, last],
        [Ok(None), Ok(Some(41)), Ok(Some(41)), Ok(Some(43))]
    );
    assert_eq!(failed, Err(StoreError::Decode));
    assert_eq!(stored.stored[0].alert, acknowledged);
    database.finish().await;
}

#[tokio::test]
async fn a_chat_is_told_once_by_its_digest_the_first_record_stands_and_a_batch_that_fails_records_none()
 {
    let database = Database::new().await;
    let (_store, mut lock) = database.locked().await;
    let (chat, other, refused) = (
        ChatDigest([7; 32]),
        ChatDigest([8; 32]),
        ChatDigest([9; 32]),
    );
    let before = lock.told(chat).await;
    for at in [minute(1), minute(2)] {
        let mut told = Batch::default();
        told.connected(chat, at);
        lock.commit(told).await.unwrap();
    }
    let mut failing = Batch::default();
    failing.change(
        AlertId(99),
        &alert(
            "ai.fuse.open",
            Metric::FusePaused(Provider::OpenAi),
            Severity::Critical,
            Facts::Flag,
        ),
    );
    failing.connected(refused, minute(3));
    let failed = lock.commit(failing).await;
    let after = [
        lock.told(chat).await,
        lock.told(other).await,
        lock.told(refused).await,
    ];
    lock.release().await;
    let mut admin = database.admin().await;
    let rows: Vec<(Vec<u8>, i64)> =
        sqlx::query_as("SELECT chat_digest, told_at_ms FROM telegram_connected")
            .fetch_all(&mut admin)
            .await
            .unwrap();
    admin.close().await.unwrap();

    assert_eq!(before, Ok(false));
    assert_eq!(failed, Err(StoreError::Decode));
    assert_eq!(after, [Ok(true), Ok(false), Ok(false)]);
    assert_eq!(rows, [(vec![7; 32], minute(1).0)]);
    database.finish().await;
}

#[tokio::test]
async fn a_row_of_a_subject_this_build_no_longer_knows_loads_as_unknown_and_one_it_cannot_read_is_left_out_and_counted()
 {
    let database = Database::new().await;
    let (store, mut lock) = database.locked().await;
    let mut admin = database.admin().await;
    // As earlier builds left them: an alert and samples of an event since dropped from the allowlist, an alert of a
    // metric since removed, and an alert whose rule id this build refuses.
    sqlx::raw_sql(
        "INSERT INTO alerts (rule, metric, subject, opened_at_ms, changed_at_ms, severity, read_at_ms, lower_readings, \
         clear_readings, facts, counted, peak, sent_state, sent_severity, sent_highest, message_id) VALUES \
         ('events.spike', 'events.counted', 'gym_dropped_event', 1, 1, 'warning', 1, 0, 0, 'count', 9, 'warning', \
          'open', 'warning', 'warning', 77), \
         ('gone.metric', 'gone.metric', NULL, 2, 2, 'critical', 2, 0, 0, 'flag', NULL, 'critical', NULL, NULL, NULL, \
          NULL), \
         ('Not A Rule', 'one.paying', NULL, 3, 3, 'warning', 3, 0, 0, 'count', 1, 'warning', NULL, NULL, NULL, NULL); \
         INSERT INTO samples (metric, subject, read_at_ms, value) VALUES \
         ('events.counted', 'gym_dropped_event', 1000, 5), ('events.counted', 'gym_set_logged', 1000, 7);",
    )
    .execute(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    let open = lock.open_alerts().await.unwrap();
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let unfinished = session.unfinished().await.unwrap();
    let history = session
        .history(
            &[
                Metric::EventsCounted(Event::GymSetLogged),
                Metric::EventsCounted(Event::GymSessionStarted),
            ],
            UnixMillis(0),
            UnixMillis(2000),
        )
        .await;
    session.close().await;
    let pressed = [
        lock.pressed(AlertId(1), 77)
            .await
            .unwrap()
            .map(|(stored, shown)| (stored.id, shown)),
        lock.pressed(AlertId(3), 77)
            .await
            .unwrap()
            .map(|(stored, shown)| (stored.id, shown)),
    ];
    lock.release().await;

    let unknown = |id, rule: &str, severity, facts, sent, message| Stored {
        id: AlertId(id),
        alert: Alert {
            rule: RuleId::new(rule).unwrap(),
            subject: Metric::Unknown,
            opened_at: UnixMillis(id as i64),
            changed_at: UnixMillis(id as i64),
            firing: Firing {
                severity,
                facts,
                read_at: UnixMillis(id as i64),
                lower: 0,
                clear: 0,
            },
            peak: severity,
            acknowledged: None,
            resolved_at: None,
            sent,
        },
        message,
    };
    let dropped_event = unknown(
        1,
        "events.spike",
        Severity::Warning,
        Facts::Count { counted: 9 },
        Some(Sent {
            state: State::Open,
            severity: Severity::Warning,
            highest: Severity::Warning,
            repeat_at: None,
        }),
        Some(77),
    );
    let removed_metric = unknown(
        2,
        "gone.metric",
        Severity::Critical,
        Facts::Flag,
        None,
        None,
    );
    let loaded = Alerts {
        stored: vec![dropped_event, removed_metric],
        undecodable: 1,
    };
    assert_eq!([open, unfinished], [loaded.clone(), loaded]);
    assert_eq!(
        history,
        Ok(vec![(
            UnixMillis(1000),
            Sample {
                metric: Metric::EventsCounted(Event::GymSetLogged),
                value: 7
            }
        )])
    );
    assert_eq!(pressed, [Some((AlertId(1), None)), None]);
    database.finish().await;
}
