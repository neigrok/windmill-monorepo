use analytics_domain::{
    Accounts, AiMoney, Alert, AlertLine, Alerting, Count, DailyReport, Day, Facts, Firing, Metric,
    Observed, Pool, PoolUse, Product, Provider, Read, ReportClock, ReportDay, ReportKind,
    ReportReads, RuleId, Sample, Severity, Source, Stretch, TimeZone, UnixMillis, Week,
    WindmillOne,
};
use analytics_storage::{
    Batch, Lock, LockAttempt, ReportDelivery, ReportId, Reports, Store, StoredReport,
};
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
        let name = format!("analytics_reports_{}_{nanos}_{next}", std::process::id());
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

// Minutes from the first instant of 2026-12-09 UTC.
fn minute(minutes: i64) -> UnixMillis {
    UnixMillis(1_796_774_400_000 + minutes * 60_000)
}

// A report of `period` whose every number shows one of the ways it can: current, stale with its reading, not read, not
// counted; and alerts and stale stretches listed and counted past their bounds.
fn a_report(period: Day) -> DailyReport {
    DailyReport {
        period,
        built_at: minute(33 * 60),
        ai: AiMoney {
            day: minute(0),
            day_pools: [
                (
                    Pool::FreeDay,
                    Read::Current(PoolUse {
                        spent: 1_250_000_000,
                        limit: Some(5_000_000_000),
                    }),
                ),
                (
                    Pool::BackgroundDay,
                    Read::Stale {
                        value: PoolUse {
                            spent: i64::MIN,
                            limit: None,
                        },
                        read_at: minute(1200),
                    },
                ),
            ],
            month_pools: [
                (Pool::FreeMonth, Read::NotRead),
                (
                    Pool::BackgroundMonth,
                    Read::Current(PoolUse {
                        spent: i64::MAX,
                        limit: Some(i64::MAX),
                    }),
                ),
            ],
            fuses: [
                (
                    Provider::Anthropic,
                    Read::Current(Duration::from_secs(22 * 60)),
                ),
                (
                    Provider::OpenAi,
                    Read::Stale {
                        value: Duration::ZERO,
                        read_at: minute(1200),
                    },
                ),
            ],
            background_hour: Read::Current(900_000_000),
            unread: Duration::from_secs(230 * 60),
        },
        accounts: Accounts {
            created: Count::Counted(7),
            week: Week::Counted { sum: 17, days: 5 },
            active: [
                (Product::Roadmap, Count::Counted(4)),
                (Product::Journal, Count::NotCounted),
                (Product::Gym, Count::NotRead),
            ],
        },
        one: WindmillOne {
            paying: Read::Stale {
                value: 3,
                read_at: minute(1860),
            },
            started: Count::Counted(1),
            refunded: Count::NotCounted,
        },
        alerts: Alerting {
            opened: 2,
            resolved: 1,
            open: 2,
            listed: vec![
                AlertLine {
                    rule: RuleId::new("ai.fuse").unwrap(),
                    subject: Metric::FusePaused(Provider::Anthropic),
                    peak: Severity::Critical,
                    opened_at: minute(-100),
                    resolved_at: None,
                },
                AlertLine {
                    rule: RuleId::new("one.refund").unwrap(),
                    subject: Metric::OnePeriodsRefunded,
                    peak: Severity::Warning,
                    opened_at: minute(600),
                    resolved_at: Some(minute(700)),
                },
                AlertLine {
                    rule: RuleId::new("backend.retired").unwrap(),
                    subject: Metric::Unknown,
                    peak: Severity::Warning,
                    opened_at: minute(1500),
                    resolved_at: None,
                },
            ],
            unlisted: u64::MAX,
            stale: vec![
                Stretch {
                    source: Source::Ai,
                    from: minute(1210),
                    until: minute(1440),
                },
                Stretch {
                    source: Source::Backend,
                    from: minute(0),
                    until: minute(1440),
                },
            ],
            unlisted_stale: 4,
        },
    }
}

