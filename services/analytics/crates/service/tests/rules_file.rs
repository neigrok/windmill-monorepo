use analytics_domain::{
    Alert, AlertId, BACKEND_READ_EVERY, Change, DAY_SETTLE, Judgement, Kind, Metric, Pool,
    Provider, ReadState, Rule, RuleId, Rules, Sample, Severity, Shares, Source, UnixMillis,
};
use analytics_service::rules_file::{self, Place, Problem, RulesFileError};
use std::path::Path;
use std::time::Duration;

fn at(index: usize, id: Option<&str>, problem: Problem) -> RulesFileError {
    RulesFileError {
        rule: Some(Place {
            index,
            id: id.map(|id| RuleId::new(id).unwrap()),
        }),
        problem,
    }
}

// The rules file the image carries.
fn shipped() -> Result<Rules, RulesFileError> {
    rules_file::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/rules.toml"))
}

fn minute(count: i64) -> UnixMillis {
    UnixMillis(1_800_000_000_000 + count * 60_000)
}

// What a reading did to an alert, as its `alert.*` line says it: opened, rose or fell at a severity, or resolved at the
// highest it reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Did {
    Opened(Severity),
    Rose(Severity),
    Fell(Severity),
    Resolved(Severity),
}

// Judges the shipped rules after each answered reading of `source` in turn, as its loop does: on the history
// `Rules::reads` names up to the reading, with every alert still open. Says what each did to the alerts of `rule`.
fn play(
    source: Source,
    readings: &[(UnixMillis, Vec<(UnixMillis, Sample)>)],
    rule: &str,
) -> Vec<(UnixMillis, Metric, Did)> {
    let rules = shipped().unwrap();
    let mut ids = (1..).map(AlertId);
    let mut kept: Vec<(UnixMillis, Sample)> = Vec::new();
    let mut open: Vec<(AlertId, Alert)> = Vec::new();
    let mut did = Vec::new();
    for (now, samples) in readings {
        kept.extend(samples);
        let reads = rules.reads(source, *now);
        let history: Vec<(UnixMillis, Sample)> = kept
            .iter()
            .copied()
            .filter(|(at, sample)| {
                reads.since <= *at && at <= now && reads.metrics.contains(&sample.metric)
            })
            .collect();
        let read = ReadState {
            source,
            last_ok: Some(*now),
        };
        let judgement = Judgement::new(&rules, read, &history, &open, *now);
        assert_eq!(judgement.retired, []);
        for alert in judgement.opened {
            if alert.rule.as_str() == rule {
                did.push((*now, alert.subject, Did::Opened(alert.severity())));
            }
            open.push((ids.next().unwrap(), alert));
        }
        for (id, alert, change) in judgement.changed {
            let said = match change {
                Change::Rose => Some(Did::Rose(alert.severity())),
                Change::Fell => Some(Did::Fell(alert.severity())),
                Change::Resolved => Some(Did::Resolved(alert.peak)),
                Change::Held | Change::Unchanged => None,
            };
            if let Some(said) = said.filter(|_| alert.rule.as_str() == rule) {
                did.push((*now, alert.subject, said));
            }
            let (_, stored) = open.iter_mut().find(|(open, _)| *open == id).unwrap();
            *stored = alert;
        }
        open.retain(|(_, alert)| alert.resolved_at.is_none());
    }
    did
}

// An AI reading's samples of one pool drawn on in its period, each at the reading's instant.
fn drawn(
    now: UnixMillis,
    pool: Pool,
    spent: i64,
    limit: i64,
    resets_at: UnixMillis,
) -> Vec<(UnixMillis, Sample)> {
    vec![
        (now, Sample::count(Metric::PoolSpent(pool), spent)),
        (now, Sample::count(Metric::PoolHeld(pool), 0)),
        (now, Sample::count(Metric::PoolLimit(pool), limit)),
        (now, Sample::instant(Metric::PoolResetsAt(pool), resets_at)),
    ]
}

