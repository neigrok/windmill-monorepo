use std::cmp::Reverse;
use std::sync::Arc;

use device_kit::day::LocalDay;
use device_kit::errors::DayError;
use device_kit::zone::Zone;
use product_roadmap::time::EpochMillis;

use crate::board::BoardRow;

// In the order in which the two would happen at one time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MomentKind {
    Added,
    Completed,
}

// Something that happened to a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepMoment {
    kind: MomentKind,
    row: Arc<BoardRow>,
    at: EpochMillis,
}

impl StepMoment {
    const ADDED_TOGETHER_MS: u64 = 60_000;

    pub fn new(kind: MomentKind, row: &Arc<BoardRow>, at: EpochMillis) -> StepMoment {
        StepMoment {
            kind,
            row: Arc::clone(row),
            at,
        }
    }

    pub fn kind(&self) -> MomentKind {
        self.kind
    }

    pub fn row(&self) -> &BoardRow {
        &self.row
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }

    // Whether its step was added within a minute after another, as the steps of one paste are.
    pub fn is_added_with(&self, first: &StepMoment) -> bool {
        match (self.kind, first.kind) {
            (MomentKind::Added, MomentKind::Added) => {
                let later_by = self.at.millis().checked_sub(first.at.millis());
                later_by.is_some_and(|later_by| later_by < StepMoment::ADDED_TOGETHER_MS)
            }
            (MomentKind::Completed, _) | (_, MomentKind::Completed) => false,
        }
    }
}

// What happened to some steps, as far as the phone holds a time for it, the latest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    moments: Vec<StepMoment>,
}

impl Activity {
    // The steps come in authored order. What happened at one time is told as if one thing had followed the other: a completion after an adding, and a later step after an earlier one.
    pub fn new(rows: &[Arc<BoardRow>]) -> Activity {
        let moments = rows.iter().rev().flat_map(|row| {
            let completed = row.completed_at().map(|at| (MomentKind::Completed, at));
            let added = row.created_at().map(|at| (MomentKind::Added, at));

            let moments = [completed, added].into_iter().flatten();
            moments.map(|(kind, at)| StepMoment::new(kind, row, at))
        });

        let mut moments: Vec<StepMoment> = moments.collect();
        moments.sort_by_key(|moment| Reverse((moment.at, moment.kind)));

        Activity { moments }
    }

    pub fn moments(&self) -> &[StepMoment] {
        &self.moments
    }

    // Under the days on which it happened in a zone, but for those on which nothing did. What a clock dated after today counts as today's.
    pub fn days(&self, today: LocalDay, zone: &Zone) -> Result<Vec<ActivityDay>, DayError> {
        let yesterday_began = zone.start(today.plus_days(-1)?).millis();
        let today_began = zone.start(today).millis();
        let day = |moment: &StepMoment| {
            let at = i64::try_from(moment.at.millis()).unwrap_or(i64::MAX);
            if at >= today_began {
                return DayName::Today;
            }
            if at >= yesterday_began {
                return DayName::Yesterday;
            }
            DayName::Earlier
        };

        let days = self.moments.chunk_by(|later, earlier| day(later) == day(earlier));
        let days = days.filter_map(|moments| {
            let last = moments.first()?;
            Some(ActivityDay::new(day(last), moments))
        });
        Ok(days.collect())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayName {
    Today,
    Yesterday,
    Earlier,
}

// What happened on a day, or on all the days before yesterday, the latest first. A row tells of one moment, or of the many steps that were added together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityDay {
    name: DayName,
    rows: Vec<Vec<StepMoment>>,
}

impl ActivityDay {
    const MOST_ADDED_APART: usize = 3;

    // Which steps were added together is counted from the first of them, so one that comes a moment later joins the row that is there.
    pub fn new(name: DayName, moments: &[StepMoment]) -> ActivityDay {
        let mut rows = Vec::new();
        let mut left = moments;
        while let Some(first) = left.last() {
            let together = left.iter().rev().take_while(|moment| moment.is_added_with(first));
            let (later, run) = left.split_at(left.len() - together.count().max(1));

            match run.len() > ActivityDay::MOST_ADDED_APART {
                true => rows.push(run.to_vec()),
                false => rows.extend(run.iter().rev().map(|moment| vec![moment.clone()])),
            }
            left = later;
        }
        rows.reverse();

        ActivityDay { name, rows }
    }

    pub fn name(&self) -> DayName {
        self.name
    }

