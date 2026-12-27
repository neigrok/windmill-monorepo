use device_kit::day::{EpochMillis, LocalDay};
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    name: String,
    input: Asked,
    expect: Answered,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Asked {
    FromInstant { ms: i64, offset_seconds: i32 },
    Parse { text: String },
    Adding { day: String, days: i64 },
    DaysUntil { day: String, other: String },
    Weekday { day: String },
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
enum Answered {
    Day { day: String },
    Days { days: i64 },
    Weekday { weekday: u8 },
    Error { error: bool },
}

impl Asked {
    fn answer(self) -> Answered {
        let read = |text: String| LocalDay::new(&text).unwrap();
        let found = match self {
            Asked::FromInstant { ms, offset_seconds } => {
                LocalDay::shown(EpochMillis::new(ms), offset_seconds)
            }
            Asked::Parse { text } => LocalDay::new(&text),
            Asked::Adding { day, days } => read(day).plus_days(days),
            Asked::DaysUntil { day, other } => {
                return Answered::Days {
                    days: read(day).days_until(read(other)),
                };
            }
            Asked::Weekday { day } => {
                return Answered::Weekday {
                    weekday: read(day).weekday(),
                };
            }
        };

        match found {
            Ok(day) => Answered::Day { day: day.text() },
            Err(_) => Answered::Error { error: true },
        }
    }
}

#[test]
fn local_days_answer_every_case_of_the_kit_s_vectors() {
    let file = include_str!("../../../../../api-contract/domain-kit/time/day.json");
    let cases: Vec<Case> = serde_json::from_str(file).unwrap();
    assert_eq!(cases.len(), 74);

    let amiss: Vec<String> = cases
        .into_iter()
        .filter_map(|case| {
            let answered = case.input.answer();
            (answered != case.expect).then(|| format!("{}: {answered:?}", case.name))
        })
        .collect();
    assert_eq!(amiss, Vec::<String>::new());
}