#[test]
fn the_shipped_rules_file_holds_the_seven_rules_of_the_catalog_each_judged_after_its_sources_readings()
 {
    let rule = |id, kind, subjects: Vec<Metric>| {
        Rule::new(RuleId::new(id).unwrap(), kind, subjects).unwrap()
    };
    let level = |warning, critical| Kind::Level {
        shares: Shares::new(warning, critical).unwrap(),
    };
    let runway = |window: u64, lead: u64| Kind::Runway {
        window: Duration::from_secs(window * 60),
        lead: Duration::from_secs(lead * 60),
        severity: Severity::Warning,
    };

    assert_eq!(
        shipped(),
        Ok(Rules::new(vec![
            rule(
                "ai.free_day.level",
                level(Some(80), Some(95)),
                vec![Metric::PoolSpent(Pool::FreeDay)]
            ),
            rule(
                "ai.free_day.runway",
                runway(60, 60),
                vec![Metric::PoolSpent(Pool::FreeDay)]
            ),
            rule(
                "ai.free_month.level",
                level(Some(80), Some(95)),
                vec![Metric::PoolSpent(Pool::FreeMonth)]
            ),
            rule(
                "ai.free_month.runway",
                runway(24 * 60, 24 * 60),
                vec![Metric::PoolSpent(Pool::FreeMonth)]
            ),
            rule(
                "ai.background_month.level",
                level(Some(95), None),
                vec![Metric::PoolSpent(Pool::BackgroundMonth)]
            ),
            rule(
                "ai.fuse.open",
                Kind::Flag {
                    duration: Duration::from_secs(60),
                    severity: Severity::Critical,
                },
                vec![
                    Metric::FusePaused(Provider::Anthropic),
                    Metric::FusePaused(Provider::OpenAi)
                ]
            ),
            rule(
                "one.refund",
                Kind::Count {
                    window: Duration::from_secs(86_400),
                    reaches: 1,
                    severity: Severity::Warning,
                },
                vec![Metric::OnePeriodsRefunded]
            ),
        ])
        .unwrap())
    );
    assert_eq!(
        shipped()
            .unwrap()
            .all()
            .iter()
            .map(|rule| (rule.id().as_str().to_owned(), rule.source()))
            .collect::<Vec<_>>(),
        [
            ("ai.free_day.level", Source::Ai),
            ("ai.free_day.runway", Source::Ai),
            ("ai.free_month.level", Source::Ai),
            ("ai.free_month.runway", Source::Ai),
            ("ai.background_month.level", Source::Ai),
            ("ai.fuse.open", Source::Ai),
            ("one.refund", Source::Backend),
        ]
        .map(|(id, source)| (id.to_owned(), source))
    );
    assert_eq!(
        rules_file::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-rules.toml")),
        Err(RulesFileError {
            rule: None,
            problem: Problem::Unreadable,
        })
    );
}

#[test]
fn each_level_of_the_catalog_opens_at_its_shares_and_resolves_after_clear_after_readings_below_the_margin_or_at_its_reset()
 {
    // Readings a minute apart of the pool at each percent of its limit, in a period that ends at minute `ends`.
    let readings = |pool, limit: i64, used: &[i64], ends: i64| {
        (0..)
            .zip(used)
            .map(|(step, percent)| {
                let now = minute(step);
                (
                    now,
                    drawn(now, pool, limit / 100 * percent, limit, minute(ends)),
                )
            })
            .collect::<Vec<_>>()
    };
    let falling = [79, 80, 95, 91, 89, 89, 89, 74, 74, 74];
    // Two readings at 96 percent in a period that ends at minute 2, then the first reading of the next period.
    let reset = |pool, limit: i64, period: i64| {
        let next = minute(2);
        [
            readings(pool, limit, &[96, 96], 2),
            vec![(
                next,
                drawn(next, pool, limit / 100, limit, minute(2 + period)),
            )],
        ]
        .concat()
    };
    // Each pool's limit in nano-USD and its period in minutes, as the AI service's tiers give them.
    let (dollar, day, month) = (1_000_000_000, 1_440, 43_200);
    let rows = [
        ("ai.free_day.level", Pool::FreeDay, 5 * dollar, day),
        ("ai.free_month.level", Pool::FreeMonth, 100 * dollar, month),
        (
            "ai.background_month.level",
            Pool::BackgroundMonth,
            30 * dollar,
            month,
        ),
    ];

    let judged: Vec<_> = rows
        .iter()
        .map(|(rule, pool, limit, period)| {
            (
                *rule,
                (
                    play(
                        Source::Ai,
                        &readings(*pool, *limit, &falling, *period),
                        rule,
                    ),
                    play(Source::Ai, &reset(*pool, *limit, *period), rule),
                ),
            )
        })
        .collect();

    let said = |pool, step, did| (minute(step), Metric::PoolSpent(pool), did);
    let (warning, critical) = (Severity::Warning, Severity::Critical);
    let both_shares = |pool| {
        (
            vec![
                said(pool, 1, Did::Opened(warning)),
                said(pool, 2, Did::Rose(critical)),
                said(pool, 6, Did::Fell(warning)),
                said(pool, 9, Did::Resolved(critical)),
            ],
            vec![
                said(pool, 0, Did::Opened(critical)),
                said(pool, 2, Did::Resolved(critical)),
            ],
        )
    };
    let background = Pool::BackgroundMonth;
    assert_eq!(
        judged,
        [
            ("ai.free_day.level", both_shares(Pool::FreeDay)),
            ("ai.free_month.level", both_shares(Pool::FreeMonth)),
            (
                "ai.background_month.level",
                (
                    vec![
                        said(background, 2, Did::Opened(warning)),
                        said(background, 6, Did::Resolved(warning)),
                    ],
                    vec![
                        said(background, 0, Did::Opened(warning)),
                        said(background, 2, Did::Resolved(warning)),
                    ],
                ),
            ),
        ]
    );
}

