use crate::deeds::{ActivityRow, Deed};
use crate::errors::AskError;
use crate::ids::{StepId, TreeSeq};
use crate::reads::reader::Reader;
use crate::records::{Hue, Life, Step};
use crate::roadmap::Roadmap;
use crate::time::EpochMillis;
use crate::values::{AgentName, PageLimit};

// What a feed asks: the events after the seq it read last, the latest of them up to its limit; an empty value asks nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivityAsk {
    since: TreeSeq,
    limit: PageLimit,
}

impl ActivityAsk {
    pub const DEFAULT_LIMIT: usize = 100;
    pub const MOST: usize = 500;

    pub fn new(since: Option<&str>, limit: Option<&str>) -> Result<ActivityAsk, AskError> {
        let since = match since.filter(|asked| !asked.is_empty()) {
            None => TreeSeq::new(0),
            Some(asked) => {
                let seq = asked.parse().map_err(|_| AskError::Since {
                    got: asked.to_owned(),
                })?;
                TreeSeq::new(seq)
            }
        };
        let limit = PageLimit::new(limit, ActivityAsk::DEFAULT_LIMIT, ActivityAsk::MOST)?;

        Ok(ActivityAsk { since, limit })
    }

    pub fn since(self) -> TreeSeq {
        self.since
    }

    pub fn limit(self) -> PageLimit {
        self.limit
    }
}

// What a deed did, as the feed names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    RenamedRoadmap,
    ChangedGuide,
    Described,
    Added,
    Removed,
    Renamed,
    Recolored,
    Linked,
    Unlinked,
    AddedKind,
    RemovedKind,
    RecoloredKind,
    RenamedKind,
    DescribedKind,
}

impl Verb {
    pub fn name(self) -> &'static str {
        match self {
            Verb::RenamedRoadmap => "renamed-roadmap",
            Verb::ChangedGuide => "changed-guide",
            Verb::Described => "described",
            Verb::Added => "added",
            Verb::Removed => "removed",
            Verb::Renamed => "renamed",
            Verb::Recolored => "recolored",
            Verb::Linked => "linked",
            Verb::Unlinked => "unlinked",
            Verb::AddedKind => "added-kind",
            Verb::RemovedKind => "removed-kind",
            Verb::RecoloredKind => "recolored-kind",
            Verb::RenamedKind => "renamed-kind",
            Verb::DescribedKind => "described-kind",
        }
    }

    // What a row counts of several deeds of the verb; each about the legend or the roadmap itself says its own sentence.
    pub fn counted(self) -> Option<&'static str> {
        match self {
            Verb::Described | Verb::Added | Verb::Removed | Verb::Renamed | Verb::Recolored => {
                Some("node")
            }
            Verb::Linked | Verb::Unlinked => Some("link"),
            Verb::RenamedRoadmap
            | Verb::ChangedGuide
            | Verb::AddedKind
            | Verb::RemovedKind
            | Verb::RecoloredKind
            | Verb::RenamedKind
            | Verb::DescribedKind => None,
        }
    }

    // What the verb changes of a step that was there and stays.
    pub fn changed_part(self) -> Option<&'static str> {
        match self {
            Verb::Described => Some("description"),
            Verb::Renamed => Some("name"),
            Verb::Recolored => Some("color"),
            Verb::RenamedRoadmap
            | Verb::ChangedGuide
            | Verb::Added
            | Verb::Removed
            | Verb::Linked
            | Verb::Unlinked
            | Verb::AddedKind
            | Verb::RemovedKind
            | Verb::RecoloredKind
            | Verb::RenamedKind
            | Verb::DescribedKind => None,
        }
    }
}

// What one deed tells, named by the roadmap as it stands now: a present step's label and hue, else what the deed holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    verb: Verb,
    step: Option<StepId>,
    label: String,
    kind: Option<Hue>,
    sentence: String,
}

