use analytics_domain::{Kind, LEVEL_MARGIN, Metric, Rule, RuleId, Rules, Severity, Shares, Unfit};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::path::Path;
use std::time::Duration;
use toml::{Spanned, Value};

// Why the rules file does not load, told by the rule's position and a field's name, never by a value written in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesFileError {
    pub rule: Option<Place>,
    pub problem: Problem,
}

// A rule's index among the file's [[rules]] tables, and its id when it has one that is valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub index: usize,
    pub id: Option<RuleId>,
}

// A field is named only by the loader's own name for it; one it does not know is told by its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Unreadable,
    Layout {
        line: usize,
    },
    UnknownField {
        line: usize,
    },
    Invalid(&'static str),
    Missing(&'static str),
    NotTaken {
        field: &'static str,
        kind: &'static str,
    },
    UnknownKind,
    UnknownMetric,
    UnknownSubject,
    WrongMetric,
    Shares,
    DuplicateId,
}

impl fmt::Display for RulesFileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.rule {
            None => formatter.write_str("rules file: ")?,
            Some(Place { index, id: None }) => write!(formatter, "rules[{index}]: ")?,
            Some(Place {
                index,
                id: Some(id),
            }) => write!(formatter, "rules[{index}] ({}): ", id.as_str())?,
        }
        match &self.problem {
            Problem::Unreadable => formatter.write_str("cannot be read"),
            Problem::Layout { line } => {
                write!(formatter, "line {line} is not TOML of [[rules]] tables")
            }
            Problem::UnknownField { line } => write!(formatter, "unknown field on line {line}"),
            Problem::Invalid(name) => {
                write!(formatter, "field `{name}` holds a value it cannot take")
            }
            Problem::Missing(name) => write!(formatter, "missing field `{name}`"),
            Problem::NotTaken { field, kind } => {
                write!(formatter, "a {kind} rule takes no field `{field}`")
            }
            Problem::UnknownKind => formatter.write_str("unknown kind"),
            Problem::UnknownMetric => formatter.write_str("unknown metric"),
            Problem::UnknownSubject => formatter.write_str("unknown subject for its metric"),
            Problem::WrongMetric => formatter.write_str("its kind does not fit its metric"),
            Problem::Shares => write!(
                formatter,
                "its shares are not a warning, a critical or both, each above {LEVEL_MARGIN} and at most 100, \
                 warning below critical"
            ),
            Problem::DuplicateId => formatter.write_str("an earlier rule has its id"),
        }
    }
}

impl std::error::Error for RulesFileError {}

impl Problem {
    // The problem's name from a closed set, as `config.load` reports it.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Unreadable => "unreadable",
            Self::Layout { .. } => "layout",
            Self::UnknownField { .. } => "unknown_field",
            Self::Invalid(_) => "invalid",
            Self::Missing(_) => "missing",
            Self::NotTaken { .. } => "not_taken",
            Self::UnknownKind => "unknown_kind",
            Self::UnknownMetric => "unknown_metric",
            Self::UnknownSubject => "unknown_subject",
            Self::WrongMetric => "wrong_metric",
            Self::Shares => "shares",
            Self::DuplicateId => "duplicate_id",
        }
    }

    // The field the problem names, by the loader's own name for it.
    pub fn field(&self) -> Option<&'static str> {
        match self {
            Self::Invalid(field) | Self::Missing(field) | Self::NotTaken { field, .. } => {
                Some(field)
            }
            _ => None,
        }
    }

    // The line the problem is on, when only a line can tell it.
    pub fn line(&self) -> Option<usize> {
        match self {
            Self::Layout { line } | Self::UnknownField { line } => Some(*line),
            _ => None,
        }
    }
}

// The rules file (spec §5.1): one [[rules]] table for each rule.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    rules: Vec<Entry>,
}

// The fields a rule may write, by the names the loader tells them by.
const FIELDS: [&str; 11] = [
    "id", "kind", "metric", "subject", "warning", "critical", "severity", "window", "lead",
    "duration", "reaches",
];

// Every field is optional to serde, so the kind that needs a missing one names it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: Option<String>,
    kind: Option<String>,
    metric: Option<String>,
    subject: Option<String>,
    warning: Option<u8>,
    critical: Option<u8>,
    severity: Option<String>,
    window: Option<String>,
    lead: Option<String>,
    duration: Option<String>,
    reaches: Option<i64>,
}

// Where each rule and each of its fields sit in the text, so a serde error is told by its rule and field.
#[derive(Deserialize)]
struct Layout {
    #[serde(default)]
    rules: Vec<Spanned<BTreeMap<Spanned<String>, Spanned<Value>>>>,
}

pub fn load(path: &Path) -> Result<Rules, RulesFileError> {
    let text = std::fs::read_to_string(path).map_err(|_| RulesFileError {
        rule: None,
        problem: Problem::Unreadable,
    })?;
    parse(&text)
}

pub fn parse(text: &str) -> Result<Rules, RulesFileError> {
    let layout: Layout = toml::from_str(text).map_err(|error| RulesFileError {
        rule: None,
        problem: Problem::Layout {
            line: line(text, error.span().unwrap_or_default().start),
        },
    })?;
    let file: File = toml::from_str(text)
        .map_err(|error| layout.locate(text, error.span().unwrap_or_default()))?;
    let mut rules = Vec::new();
    for (index, entry) in file.rules.into_iter().enumerate() {
        let id = entry.id.as_deref().and_then(RuleId::new);
        rules.push(entry.rule().map_err(|problem| RulesFileError {
            rule: Some(Place { index, id }),
            problem,
        })?);
    }
    let ids: Vec<RuleId> = rules.iter().map(|rule| rule.id().clone()).collect();
    Rules::new(rules).map_err(|index| RulesFileError {
        rule: Some(Place {
            index,
            id: Some(ids[index].clone()),
        }),
        problem: Problem::DuplicateId,
    })
}