#[test]
fn each_runway_of_the_catalog_opens_a_warning_once_spent_projects_its_limit_and_resolves_after_clear_after_readings_without_it_or_at_its_reset()
 {
    // Spent climbs evenly to 99 percent of the limit over the first half of the window, then stays: a reading at each
    // minute given, in a period that ends at minute `ends`.
    let readings = |pool, limit: i64, window: i64, minutes: &[i64], ends: i64| {
        minutes
            .iter()
            .map(|&step| {
                let spent = limit / 100 * 99 * step.min(window / 2) / (window / 2);
                (
                    minute(step),
                    drawn(minute(step), pool, spent, limit, minute(ends)),
                )
            })
            .collect::<Vec<_>>()
    };
    // The window holds no growth from a window and a half on, so the third reading from then resolves the alert.
    let stopped = |pool, limit, window: i64, ends| {
        let minutes: Vec<i64> = (0..=window * 3 / 2 + 2).collect();
        readings(pool, limit, window, &minutes, ends)
    };
    // The source is not read again after the alert opens until the first reading of the next period, a lead and a
    // window after the start.
    let unread = |pool, limit: i64, window: i64, lead: i64, period: i64| {
        let ends = window + lead;
        let minutes: Vec<i64> = (0..=window / 2).collect();
        [
            readings(pool, limit, window, &minutes, ends),
            vec![(
                minute(ends),
                drawn(minute(ends), pool, 0, limit, minute(ends + period)),
            )],
        ]
        .concat()
    };
    // Each pool's limit in nano-USD, then the rule's window and lead and the pool's period, in minutes.
    let (dollar, day, month) = (1_000_000_000, 1_440, 43_200);
    let rows = [
        ("ai.free_day.runway", Pool::FreeDay, 5 * dollar, 60, 60, day),
        (
            "ai.free_month.runway",
            Pool::FreeMonth,
            100 * dollar,
            day,
            day,
            month,
        ),
    ];

    let judged: Vec<_> = rows
        .iter()
        .map(|(rule, pool, limit, window, lead, period)| {
            (
                *rule,
                play(Source::Ai, &stopped(*pool, *limit, *window, *period), rule),
                play(
                    Source::Ai,
                    &unread(*pool, *limit, *window, *lead, *period),
                    rule,
                ),
            )
        })
        .collect();

    let said = |pool, step, did| (minute(step), Metric::PoolSpent(pool), did);
    let opened = Did::Opened(Severity::Warning);
    let resolved = Did::Resolved(Severity::Warning);
    let (free_day, free_month) = (Pool::FreeDay, Pool::FreeMonth);
    assert_eq!(
        judged,
        [
            (
                "ai.free_day.runway",
                vec![said(free_day, 30, opened), said(free_day, 92, resolved)],
                vec![said(free_day, 30, opened), said(free_day, 120, resolved)],
            ),
            (
                "ai.free_month.runway",
                vec![
                    said(free_month, 720, opened),
                    said(free_month, 2_162, resolved)
                ],
                vec![
                    said(free_month, 720, opened),
                    said(free_month, 2_880, resolved)
                ],
            ),
        ]
    );
}