#[tokio::test]
async fn the_report_clock_is_the_owners_nine_oclock_and_the_date_before_it_in_utc_chatham_st_johns_and_across_berlins_dst_days()
 {
    let database = Database::new().await;
    let (store, _lock) = database.locked().await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let clock = |due, day, start, end, next| ReportClock {
        due: UnixMillis(due),
        covers: ReportDay {
            day: Day(day),
            start: UnixMillis(start),
            end: UnixMillis(end),
        },
        next: UnixMillis(next),
    };
    let cases = [
        // A millisecond before 09:00 on 2026-12-10 UTC the report owed is still the one of 2026-12-08.
        (
            "UTC",
            1_796_893_199_999,
            clock(
                1_796_806_800_000,
                20_795,
                1_796_688_000_000,
                1_796_774_400_000,
                1_796_893_200_000,
            ),
        ),
        // At 09:00 it is the one of 2026-12-09, from midnight to midnight UTC.
        (
            "UTC",
            1_796_893_200_000,
            clock(
                1_796_893_200_000,
                20_796,
                1_796_774_400_000,
                1_796_860_800_000,
                1_796_979_600_000,
            ),
        ),
        // Chatham keeps +13:45 in December: its 09:00 on 2026-12-10 is 19:15 UTC on 2026-12-09.
        (
            "Pacific/Chatham",
            1_796_843_700_000,
            clock(
                1_796_843_700_000,
                20_796,
                1_796_724_900_000,
                1_796_811_300_000,
                1_796_930_100_000,
            ),
        ),
        (
            "Pacific/Chatham",
            1_796_843_699_999,
            clock(
                1_796_757_300_000,
                20_795,
                1_796_638_500_000,
                1_796_724_900_000,
                1_796_843_700_000,
            ),
        ),
        // St John's keeps -03:30: its 09:00 is 12:30 UTC.
        (
            "America/St_Johns",
            1_796_905_800_000,
            clock(
                1_796_905_800_000,
                20_796,
                1_796_787_000_000,
                1_796_873_400_000,
                1_796_992_200_000,
            ),
        ),
        (
            "America/St_Johns",
            1_796_905_799_999,
            clock(
                1_796_819_400_000,
                20_795,
                1_796_700_600_000,
                1_796_787_000_000,
                1_796_905_800_000,
            ),
        ),
        // Berlin's summer time starts on 2026-03-29, a date of 23 hours, reported at 07:00 UTC on 2026-03-30.
        (
            "Europe/Berlin",
            1_774_854_000_000,
            clock(
                1_774_854_000_000,
                20_541,
                1_774_738_800_000,
                1_774_821_600_000,
                1_774_940_400_000,
            ),
        ),
        // On 2026-03-29 itself 09:00 comes at 07:00 UTC, an hour earlier than the day before's, and reports 2026-03-28.
        (
            "Europe/Berlin",
            1_774_767_600_000,
            clock(
                1_774_767_600_000,
                20_540,
                1_774_652_400_000,
                1_774_738_800_000,
                1_774_854_000_000,
            ),
        ),
        // It ends on 2026-10-25, a date of 25 hours, reported at 08:00 UTC on 2026-10-26.
        (
            "Europe/Berlin",
            1_793_001_600_000,
            clock(
                1_793_001_600_000,
                20_751,
                1_792_879_200_000,
                1_792_969_200_000,
                1_793_088_000_000,
            ),
        ),
        (
            "Europe/Berlin",
            1_792_915_200_000,
            clock(
                1_792_915_200_000,
                20_750,
                1_792_792_800_000,
                1_792_879_200_000,
                1_793_001_600_000,
            ),
        ),
    ];

    let mut read = Vec::new();
    for (zone, at, _) in &cases {
        let zone = TimeZone::new((*zone).to_owned());
        read.push(session.report_clock(&zone, UnixMillis(*at)).await.unwrap());
    }

    assert_eq!(read, cases.map(|(_, _, clock)| Some(clock)));
    session.close().await;
    database.finish().await;
}