impl Layout {
    // A serde error's span lies on a field's key when the field is unknown, and on its value when it cannot take it.
    fn locate(&self, text: &str, span: Range<usize>) -> RulesFileError {
        let within = |outer: Range<usize>| outer.start <= span.start && span.end <= outer.end;
        let unknown = Problem::UnknownField {
            line: line(text, span.start),
        };
        for (index, rule) in self.rules.iter().enumerate() {
            let fields = rule.get_ref();
            let id = fields
                .iter()
                .find(|(key, _)| key.get_ref() == "id")
                .and_then(|(_, value)| value.get_ref().as_str())
                .and_then(RuleId::new);
            let place = Some(Place { index, id });
            for (key, value) in fields {
                if within(key.span()) {
                    return RulesFileError {
                        rule: place,
                        problem: unknown,
                    };
                }
                if within(value.span()) {
                    let known = FIELDS.into_iter().find(|field| field == key.get_ref());
                    return RulesFileError {
                        rule: place,
                        problem: known.map_or(unknown, Problem::Invalid),
                    };
                }
            }
        }
        RulesFileError {
            rule: None,
            problem: unknown,
        }
    }
}

impl Entry {
    fn rule(self) -> Result<Rule, Problem> {
        let Self {
            id,
            kind,
            metric,
            subject,
            warning,
            critical,
            severity,
            window,
            lead,
            duration,
            reaches,
        } = self;
        let id = RuleId::new(id.as_deref().ok_or(Problem::Missing("id"))?)
            .ok_or(Problem::Invalid("id"))?;
        let read_severity = || {
            Severity::parse(severity.as_deref().ok_or(Problem::Missing("severity"))?)
                .ok_or(Problem::Invalid("severity"))
        };
        let read_span = |field: &'static str, written: &Option<String>| {
            span(written.as_deref().ok_or(Problem::Missing(field))?).ok_or(Problem::Invalid(field))
        };
        let read_reaches = || match reaches {
            None => Err(Problem::Missing("reaches")),
            Some(number) if number >= 1 => Ok(number),
            Some(_) => Err(Problem::Invalid("reaches")),
        };
        let kind = match kind.as_deref().ok_or(Problem::Missing("kind"))? {
            "level" => Kind::Level {
                shares: Shares::new(warning, critical).ok_or(Problem::Shares)?,
            },
            "runway" => Kind::Runway {
                window: read_span("window", &window)?,
                lead: read_span("lead", &lead)?,
                severity: read_severity()?,
            },
            "flag" => Kind::Flag {
                duration: read_span("duration", &duration)?,
                severity: read_severity()?,
            },
            "count" => Kind::Count {
                window: read_span("window", &window)?,
                reaches: read_reaches()?,
                severity: read_severity()?,
            },
            _ => return Err(Problem::UnknownKind),
        };
        let takes: &[&str] = match kind {
            Kind::Level { .. } => &["warning", "critical"],
            Kind::Runway { .. } => &["window", "lead", "severity"],
            Kind::Flag { .. } => &["duration", "severity"],
            Kind::Count { .. } => &["window", "reaches", "severity"],
        };
        let written = [
            ("warning", warning.is_some()),
            ("critical", critical.is_some()),
            ("severity", severity.is_some()),
            ("window", window.is_some()),
            ("lead", lead.is_some()),
            ("duration", duration.is_some()),
            ("reaches", reaches.is_some()),
        ];
        if let Some((field, _)) = written
            .into_iter()
            .find(|(field, written)| *written && !takes.contains(field))
        {
            return Err(Problem::NotTaken {
                field,
                kind: kind.as_str(),
            });
        }
        let key = metric.as_deref().ok_or(Problem::Missing("metric"))?;
        let every: Vec<Metric> = Metric::every()
            .into_iter()
            .filter(|metric| metric.key() == key)
            .collect();
        if every.is_empty() {
            return Err(Problem::UnknownMetric);
        }
        let subjects: Vec<Metric> = match subject.as_deref() {
            Some("each") => every
                .into_iter()
                .filter(|metric| metric.subject().is_some())
                .collect(),
            None if every.iter().any(|metric| metric.subject().is_some()) => {
                return Err(Problem::Missing("subject"));
            }
            subject => Metric::parse(key, subject).into_iter().collect(),
        };
        if subjects.is_empty() {
            return Err(Problem::UnknownSubject);
        }
        Rule::new(id, kind, subjects).map_err(|unfit| match unfit {
            Unfit::Metric => Problem::WrongMetric,
            Unfit::RunwayWindow | Unfit::DayCountWindow => Problem::Invalid("window"),
        })
    }
}

// A whole number of minutes, hours or days with no leading zero, written `60min`, `24h` or `1d`, of at most a year.
fn span(written: &str) -> Option<Duration> {
    let (number, unit) =
        written.split_at(written.find(|character: char| !character.is_ascii_digit())?);
    let unit = match unit {
        "min" => 60,
        "h" => 3_600,
        "d" => 86_400,
        _ => return None,
    };
    if number.is_empty() || number.starts_with('0') {
        return None;
    }
    let seconds = number.parse::<u64>().ok()?.checked_mul(unit)?;
    (seconds <= 366 * 86_400).then(|| Duration::from_secs(seconds))
}

// The line the text's byte `at` lies on, counted from 1.
fn line(text: &str, at: usize) -> usize {
    text.get(..at)
        .map_or(1, |before| before.matches('\n').count() + 1)
}