impl Told {
    pub fn new(roadmap: &Roadmap, deed: &Deed) -> Told {
        let present = |step: &StepId| roadmap.step(step).filter(|found| found.present());
        let label = |step: &StepId| {
            present(step).map_or_else(
                || step.as_str().to_owned(),
                |found| found.label().to_owned(),
            )
        };
        let kind = |step: &StepId| present(step).map(Step::color);
        let named = |label: &str| match label {
            "" => "a step".to_owned(),
            label => label.to_owned(),
        };

        match deed {
            Deed::RoadmapRenamed { title } => Told {
                verb: Verb::RenamedRoadmap,
                step: None,
                label: title.clone(),
                kind: None,
                sentence: match title.as_str() {
                    "" => "removed the roadmap's title".to_owned(),
                    title => format!("renamed the roadmap to {title}"),
                },
            },
            Deed::GuideChanged => Told {
                verb: Verb::ChangedGuide,
                step: None,
                label: String::new(),
                kind: None,
                sentence: "changed the guide".to_owned(),
            },
            Deed::StepDescribed { step } => Told {
                verb: Verb::Described,
                step: Some(step.clone()),
                sentence: format!("changed the description of {}", named(&label(step))),
                label: label(step),
                kind: kind(step),
            },
            Deed::StepAdded { step, label: added } => {
                let label =
                    present(step).map_or_else(|| added.clone(), |found| found.label().to_owned());
                Told {
                    verb: Verb::Added,
                    step: Some(step.clone()),
                    sentence: format!("added {}", named(&label)),
                    label,
                    kind: kind(step),
                }
            }
            Deed::StepRemoved { step } => Told {
                verb: Verb::Removed,
                step: Some(step.clone()),
                sentence: format!("removed {}", named(&label(step))),
                label: label(step),
                kind: kind(step),
            },
            Deed::StepRenamed {
                step,
                label: renamed,
            } => Told {
                verb: Verb::Renamed,
                step: Some(step.clone()),
                sentence: match renamed.as_str() {
                    "" => "cleared a step's name".to_owned(),
                    renamed => format!("renamed a step to {renamed}"),
                },
                label: renamed.clone(),
                kind: kind(step),
            },
            Deed::StepRecolored { step, hue } => Told {
                verb: Verb::Recolored,
                step: Some(step.clone()),
                sentence: format!("recolored {} {}", named(&label(step)), hue.name()),
                label: label(step),
                kind: Some(*hue),
            },
            Deed::Linked { from, to } => Told {
                verb: Verb::Linked,
                step: Some(to.clone()),
                sentence: format!("linked {} → {}", named(&label(from)), named(&label(to))),
                label: label(to),
                kind: kind(to),
            },
            Deed::Unlinked { from, to } => Told {
                verb: Verb::Unlinked,
                step: Some(to.clone()),
                sentence: format!("unlinked {} → {}", named(&label(from)), named(&label(to))),
                label: label(to),
                kind: kind(to),
            },
            Deed::KindAdded { hue, .. } => Told {
                verb: Verb::AddedKind,
                step: None,
                label: String::new(),
                kind: Some(*hue),
                sentence: format!("added a {} kind", hue.name()),
            },
            Deed::KindRemoved { .. } => Told {
                verb: Verb::RemovedKind,
                step: None,
                label: String::new(),
                kind: None,
                sentence: "removed a kind".to_owned(),
            },
            Deed::KindRecolored { hue, .. } => Told {
                verb: Verb::RecoloredKind,
                step: None,
                label: String::new(),
                kind: Some(*hue),
                sentence: format!("recolored a kind {}", hue.name()),
            },
            Deed::KindRenamed { label: renamed, .. } => Told {
                verb: Verb::RenamedKind,
                step: None,
                label: renamed.clone(),
                kind: None,
                sentence: format!("renamed a kind to {}", named(renamed)),
            },
            Deed::KindDescribed { .. } => Told {
                verb: Verb::DescribedKind,
                step: None,
                label: String::new(),
                kind: None,
                sentence: "described a kind".to_owned(),
            },
        }
    }

