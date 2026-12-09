use analytics_domain::{Kind, Metric, Pool, Provider, Rule, RuleId, Rules, Severity, Shares};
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

#[test]
fn the_shipped_rules_file_loads_with_no_rules() {
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/rules.toml");

    assert_eq!(rules_file::load(&shipped), Ok(Rules::default()));
    assert_eq!(
        rules_file::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-rules.toml")),
        Err(RulesFileError {
            rule: None,
            problem: Problem::Unreadable,
        })
    );
}

#[test]
fn the_whole_first_catalog_loads_each_rule_with_its_kind_numbers_and_subjects() {
    let catalog = r#"
# The rules the owner is alerted on, one [[rules]] table each: docs/foundation/analytics-service.md §5.3 holds the catalog.

[[rules]]
id = "ai.free_day.level"
kind = "level"
metric = "ai.pool.spent"
subject = "free_day"
warning = 80
critical = 95

[[rules]]
id = "ai.free_day.runway"
kind = "runway"
metric = "ai.pool.spent"
subject = "free_day"
window = "60min"
lead = "60min"
severity = "warning"

[[rules]]
id = "ai.free_month.level"
kind = "level"
metric = "ai.pool.spent"
subject = "free_month"
warning = 80
critical = 95

[[rules]]
id = "ai.free_month.runway"
kind = "runway"
metric = "ai.pool.spent"
subject = "free_month"
window = "24h"
lead = "1d"
severity = "warning"

[[rules]]
id = "ai.background_month.level"
kind = "level"
metric = "ai.pool.spent"
subject = "background_month"
warning = 95

[[rules]]
id = "ai.fuse.open"
kind = "flag"
metric = "ai.fuse.paused"
subject = "each"
duration = "1min"
severity = "critical"

[[rules]]
id = "one.refund"
kind = "count"
metric = "one.periods_refunded"
window = "1d"
reaches = 1
severity = "warning"
"#;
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
        rules_file::parse(catalog),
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
        rules_file::parse(&runway("10min")).map(|rules| rules.all()[0].kind()),
        Ok(Kind::Runway {
            window: Duration::from_secs(600),
            lead: Duration::from_secs(3600),
            severity: Severity::Warning,
        })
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