#[tokio::test]
async fn a_zone_postgres_does_not_name_or_also_reads_as_a_fixed_abbreviation_has_no_clock_and_utc_and_gmt_do()
 {
    let database = Database::new().await;
    let (store, lock) = database.locked().await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let zones = [
        "UTC",
        "GMT",
        "Europe/Berlin",
        "CET",
        "EST",
        "utc",
        "Mars/Olympus_Mons",
        "FAKE-08:59:57",
        "",
    ];

    let mut answered = Vec::new();
    for zone in zones {
        let clock = session
            .report_clock(&TimeZone::new(zone.to_owned()), minute(33 * 60))
            .await
            .unwrap();
        answered.push((zone, clock.is_some()));
    }

    assert_eq!(
        answered,
        [
            ("UTC", true),
            ("GMT", true),
            ("Europe/Berlin", true),
            ("CET", false),
            ("EST", false),
            ("utc", false),
            ("Mars/Olympus_Mons", false),
            ("FAKE-08:59:57", false),
            ("", false),
        ]
    );
    drop(lock);
    session.close().await;
    database.finish().await;
}

#[tokio::test]
async fn a_report_is_kept_once_for_its_date_and_never_after_a_later_one_and_loads_back_with_every_number_it_showed()
 {
    let database = Database::new().await;
    let (store, mut lock) = database.locked().await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let first = a_report(Day(20_796));
    let not_read = DailyReport {
        accounts: Accounts {
            created: Count::NotRead,
            week: Week::NotRead,
            active: Product::ALL.map(|product| (product, Count::NotRead)),
        },
        ..a_report(Day(20_795))
    };

    let earlier = lock
        .keep_report(ReportKind::Daily, &not_read)
        .await
        .unwrap();
    let kept = lock.keep_report(ReportKind::Daily, &first).await.unwrap();
    let again = lock
        .keep_report(
            ReportKind::Daily,
            &DailyReport {
                built_at: minute(34 * 60),
                ..first.clone()
            },
        )
        .await
        .unwrap();
    let older = lock
        .keep_report(ReportKind::Daily, &a_report(Day(20_794)))
        .await
        .unwrap();
    let mut reported = Vec::new();
    for day in [20_794, 20_796, 20_797] {
        reported.push(session.reported(ReportKind::Daily, Day(day)).await.unwrap());
    }

    let (Some(earlier), Some(kept), None, None) = (earlier, kept, again, older) else {
        panic!(
            "a date's first report is kept unless a later one is: {earlier:?} {kept:?} {again:?} {older:?}"
        );
    };
    assert_eq!(reported, [true, true, false]);
    assert_eq!(
        session.unfinished_reports().await.unwrap(),
        Reports {
            stored: vec![
                StoredReport {
                    id: earlier,
                    report: not_read,
                    parts_sent: 0,
                },
                StoredReport {
                    id: kept,
                    report: first,
                    parts_sent: 0,
                },
            ],
            undecodable: Vec::new(),
        }
    );
    session.close().await;
    database.finish().await;
}