    pub fn verb(&self) -> Verb {
        self.verb
    }

    pub fn step(&self) -> Option<&StepId> {
        self.step.as_ref()
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn kind(&self) -> Option<Hue> {
        self.kind
    }

    pub fn sentence(&self) -> &str {
        &self.sentence
    }
}

// One row of a roadmap's activity as its feed shows it: told by its first deed, summed up by all of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityEvent {
    seq: TreeSeq,
    at: EpochMillis,
    actor: String,
    first: Told,
    summary: String,
}

impl ActivityEvent {
    // A legacy actor, the demo's own user or one of its numbered guests, is named as the demo named them.
    pub const LEGACY_OWNER: &str = "dev";
    pub const LEGACY_GUEST_MARK: char = 'u';

    // A deed says its own sentence, several of a verb are counted ("removed 2 nodes"); an agent is named to its account alone.
    pub fn new(roadmap: &Roadmap, row: &ActivityRow, reader: &Reader) -> Option<ActivityEvent> {
        let told: Vec<Told> =
            row.deeds().deeds().iter().map(|deed| Told::new(roadmap, deed)).collect();
        let first = told.first()?.clone();

        let mut said = Vec::new();
        let mut parts = Vec::new();
        for each in &told {
            let count = told.iter().filter(|other| other.verb == each.verb).count();
            let Some(noun) = each.verb.counted().filter(|_| count > 1) else {
                parts.push(each.sentence.clone());
                continue;
            };
            if said.contains(&each.verb) {
                continue;
            }

            said.push(each.verb);
            parts.push(format!("{} {count} {noun}s", each.verb.name()));
        }
        let of_one_step = told.len() > 1 && told.iter().all(|each| each.step == first.step);
        let changed: Option<Vec<&str>> = told.iter().map(|each| each.verb.changed_part()).collect();
        let summary = match changed.filter(|_| of_one_step) {
            Some(mut changed) => {
                changed.dedup();
                let step = match told.last().map_or("", |last| last.label.as_str()) {
                    "" => "a step",
                    label => label,
                };
                format!("changed the {} of {step}", changed.join(" and "))
            }
            None => parts.join(" and "),
        };

        let agent = row.agent().filter(|_| reader.owns(row.actor()));
        let actor = match row.actor().as_str() {
            ActivityEvent::LEGACY_OWNER => "You".to_owned(),
            legacy => match legacy.strip_prefix(ActivityEvent::LEGACY_GUEST_MARK) {
                Some(number)
                    if !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) =>
                {
                    format!("Guest {number}")
                }
                Some(_) | None => agent.map_or("", AgentName::as_str).to_owned(),
            },
        };

        Some(ActivityEvent {
            seq: row.seq(),
            at: row.at(),
            actor,
            first,
            summary,
        })
    }

    pub fn seq(&self) -> TreeSeq {
        self.seq
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }

    pub fn actor(&self) -> &str {
        &self.actor
    }

    pub fn first(&self) -> &Told {
        &self.first
    }

    pub fn summary(&self) -> &str {
        &self.summary
    }
}

#[cfg(test)]
mod tests {
    use crate::deeds::Deeds;
    use crate::ids::{AccountId, FracKey, KindId, TreeId};
    use crate::records::Meta;
    use crate::time::RecordStamp;

    use super::*;

    // John's roadmap now: "Big task" sky and "Small task" plum stand, "Gone task" was removed.
    fn roadmap() -> Roadmap {
        let step = |id: &str, label: &str, hue: Hue, ord: &str| {
            Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped)
                .with_label(label.to_owned())
                .with_color(hue)
                .with_ord(FracKey::new(ord))
        };
        let steps = vec![
            step("big", "Big task", Hue::Sky, "a0"),
            step("small", "Small task", Hue::Plum, "a1"),
            step("gone", "Gone task", Hue::Gold, "a2").with_present(false),
        ];