#[test]
fn the_fuse_opens_a_critical_for_each_provider_whose_fuse_held_open_a_minute_and_resolves_once_it_closes()
 {
    let anthropic = Metric::FusePaused(Provider::Anthropic);
    let openai = Metric::FusePaused(Provider::OpenAi);
    let paused =
        |metric, step, from, through| Sample::flag(metric, (from..=through).contains(&step));
    let readings: Vec<_> = (0..=8)
        .map(|step| {
            let now = minute(step);
            (
                now,
                vec![
                    (now, paused(anthropic, step, 1, 3)),
                    (now, paused(openai, step, 2, 6)),
                ],
            )
        })
        .collect();

    assert_eq!(
        play(Source::Ai, &readings, "ai.fuse.open"),
        [
            (minute(2), anthropic, Did::Opened(Severity::Critical)),
            (minute(3), openai, Did::Opened(Severity::Critical)),
            (minute(4), anthropic, Did::Resolved(Severity::Critical)),
            (minute(7), openai, Did::Resolved(Severity::Critical)),
        ]
    );
}

#[test]
fn a_refund_opens_a_warning_once_its_closed_day_is_read_and_resolves_once_that_day_leaves_the_window()
 {
    // A day with one refund closes at minute 0 and the next, with none, a day later; each is read by the first backend
    // reading DAY_SETTLE after its close, and the backend is read every BACKEND_READ_EVERY from minute 5.
    let settle = i64::try_from(DAY_SETTLE.as_secs() / 60).unwrap();
    let every = i64::try_from(BACKEND_READ_EVERY.as_secs() / 60).unwrap();
    let day = 1_440;
    let days = [(0, 1), (day, 0)];
    let readings: Vec<_> = (0..=120)
        .map(|step| {
            let now = 5 + every * step;
            let counted = days
                .iter()
                .filter(|(closed, _)| closed + settle <= now && now - every < closed + settle)
                .map(|(closed, refunds)| {
                    (
                        minute(*closed),
                        Sample::count(Metric::OnePeriodsRefunded, *refunds),
                    )
                })
                .collect();
            (minute(now), counted)
        })
        .collect();

    assert_eq!(
        play(Source::Backend, &readings, "one.refund"),
        [
            (
                minute(settle + 5),
                Metric::OnePeriodsRefunded,
                Did::Opened(Severity::Warning)
            ),
            (
                minute(day + 5),
                Metric::OnePeriodsRefunded,
                Did::Resolved(Severity::Warning)
            ),
        ]
    );
}