    pub fn rows(&self) -> &[Vec<StepMoment>] {
        &self.rows
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use device_kit::zone::ZoneTables;
    use product_roadmap::ids::StepId;
    use product_roadmap::reads::graph::StepState;
    use product_roadmap::records::Step;
    use product_roadmap::time::{RecordStamp, Stamp};
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::{Value, json};

    use crate::open::OpenRoadmap;
    use crate::roadmap_names::RoadmapNames;

    use super::*;

    #[test]
    fn a_roadmap_and_each_of_its_steps_tell_what_happened_as_the_shared_cases_say() {
        let cases = include_str!("../../../../api-contract/roadmap/domain/activity.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

        for case in &cases {
            let input = &case["input"];
            let records: Vec<RoadmapRecord> =
                serde_json::from_value(input["trees"].clone()).unwrap();
            let names = Names::new(&records, None).unwrap();
            let account = RoadmapRecord::account(&records, &names).unwrap();
            let tree = names.id(input["tree"].as_str().unwrap()).unwrap();
            let step = input["step"].as_str().map(|step| StepId::new(step).unwrap());

            let open = OpenRoadmap::new(account, &RoadmapNames::default(), tree, true);
            let told = open.map(|open| {
                let activity = open.activity(step.as_ref());
                let moments = activity.moments().iter().map(|moment| {
                    let kind = match moment.kind() {
                        MomentKind::Added => "created",
                        MomentKind::Completed => "completed",
                    };
                    json!({ "kind": kind, "step": moment.row().step().as_str(), "at": moment.at().millis() })
                });
                moments.collect::<Vec<Value>>()
            });
            assert_eq!(json!(told), case["expect"], "{}", case["name"]);
        }
        assert_eq!(cases.len(), 12);
    }

    // Steps with the times at which they were added and completed, and the days by name with what each shows.
    fn shown(steps: &[(&str, u64, Option<u64>)]) -> Vec<String> {
        let rows = steps.iter().map(|(name, added_at, completed_at)| {
            let born = RecordStamp::Minted(Stamp::new(*added_at, 0, "r_phone"));
            let step = Step::new(StepId::new(name).unwrap(), born);
            let state = match completed_at {
                Some(_) => StepState::Complete,
                None => StepState::Available,
            };
            Arc::new(
                BoardRow::new(&step, state).with_completed_at(completed_at.map(EpochMillis::new)),
            )
        });
        let activity = Activity::new(&rows.collect::<Vec<Arc<BoardRow>>>());

        let tables = ZoneTables::open(Path::new("/usr/share/zoneinfo")).unwrap();
        let berlin = tables.zone("Europe/Berlin").unwrap();
        let today = LocalDay::new("2026-07-01").unwrap();
        let said = |moment: &StepMoment| match moment.kind() {
            MomentKind::Added => format!("+{}", moment.row().step().as_str()),
            MomentKind::Completed => format!("✓{}", moment.row().step().as_str()),
        };

        let days = activity.days(today, &berlin).unwrap();
        let days = days.iter().map(|day| {
            let rows = day.rows().iter().map(|moments| {
                let steps: Vec<String> = moments.iter().map(said).collect();
                match steps.len() {
                    1 => steps[0].clone(),
                    _ => format!("[{}]", steps.join(" ")),
                }
            });
            format!(
                "{:?}: {}",
                day.name(),
                rows.collect::<Vec<String>>().join(", ")
            )
        });
        days.collect()
    }

    #[test]
    fn what_happened_stands_under_the_person_s_own_days() {
        let midnight = 1_782_856_800_000;
        let day = 86_400_000;

        let steps = [
            ("Last month", midnight - 30 * day, Some(midnight - day - 1)),
            ("Yesterday", midnight - day, Some(midnight - 1)),
            ("Today", midnight, None),
            ("Clock ahead", midnight + 400 * day, None),
            ("Broken clock", u64::MAX, None),
        ];
        assert_eq!(
            shown(&steps),
            [
                "Today: +Broken clock, +Clock ahead, +Today",
                "Yesterday: ✓Yesterday, +Yesterday",
                "Earlier: ✓Last month, +Last month",
            ]
        );

        assert_eq!(shown(&steps[..1]), ["Earlier: ✓Last month, +Last month"]);
        assert_eq!(shown(&[]), Vec::<String>::new());
    }

    #[test]
    fn more_than_three_steps_added_within_a_minute_of_the_first_share_a_row() {
        let noon = 1_782_900_000_000;
        let steps = |added: &[u64]| -> Vec<(&str, u64, Option<u64>)> {
            let names = ["one", "two", "three", "four", "five", "six"];
            names.into_iter().zip(added).map(|(name, after)| (name, noon + after, None)).collect()
        };

        assert_eq!(
            shown(&steps(&[0, 0, 59_999])),
            ["Today: +three, +two, +one"]
        );
        assert_eq!(
            shown(&steps(&[0, 0, 0, 59_999])),
            ["Today: [+four +three +two +one]"]
        );
        // The minute is that of the first step, not of the one before.
        assert_eq!(
            shown(&steps(&[0, 30_000, 59_999, 60_000, 90_000])),
            ["Today: +five, +four, +three, +two, +one"]
        );
        assert_eq!(
            shown(&steps(&[0, 60_000, 60_001, 60_002, 60_003, 200_000])),
            ["Today: +six, [+five +four +three +two], +one"]
        );
    }

    #[test]
    fn a_completion_parts_the_steps_that_were_added_before_it_from_those_after() {
        let noon = 1_782_900_000_000;
        let steps = [
            ("one", noon, Some(noon + 2_000)),
            ("two", noon, None),
            ("three", noon, None),
            ("four", noon, None),
            ("five", noon + 3_000, None),
        ];

        assert_eq!(
            shown(&steps),
            ["Today: +five, ✓one, [+four +three +two +one]"]
        );
    }
}