        Roadmap::new(
            TreeId::new("t_0000000000000001").unwrap(),
            Some(Meta::new("Home".to_owned())),
            steps,
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .unwrap()
    }

    fn row(seq: u64, actor: &str, deeds: Vec<Deed>) -> ActivityRow {
        ActivityRow::new(
            TreeId::new("t_0000000000000001").unwrap(),
            TreeSeq::new(seq),
            None,
            AccountId::new(actor),
            Deeds::new(deeds),
            EpochMillis::new(seq * 1000),
        )
    }

    fn shown(event: &ActivityEvent) -> (u64, &str, &str, Option<&str>, &str, Option<Hue>, &str) {
        (
            event.seq().value(),
            event.actor(),
            event.first().verb().name(),
            event.first().step().map(StepId::as_str),
            event.first().label(),
            event.first().kind(),
            event.summary(),
        )
    }

    #[test]
    fn a_deed_is_told_by_the_roadmap_as_it_stands_now_and_a_row_of_several_is_summed_by_verb() {
        let roadmap = roadmap();
        let big = StepId::new("big").unwrap();
        let small = StepId::new("small").unwrap();
        let gone = StepId::new("gone").unwrap();
        let rows = [
            row(
                1,
                "00000000-0000-4000-8000-00000000000a",
                vec![Deed::StepAdded {
                    step: big.clone(),
                    label: "Old big task".to_owned(),
                }],
            ),
            row(
                2,
                "00000000-0000-4000-8000-00000000000a",
                vec![Deed::StepAdded {
                    step: gone.clone(),
                    label: "".to_owned(),
                }],
            ),
            row(
                3,
                "dev",
                vec![Deed::StepRecolored {
                    step: gone.clone(),
                    hue: Hue::Brick,
                }],
            ),
            row(
                4,
                "u7",
                vec![Deed::Unlinked {
                    from: big.clone(),
                    to: small.clone(),
                }],
            ),
            row(
                5,
                "u",
                vec![
                    Deed::StepRemoved { step: gone },
                    Deed::StepRemoved { step: big.clone() },
                    Deed::KindAdded {
                        kind: KindId::new("k1").unwrap(),
                        hue: Hue::Olive,
                    },
                    Deed::KindRenamed {
                        kind: KindId::new("k1").unwrap(),
                        label: "Builder".to_owned(),
                    },
                    Deed::Linked {
                        from: small,
                        to: big,
                    },
                ],
            ),
        ];

        let events: Vec<ActivityEvent> = rows
            .iter()
            .filter_map(|row| ActivityEvent::new(&roadmap, row, &Reader::Anonymous))
            .collect();

        let shown: Vec<_> = events.iter().map(shown).collect();
        assert_eq!(
            shown,
            [
                (
                    1,
                    "",
                    "added",
                    Some("big"),
                    "Big task",
                    Some(Hue::Sky),
                    "added Big task"
                ),
                (2, "", "added", Some("gone"), "", None, "added a step"),
                (
                    3,
                    "You",
                    "recolored",
                    Some("gone"),
                    "gone",
                    Some(Hue::Brick),
                    "recolored gone brick"
                ),
                (
                    4,
                    "Guest 7",
                    "unlinked",
                    Some("small"),
                    "Small task",
                    Some(Hue::Plum),
                    "unlinked Big task → Small task"
                ),
                (
                    5,
                    "",
                    "removed",
                    Some("gone"),
                    "gone",
                    None,
                    "removed 2 nodes and added a olive kind and renamed a kind to Builder and linked Small task → Big task"
                ),
            ]
        );
    }