#[tokio::test]
async fn each_part_the_sink_takes_is_recorded_and_a_report_finishes_once_whole_spared_or_undecodable()
 {
    let database = Database::new().await;
    let (store, mut lock) = database.locked().await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let mut ids = Vec::new();
    for day in [20_793, 20_794, 20_795, 20_796] {
        let kept = lock
            .keep_report(ReportKind::Daily, &a_report(Day(day)))
            .await
            .unwrap();
        ids.push(kept.unwrap());
    }
    let row = async |admin: &mut PgConnection, id: ReportId| {
        sqlx::query_as::<_, (i16, Option<i64>, Option<String>, Option<i64>)>(
            "SELECT parts_sent, sent_at_ms, finished, finished_at_ms FROM reports WHERE id = $1",
        )
        .bind(id.0 as i64)
        .fetch_one(admin)
        .await
        .unwrap()
    };
    let mut admin = database.admin().await;

    let mut batch = Batch::default();
    batch.report(
        ids[0],
        ReportDelivery::Part {
            sent: 1,
            whole: false,
        },
        minute(2000),
    );
    batch.report(ids[1], ReportDelivery::Spared, minute(2000));
    batch.report(ids[2], ReportDelivery::Undecodable, minute(2000));
    lock.commit(batch).await.unwrap();
    let after_one = [row(&mut admin, ids[0]).await, row(&mut admin, ids[3]).await];
    let mut batch = Batch::default();
    batch.report(
        ids[0],
        ReportDelivery::Part {
            sent: 2,
            whole: true,
        },
        minute(2001),
    );
    lock.commit(batch).await.unwrap();

    assert_eq!(
        after_one,
        [(1, Some(minute(2000).0), None, None), (0, None, None, None)]
    );
    assert_eq!(
        [
            row(&mut admin, ids[0]).await,
            row(&mut admin, ids[1]).await,
            row(&mut admin, ids[2]).await,
        ],
        [
            (
                2,
                Some(minute(2001).0),
                Some("sent".to_owned()),
                Some(minute(2001).0)
            ),
            (0, None, Some("spared".to_owned()), Some(minute(2000).0)),
            (
                0,
                None,
                Some("undecodable".to_owned()),
                Some(minute(2000).0)
            ),
        ]
    );
    assert_eq!(
        session.unfinished_reports().await.unwrap(),
        Reports {
            stored: vec![StoredReport {
                id: ids[3],
                report: a_report(Day(20_796)),
                parts_sent: 0,
            }],
            undecodable: Vec::new(),
        }
    );
    session.close().await;
    database.finish().await;
}

#[tokio::test]
async fn a_report_whose_numbers_this_build_cannot_read_is_listed_by_id_and_date_and_never_decoded()
{
    let database = Database::new().await;
    let (store, mut lock) = database.locked().await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let kept = lock
        .keep_report(ReportKind::Daily, &a_report(Day(20_796)))
        .await
        .unwrap()
        .unwrap();
    let mut admin = database.admin().await;
    let added: String = sqlx::query_scalar(
        "SELECT jsonb_set(numbers, '{added}', '1')::text FROM reports WHERE id = $1",
    )
    .bind(kept.0 as i64)
    .fetch_one(&mut admin)
    .await
    .unwrap();
    let renamed: String = sqlx::query_scalar(
        "SELECT replace(numbers::text, '\"free_day\"', '\"free_week\"') FROM reports WHERE id = $1",
    )
    .bind(kept.0 as i64)
    .fetch_one(&mut admin)
    .await
    .unwrap();
    let mut odd = Vec::new();
    for (day, numbers) in [
        (20_790, r#"{"ai": 1}"#),
        (20_791, "[]"),
        (20_792, added.as_str()),
        (20_793, renamed.as_str()),
    ] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO reports (kind, period, built_at_ms, numbers) \
             VALUES ('daily', date '1970-01-01' + $1::int4, 0, $2::jsonb) RETURNING id",
        )
        .bind(day)
        .bind(numbers)
        .fetch_one(&mut admin)
        .await
        .unwrap();
        odd.push((ReportId(id as u64), Day(day)));
    }

    assert_eq!(
        session.unfinished_reports().await.unwrap(),
        Reports {
            stored: vec![StoredReport {
                id: kept,
                report: a_report(Day(20_796)),
                parts_sent: 0,
            }],
            undecodable: odd,
        }
    );
    session.close().await;
    database.finish().await;
}