#[test]
fn each_bad_rule_is_refused_by_its_position_and_its_fields_name_and_never_by_a_value_written_in_it()
{
    let fuse = "[[rules]]\nid = \"ai.fuse.open\"\nkind = \"flag\"\nmetric = \"ai.fuse.paused\"\nsubject = \"each\"\nduration = \"1min\"\nseverity = \"critical\"\n";
    let level = "[[rules]]\nid = \"ai.free_day.level\"\nkind = \"level\"\nmetric = \"ai.pool.spent\"\nsubject = \"free_day\"\nwarning = 80\ncritical = 95\n";
    let refund = "[[rules]]\nid = \"one.refund\"\nkind = \"count\"\nmetric = \"one.periods_refunded\"\nwindow = \"1d\"\nreaches = 1\nseverity = \"warning\"\n";
    let fuse_with = |from: &str, to: &str| fuse.replace(from, to);
    let level_with = |from: &str, to: &str| level.replace(from, to);
    let refund_with = |from: &str, to: &str| refund.replace(from, to);
    let runway = |window: &str| {
        format!(
            "[[rules]]\nid = \"ai.free_day.runway\"\nkind = \"runway\"\nmetric = \"ai.pool.spent\"\nsubject = \"free_day\"\nwindow = \"{window}\"\nlead = \"60min\"\nseverity = \"warning\"\n"
        )
    };
    let unknown_on = |line| Problem::UnknownField { line };
    let hidden = "3f9a1c0e7b2d48a6905e1f7c2b8d4a60";
    let vectors: Vec<(&str, String, RulesFileError)> = vec![
        (
            "an unknown field",
            format!("{fuse}{}", level_with("warning = 80", "warnin = 80")),
            at(1, Some("ai.free_day.level"), unknown_on(13)),
        ),
        (
            "an unknown field whose name is not a plain word",
            fuse_with("kind =", "\"Secret Key\" = 1\nkind ="),
            at(0, Some("ai.fuse.open"), unknown_on(3)),
        ),
        (
            "an unknown field whose name may be a secret",
            fuse_with("kind =", &format!("{hidden} = 1\nkind =")),
            at(0, Some("ai.fuse.open"), unknown_on(3)),
        ),
        (
            "a field beside the rules",
            format!("other = \"secret\"\n{fuse}"),
            RulesFileError {
                rule: None,
                problem: unknown_on(1),
            },
        ),
        (
            "a field beside the rules whose name may be a secret",
            format!("{hidden} = 1\n{fuse}"),
            RulesFileError {
                rule: None,
                problem: unknown_on(1),
            },
        ),
        (
            "a table inside a rule",
            format!("{fuse}[rules.{hidden}]\nx = 1\n"),
            at(0, Some("ai.fuse.open"), unknown_on(8)),
        ),
        (
            "a list of tables beside the rules",
            format!("{fuse}[[{hidden}]]\nx = 1\n"),
            RulesFileError {
                rule: None,
                problem: unknown_on(8),
            },
        ),
        (
            "a runway window shorter than ten readings",
            runway("9min"),
            at(0, Some("ai.free_day.runway"), Problem::Invalid("window")),
        ),
        (
            "a window over closed days no longer than a day's count waits to be read",
            refund_with("1d", "375min"),
            at(0, Some("one.refund"), Problem::Invalid("window")),
        ),
        (
            "an unknown kind",
            fuse_with("\"flag\"", "\"secret\""),
            at(0, Some("ai.fuse.open"), Problem::UnknownKind),
        ),
        (
            "an unknown metric",
            fuse_with("ai.fuse.paused", "ai.secret"),
            at(0, Some("ai.fuse.open"), Problem::UnknownMetric),
        ),
        (
            "an unknown subject",
            fuse_with("\"each\"", "\"secret\""),
            at(0, Some("ai.fuse.open"), Problem::UnknownSubject),
        ),
        (
            "each subject of a metric that has none",
            refund_with("window", "subject = \"each\"\nwindow"),
            at(0, Some("one.refund"), Problem::UnknownSubject),
        ),
        (
            "no subject for a metric that has them",
            fuse_with("subject = \"each\"\n", ""),
            at(0, Some("ai.fuse.open"), Problem::Missing("subject")),
        ),
        (
            "a level on a flag",
            level_with(
                "ai.pool.spent\"\nsubject = \"free_day",
                "ai.fuse.paused\"\nsubject = \"openai",
            ),
            at(0, Some("ai.free_day.level"), Problem::WrongMetric),
        ),
        (
            "a level on a pool's held",
            level_with("ai.pool.spent", "ai.pool.held"),
            at(0, Some("ai.free_day.level"), Problem::WrongMetric),
        ),
        (
            "a flag on a count",
            fuse_with("ai.fuse.paused\"\nsubject = \"each", "one.periods_started"),
            at(0, Some("ai.fuse.open"), Problem::WrongMetric),
        ),
        (
            "a count on the accounts paying now",
            refund_with("one.periods_refunded", "one.paying"),
            at(0, Some("one.refund"), Problem::WrongMetric),
        ),
        (
            "a field its kind does not take",
            fuse_with("severity", "warning = 80\nseverity"),
            at(
                0,
                Some("ai.fuse.open"),
                Problem::NotTaken {
                    field: "warning",
                    kind: "flag",
                },
            ),
        ),
        (
            "an id an earlier rule has",
            format!(
                "{fuse}{refund}{}",
                level_with("ai.free_day.level", "ai.fuse.open")
            ),
            at(2, Some("ai.fuse.open"), Problem::DuplicateId),
        ),
        (
            "an id that is not plain",
            fuse_with("ai.fuse.open", "Secret Id"),
            at(0, None, Problem::Invalid("id")),
        ),
        (
            "an id of the wrong type",
            fuse_with("\"ai.fuse.open\"", "5"),
            at(0, None, Problem::Invalid("id")),
        ),
        (
            "no id",
            fuse_with("id = \"ai.fuse.open\"\n", ""),
            at(0, None, Problem::Missing("id")),
        ),
        (
            "no kind",
            fuse_with("kind = \"flag\"\n", ""),
            at(0, Some("ai.fuse.open"), Problem::Missing("kind")),
        ),
        (
            "a share of the wrong type",
            level_with("80", "\"secret\""),
            at(0, Some("ai.free_day.level"), Problem::Invalid("warning")),
        ),
        (
            "a share past its range",
            level_with("95", "300"),
            at(0, Some("ai.free_day.level"), Problem::Invalid("critical")),
        ),
        (
            "shares out of order",
            level_with("80", "99"),
            at(0, Some("ai.free_day.level"), Problem::Shares),
        ),
        (
            "a share within the margin",
            level_with("80", "5"),
            at(0, Some("ai.free_day.level"), Problem::Shares),
        ),
        (
            "a level without a share",
            level_with("warning = 80\ncritical = 95\n", ""),
            at(0, Some("ai.free_day.level"), Problem::Shares),
        ),
        (
            "a duration the file does not write",
            fuse_with("1min", "1 secret"),
            at(0, Some("ai.fuse.open"), Problem::Invalid("duration")),
        ),
        (
            "a duration of nothing",
            fuse_with("1min", "0min"),
            at(0, Some("ai.fuse.open"), Problem::Invalid("duration")),
        ),
        (
            "a window with a leading zero",
            refund_with("1d", "01d"),
            at(0, Some("one.refund"), Problem::Invalid("window")),
        ),
        (
            "a window longer than a year",
            refund_with("1d", "367d"),
            at(0, Some("one.refund"), Problem::Invalid("window")),
        ),
        (
            "a unit the file does not write",
            refund_with("1d", "1m"),
            at(0, Some("one.refund"), Problem::Invalid("window")),
        ),
        (
            "no window",
            refund_with("window = \"1d\"\n", ""),
            at(0, Some("one.refund"), Problem::Missing("window")),
        ),
        (
            "an unknown severity",
            fuse_with("\"critical\"", "\"secret\""),
            at(0, Some("ai.fuse.open"), Problem::Invalid("severity")),
        ),
        (
            "a count reaching nothing",
            refund_with("reaches = 1", "reaches = 0"),
            at(0, Some("one.refund"), Problem::Invalid("reaches")),
        ),
        (
            "text that is not TOML",
            fuse_with("kind = \"flag\"", "kind = \"flag\" secret"),
            RulesFileError {
                rule: None,
                problem: Problem::Layout { line: 3 },
            },
        ),
        (
            "rules that are not tables",
            "rules = [\"secret\"]\n".to_owned(),
            RulesFileError {
                rule: None,
                problem: Problem::Layout { line: 1 },
            },
        ),
    ];

    let refused: Vec<(&str, Result<Rules, RulesFileError>)> = vectors
        .iter()
        .map(|(name, text, _)| (*name, rules_file::parse(text)))
        .collect();
    let expected: Vec<(&str, Result<Rules, RulesFileError>)> = vectors
        .iter()
        .map(|(name, _, error)| (*name, Err(error.clone())))
        .collect();
    assert_eq!(refused, expected);
    let echoed: Vec<(&str, String)> = vectors
        .iter()
        .map(|(name, _, error)| (*name, error.to_string()))
        .filter(|(_, told)| told.to_lowercase().contains("secret") || told.contains(hidden))
        .collect();
    assert_eq!(echoed, []);
    let told = |name: &str| {
        vectors
            .iter()
            .find(|(named, _, _)| *named == name)
            .map(|(_, _, error)| error.to_string())
            .unwrap_or_default()
    };
    assert_eq!(
        [runway("10min"), refund_with("1d", "376min")]
            .map(|text| rules_file::parse(&text).map(|rules| rules.all()[0].kind())),
        [
            Ok(Kind::Runway {
                window: Duration::from_secs(600),
                lead: Duration::from_secs(3600),
                severity: Severity::Warning,
            }),
            Ok(Kind::Count {
                window: Duration::from_secs(376 * 60),
                reaches: 1,
                severity: Severity::Warning,
            }),
        ]
    );
    assert_eq!(
        [
            "an unknown field",
            "a field beside the rules",
            "a runway window shorter than ten readings",
            "an id that is not plain",
            "a field its kind does not take",
            "shares out of order",
            "text that is not TOML",
        ]
        .map(told),
        [
            "rules[1] (ai.free_day.level): unknown field on line 13",
            "rules file: unknown field on line 1",
            "rules[0] (ai.free_day.runway): field `window` holds a value it cannot take",
            "rules[0]: field `id` holds a value it cannot take",
            "rules[0] (ai.fuse.open): a flag rule takes no field `warning`",
            "rules[0] (ai.free_day.level): its shares are not a warning, a critical or both, each above 5 and at most \
             100, warning below critical",
            "rules file: line 3 is not TOML of [[rules]] tables",
        ]
    );
}