    #[test]
    fn a_row_names_a_step_it_changes_in_several_ways_once_and_one_change_in_its_own_sentence() {
        let roadmap = roadmap();
        let big = StepId::new("big").unwrap();
        let small = StepId::new("small").unwrap();
        let described = Deed::StepDescribed { step: big.clone() };
        let renamed = |step: &StepId, label: &str| Deed::StepRenamed {
            step: step.clone(),
            label: label.to_owned(),
        };
        let rows = [
            vec![described.clone(), renamed(&big, "Big task")],
            vec![renamed(&big, "Bigger task"), renamed(&big, "Big task")],
            vec![described.clone(), renamed(&small, "Small task")],
            vec![renamed(&small, "")],
            vec![
                described.clone(),
                renamed(&big, "Big task"),
                renamed(&small, "Small task"),
            ],
        ];

        let told: Vec<String> = rows
            .into_iter()
            .filter_map(|deeds| {
                ActivityEvent::new(&roadmap, &row(1, "John Doe", deeds), &Reader::Anonymous)
            })
            .map(|event| event.summary().to_owned())
            .collect();

        assert_eq!(
            told,
            [
                "changed the description and name of Big task",
                "changed the name of Big task",
                "changed the description of Big task and renamed a step to Small task",
                "cleared a step's name",
                "changed the description of Big task and renamed 2 nodes",
            ]
        );
    }

    #[test]
    fn an_agent_is_named_to_the_account_it_works_for_and_to_no_other_reader() {
        let roadmap = roadmap();
        let big = StepId::new("big").unwrap();
        let described = Deed::StepDescribed { step: big.clone() };
        let added = Deed::StepAdded {
            step: StepId::new("small").unwrap(),
            label: "Small task".to_owned(),
        };
        let rows = [
            row(1, "John Doe", vec![described.clone()]),
            row(2, "John Doe", vec![described, added])
                .with_agent(Some(AgentName::new("Big laptop"))),
            row(3, "John Doe", vec![Deed::GuideChanged]).with_agent(Some(AgentName::new(" "))),
            row(
                4,
                "John Doe",
                vec![Deed::RoadmapRenamed {
                    title: "Bigger plan".to_owned(),
                }],
            )
            .with_agent(Some(AgentName::new("Big laptop"))),
        ];
        let readers = [
            Reader::Account(AccountId::new("John Doe")),
            Reader::Account(AccountId::new("Jane Doe")),
            Reader::Anonymous,
        ];

        let told = readers.map(|reader| -> Vec<(String, String)> {
            rows.iter()
                .filter_map(|row| ActivityEvent::new(&roadmap, row, &reader))
                .map(|event| (event.actor().to_owned(), event.summary().to_owned()))
                .collect()
        });

        let told_as = |laptop: &str, unnamed: &str| {
            [
                ("", "changed the description of Big task"),
                (
                    laptop,
                    "changed the description of Big task and added Small task",
                ),
                (unnamed, "changed the guide"),
                (laptop, "renamed the roadmap to Bigger plan"),
            ]
            .map(|(actor, summary)| (actor.to_owned(), summary.to_owned()))
            .to_vec()
        };
        assert_eq!(
            told,
            [
                told_as("Big laptop", "An agent"),
                told_as("", ""),
                told_as("", "")
            ]
        );
    }

    #[test]
    fn a_feed_asks_after_seq_0_for_100_unless_told_and_refuses_what_is_no_seq_or_past_500() {
        let asked = ActivityAsk::new(None, None).map(|ask| (ask.since(), ask.limit().count()));
        let told =
            ActivityAsk::new(Some("40"), Some("500")).map(|ask| (ask.since(), ask.limit().count()));
        let refused = [
            ActivityAsk::new(Some("-1"), None),
            ActivityAsk::new(Some("ten"), None),
            ActivityAsk::new(None, Some("501")),
        ]
        .map(|ask| ask.map_err(|error| error.to_string()));

        assert_eq!(asked, Ok((TreeSeq::new(0), 100)));
        assert_eq!(told, Ok((TreeSeq::new(40), 500)));
        assert_eq!(
            refused,
            [
                Err("since must be the seq of an event already read, 0 or more; got -1".to_owned()),
                Err(
                    "since must be the seq of an event already read, 0 or more; got ten".to_owned()
                ),
                Err("limit must be a number between 1 and 500; got 501".to_owned()),
            ]
        );
    }
}