#[tokio::test]
async fn a_report_reads_its_utc_days_ai_samples_the_latest_paying_by_the_build_each_sources_readings_its_week_and_the_alerts_it_may_list()
 {
    let database = Database::new().await;
    let (store, mut lock) = database.locked().await;
    let mut admin = database.admin().await;
    let samples = [
        (Metric::PoolSpent(Pool::FreeDay), -1, 1),
        (Metric::PoolSpent(Pool::FreeDay), 0, 2),
        (Metric::PoolLimit(Pool::FreeDay), 0, 3),
        (Metric::PoolHeld(Pool::FreeDay), 0, 4),
        (Metric::FusePaused(Provider::Anthropic), 1435, 1),
        (Metric::FusePaused(Provider::Anthropic), 1450, 0),
        (Metric::FusePaused(Provider::Anthropic), 1451, 0),
        (Metric::PoolSpent(Pool::FreeMonth), 1430, 5),
        (Metric::PoolSpent(Pool::FreeMonth), 1975, 6),
        (Metric::PoolLimit(Pool::FreeMonth), 1975, 7),
        (Metric::OnePaying, -120, 8),
        (Metric::OnePaying, -60, 9),
        (Metric::OnePaying, 1965, 10),
        (Metric::OnePaying, 1990, 11),
    ];
    for (metric, at, value) in samples {
        sqlx::query(
            "INSERT INTO samples (metric, subject, read_at_ms, value) VALUES ($1, $2, $3, $4)",
        )
        .bind(metric.key())
        .bind(metric.subject())
        .bind(minute(at).0)
        .bind(value)
        .execute(&mut admin)
        .await
        .unwrap();
    }
    for (day, metric, value) in [
        (20_789, Metric::AccountsCreated, 1),
        (20_790, Metric::AccountsCreated, 2),
        (20_796, Metric::AccountsCreated, 3),
        (20_796, Metric::AccountsActive(Product::Gym), 4),
        (20_797, Metric::AccountsCreated, 5),
    ] {
        sqlx::query(
            "INSERT INTO day_counts (day, metric, subject, value, closes_at_ms, read_at_ms) \
             VALUES (date '1970-01-01' + $1::int4, $2, $3, $4, 0, 0)",
        )
        .bind(day)
        .bind(metric.key())
        .bind(metric.subject())
        .bind(value)
        .execute(&mut admin)
        .await
        .unwrap();
    }
    let alert = |rule: &str, opened: i64, resolved: Option<i64>| Alert {
        resolved_at: resolved.map(minute),
        ..Alert::open(
            RuleId::new(rule).unwrap(),
            Metric::FusePaused(Provider::OpenAi),
            Firing::new(Severity::Warning, Facts::Flag, minute(opened)),
            minute(opened),
        )
    };
    let alerts = [
        alert("ai.resolved_before", -300, Some(-1)),
        alert("ai.resolved_on_the_date", -300, Some(0)),
        alert("ai.open", 100, None),
    ];
    let mut batch = Batch::default();
    for alert in alerts.clone() {
        batch.open(alert);
    }
    lock.commit(batch).await.unwrap();
    let covers = ReportDay {
        day: Day(20_796),
        start: minute(0),
        end: minute(1440),
    };
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();

    let observed = session
        .observe(&ReportReads::new(covers, minute(1980)))
        .await
        .unwrap();

    let read = |at, metric, value| (minute(at), Sample { metric, value });
    assert_eq!(
        observed,
        (
            Observed {
                day: vec![
                    read(0, Metric::PoolLimit(Pool::FreeDay), 3),
                    read(0, Metric::PoolSpent(Pool::FreeDay), 2),
                    read(1430, Metric::PoolSpent(Pool::FreeMonth), 5),
                    read(1435, Metric::FusePaused(Provider::Anthropic), 1),
                    read(1450, Metric::FusePaused(Provider::Anthropic), 0),
                ],
                latest: vec![read(1965, Metric::OnePaying, 10)],
                readings: [-1, 0, 1430, 1435, 1450, 1451, 1975]
                    .map(|at| (Source::Ai, minute(at)))
                    .into_iter()
                    .chain([-60, 1965].map(|at| (Source::Backend, minute(at))))
                    .collect(),
                counts: vec![
                    (
                        Day(20_790),
                        Sample {
                            metric: Metric::AccountsCreated,
                            value: 2
                        }
                    ),
                    (
                        Day(20_796),
                        Sample {
                            metric: Metric::AccountsActive(Product::Gym),
                            value: 4
                        }
                    ),
                    (
                        Day(20_796),
                        Sample {
                            metric: Metric::AccountsCreated,
                            value: 3
                        }
                    ),
                ],
                alerts: alerts[1..].to_vec(),
            },
            0
        )
    );
    session.close().await;
    database.finish().await;
}
