use crate::deeds::{ActivityRow, Deed};
use crate::errors::AskError;
use crate::ids::{KindId, StepId, TreeSeq};
use crate::reads::reader::Reader;
use crate::records::{Hue, Kind, Life, Step};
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
    pub fn new(deed: &Deed) -> Verb {
        match deed {
            Deed::StepAdded { .. } => Verb::Added,
            Deed::StepRemoved { .. } => Verb::Removed,
            Deed::StepRenamed { .. } => Verb::Renamed,
            Deed::StepDescribed { .. } => Verb::Described,
            Deed::StepRecolored { .. } => Verb::Recolored,
            Deed::Linked { .. } => Verb::Linked,
            Deed::Unlinked { .. } => Verb::Unlinked,
            Deed::KindAdded { .. } => Verb::AddedKind,
            Deed::KindRemoved { .. } => Verb::RemovedKind,
            Deed::KindRenamed { .. } => Verb::RenamedKind,
            Deed::KindDescribed { .. } => Verb::DescribedKind,
            Deed::KindRecolored { .. } => Verb::RecoloredKind,
            Deed::GuideChanged => Verb::ChangedGuide,
            Deed::RoadmapRenamed { .. } => Verb::RenamedRoadmap,
        }
    }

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

    // Whether a page opened before the web worded a row shows the summary for the verb, not the one step it changed first.
    pub fn shown_by_summary(self) -> bool {
        match self {
            Verb::Added | Verb::Removed | Verb::Renamed => false,
            Verb::Described
            | Verb::Recolored
            | Verb::Linked
            | Verb::Unlinked
            | Verb::AddedKind
            | Verb::RemovedKind
            | Verb::RecoloredKind
            | Verb::RenamedKind
            | Verb::DescribedKind
            | Verb::ChangedGuide
            | Verb::RenamedRoadmap => true,
        }
    }

    // What the summary counts of several deeds of the verb; each about a kind or the roadmap itself says its own sentence.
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

    // What the summary says the verb changes of a step that was there and stays.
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

// The step a link comes from, by its name and hue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedFrom {
    step: StepId,
    label: String,
    kind: Option<Hue>,
}

impl LinkedFrom {
    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn kind(&self) -> Option<Hue> {
        self.kind
    }
}

// What one deed tells, named by the roadmap as it stands now: a step or a kind it holds by its name and hue, one removed
// since by those it had last, else by what the deed holds. A link is told of the step it leads to. The sentence is English,
// for the summary alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    step: Option<StepId>,
    from: Option<LinkedFrom>,
    kind_id: Option<KindId>,
    label: String,
    kind: Option<Hue>,
    sentence: String,
}

impl Told {
    pub fn new(roadmap: &Roadmap, deed: &Deed) -> Told {
        let held =
            |step: &StepId| roadmap.step(step).filter(|held| held.present() || held.label() != "");
        let label = |step: &StepId| held(step).map_or("", Step::label).to_owned();
        let hue = |step: &StepId| held(step).map(Step::color);
        let kind_label = |kind: &KindId| roadmap.kind(kind).map_or("", Kind::label).to_owned();
        let kind_hue = |kind: &KindId| roadmap.kind(kind).map(Kind::hue);
        let named = |label: &str| match label {
            "" => "a step".to_owned(),
            label => label.to_owned(),
        };

        match deed {
            Deed::StepAdded { step, label: added } => {
                let label = held(step).map_or(added.as_str(), Step::label).to_owned();
                Told {
                    step: Some(step.clone()),
                    from: None,
                    kind_id: None,
                    sentence: format!("added {}", named(&label)),
                    label,
                    kind: hue(step),
                }
            }
            Deed::StepRemoved { step } => Told {
                step: Some(step.clone()),
                from: None,
                kind_id: None,
                sentence: format!("removed {}", named(&label(step))),
                label: label(step),
                kind: hue(step),
            },
            Deed::StepRenamed {
                step,
                label: renamed,
            } => Told {
                step: Some(step.clone()),
                from: None,
                kind_id: None,
                sentence: match renamed.as_str() {
                    "" => "cleared a step's name".to_owned(),
                    renamed => format!("renamed a step to {renamed}"),
                },
                label: renamed.clone(),
                kind: hue(step),
            },
            Deed::StepDescribed { step } => Told {
                step: Some(step.clone()),
                from: None,
                kind_id: None,
                sentence: format!("changed the description of {}", named(&label(step))),
                label: label(step),
                kind: hue(step),
            },
            Deed::StepRecolored { step, hue } => Told {
                step: Some(step.clone()),
                from: None,
                kind_id: None,
                sentence: format!("recolored {} {}", named(&label(step)), hue.name()),
                label: label(step),
                kind: Some(*hue),
            },
            Deed::Linked { from, to } | Deed::Unlinked { from, to } => Told {
                step: Some(to.clone()),
                from: Some(LinkedFrom {
                    step: from.clone(),
                    label: label(from),
                    kind: hue(from),
                }),
                kind_id: None,
                sentence: format!(
                    "{} {} → {}",
                    Verb::new(deed).name(),
                    named(&label(from)),
                    named(&label(to))
                ),
                label: label(to),
                kind: hue(to),
            },
            Deed::KindAdded { kind, hue } => Told {
                step: None,
                from: None,
                kind_id: Some(kind.clone()),
                sentence: format!("added a {} kind", hue.name()),
                label: kind_label(kind),
                kind: kind_hue(kind).or(Some(*hue)),
            },
            Deed::KindRemoved { kind } => Told {
                step: None,
                from: None,
                kind_id: Some(kind.clone()),
                sentence: "removed a kind".to_owned(),
                label: kind_label(kind),
                kind: kind_hue(kind),
            },
            Deed::KindRenamed {
                kind,
                label: renamed,
            } => Told {
                step: None,
                from: None,
                kind_id: Some(kind.clone()),
                sentence: format!("renamed a kind to {}", named(renamed)),
                label: renamed.clone(),
                kind: kind_hue(kind),
            },
            Deed::KindDescribed { kind } => Told {
                step: None,
                from: None,
                kind_id: Some(kind.clone()),
                sentence: "described a kind".to_owned(),
                label: kind_label(kind),
                kind: kind_hue(kind),
            },
            Deed::KindRecolored { kind, hue } => Told {
                step: None,
                from: None,
                kind_id: Some(kind.clone()),
                sentence: format!("recolored a kind {}", hue.name()),
                label: kind_label(kind),
                kind: Some(*hue),
            },
            Deed::GuideChanged => Told {
                step: None,
                from: None,
                kind_id: None,
                sentence: "changed the guide".to_owned(),
                label: String::new(),
                kind: None,
            },
            Deed::RoadmapRenamed { title } => Told {
                step: None,
                from: None,
                kind_id: None,
                sentence: match title.as_str() {
                    "" => "removed the roadmap's title".to_owned(),
                    title => format!("renamed the roadmap to {title}"),
                },
                label: title.clone(),
                kind: None,
            },
        }
    }

    pub fn step(&self) -> Option<&StepId> {
        self.step.as_ref()
    }

    pub fn from(&self) -> Option<&LinkedFrom> {
        self.from.as_ref()
    }

    pub fn kind_id(&self) -> Option<&KindId> {
        self.kind_id.as_ref()
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn kind(&self) -> Option<Hue> {
        self.kind
    }
}

// What a row did by one verb: to how many steps, links or kinds, and to which of them, as far as a row names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    verb: Verb,
    count: usize,
    named: Vec<Told>,
}

impl Change {
    pub const MOST_NAMED: usize = 50;

    pub fn verb(&self) -> Verb {
        self.verb
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn named(&self) -> &[Told] {
        &self.named
    }
}

// One row of a roadmap's activity as its feed shows it: what it changed, for the reader's app to word. The summary, all of
// it in one English sentence, is for the pages opened before the web worded a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityEvent {
    seq: TreeSeq,
    at: EpochMillis,
    actor: String,
    changes: Vec<Change>,
    summary: String,
}

impl ActivityEvent {
    // A legacy actor, the demo's own user or one of its numbered guests, is named as the demo named them.
    pub const LEGACY_OWNER: &str = "dev";
    pub const LEGACY_GUEST_MARK: char = 'u';

    // None where the row holds no deed; an agent is named to its account alone.
    pub fn new(roadmap: &Roadmap, row: &ActivityRow, reader: &Reader) -> Option<ActivityEvent> {
        let changes: Vec<Change> = row
            .deeds()
            .deeds()
            .chunk_by(|deed, next| deed.feed_rank() == next.feed_rank())
            .filter_map(|deeds| {
                Some(Change {
                    verb: Verb::new(deeds.first()?),
                    count: deeds.len(),
                    named: deeds
                        .iter()
                        .take(Change::MOST_NAMED)
                        .map(|deed| Told::new(roadmap, deed))
                        .collect(),
                })
            })
            .collect();
        let first = changes.first()?.named.first()?;

        let of_one_step = changes.len() > 1
            && changes.iter().all(|change| {
                change.count == 1 && change.named.iter().all(|told| told.step == first.step)
            });
        let changed: Option<Vec<&str>> =
            changes.iter().map(|change| change.verb.changed_part()).collect();
        let summary = match changed.filter(|_| of_one_step) {
            Some(changed) => {
                let step = match changes.last()?.named.last()?.label.as_str() {
                    "" => "a step",
                    label => label,
                };
                format!("changed the {} of {step}", changed.join(" and "))
            }
            None => {
                let said: Vec<String> = changes
                    .iter()
                    .flat_map(|change| match change.verb.counted() {
                        Some(noun) if change.count > 1 => {
                            vec![format!("{} {} {noun}s", change.verb.name(), change.count)]
                        }
                        Some(_) | None => {
                            change.named.iter().map(|told| told.sentence.clone()).collect()
                        }
                    })
                    .collect();
                said.join(" and ")
            }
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
            changes,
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

    pub fn changes(&self) -> &[Change] {
        &self.changes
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

    // John's roadmap now: "Big task" and "Small task" stand, "Gone task" was removed, as a step with no name was.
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
            step("blank", "", Hue::Gold, "a3").with_present(false),
        ];
        let kind = |id: &str, label: &str, hue: Hue, ord: &str| {
            Kind::new(KindId::new(id).unwrap(), RecordStamp::Unstamped)
                .with_label(label.to_owned())
                .with_hue(hue)
                .with_ord(FracKey::new(ord))
        };
        let kinds = vec![
            kind("build", "Build", Hue::Olive, "a0"),
            kind("learn", "Learn", Hue::Gold, "a1").with_present(false),
            kind("draw", "Draw", Hue::Plum, "a2"),
        ];

        Roadmap::new(
            TreeId::new("t_0000000000000001").unwrap(),
            Some(Meta::new("Home".to_owned())),
            steps,
            vec![],
            kinds,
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

    // Each change as its verb, its number and what it names, `id · name · hue`, a link led by the step it comes from.
    fn changes(event: &ActivityEvent) -> Vec<String> {
        let named = |id: &str, label: &str, hue: Option<Hue>| {
            format!("{id} · {label} · {}", hue.map_or("", Hue::name))
        };

        event
            .changes()
            .iter()
            .flat_map(|change| {
                change.named().iter().map(move |told| {
                    let from = told.from().map(|from| {
                        let from = named(from.step().as_str(), from.label(), from.kind());
                        format!("{from} → ")
                    });
                    let id = told
                        .step()
                        .map(StepId::as_str)
                        .or(told.kind_id().map(KindId::as_str))
                        .unwrap_or("");

                    format!(
                        "{} {}: {}{}",
                        change.verb().name(),
                        change.count(),
                        from.unwrap_or_default(),
                        named(id, told.label(), told.kind())
                    )
                })
            })
            .collect()
    }

    #[test]
    fn a_change_names_its_step_or_kind_as_the_roadmap_holds_it_now_and_one_removed_as_it_was_last()
    {
        let roadmap = roadmap();
        let step_id = |id: &str| StepId::new(id).unwrap();
        let kind_id = |id: &str| KindId::new(id).unwrap();
        let of_steps = vec![
            Deed::StepAdded {
                step: step_id("big"),
                label: "Old big task".to_owned(),
            },
            Deed::StepAdded {
                step: step_id("unknown"),
                label: "Lost task".to_owned(),
            },
            Deed::StepAdded {
                step: step_id("blank"),
                label: "Blank task".to_owned(),
            },
            Deed::StepRemoved {
                step: step_id("gone"),
            },
            Deed::StepRemoved {
                step: step_id("absent"),
            },
        ];
        let of_edits = vec![
            Deed::StepRenamed {
                step: step_id("small"),
                label: "Smaller task".to_owned(),
            },
            Deed::StepDescribed {
                step: step_id("gone"),
            },
            Deed::StepRecolored {
                step: step_id("big"),
                hue: Hue::Brick,
            },
            Deed::Linked {
                from: step_id("gone"),
                to: step_id("small"),
            },
            Deed::Unlinked {
                from: step_id("big"),
                to: step_id("unknown"),
            },
        ];
        let of_kinds = vec![
            Deed::KindAdded {
                kind: kind_id("unknown"),
                hue: Hue::Sky,
            },
            Deed::KindAdded {
                kind: kind_id("draw"),
                hue: Hue::Brick,
            },
            Deed::KindRemoved {
                kind: kind_id("learn"),
            },
            Deed::KindRenamed {
                kind: kind_id("build"),
                label: "Make".to_owned(),
            },
            Deed::KindDescribed {
                kind: kind_id("build"),
            },
            Deed::KindRecolored {
                kind: kind_id("build"),
                hue: Hue::Plum,
            },
            Deed::GuideChanged,
            Deed::RoadmapRenamed {
                title: "Bigger plan".to_owned(),
            },
        ];

        let told = [of_steps, of_edits, of_kinds].map(|deeds| {
            let row = row(1, "John Doe", deeds);
            ActivityEvent::new(&roadmap, &row, &Reader::Anonymous).as_ref().map(changes)
        });

        let expected: [&[&str]; 3] = [
            &[
                "added 3: big · Big task · sky",
                "added 3: unknown · Lost task · ",
                "added 3: blank · Blank task · ",
                "removed 2: gone · Gone task · gold",
                "removed 2: absent ·  · ",
            ],
            &[
                "renamed 1: small · Smaller task · plum",
                "described 1: gone · Gone task · gold",
                "recolored 1: big · Big task · brick",
                "linked 1: gone · Gone task · gold → small · Small task · plum",
                "unlinked 1: big · Big task · sky → unknown ·  · ",
            ],
            &[
                "added-kind 2: unknown ·  · sky",
                "added-kind 2: draw · Draw · plum",
                "removed-kind 1: learn · Learn · gold",
                "renamed-kind 1: build · Make · olive",
                "described-kind 1: build · Build · olive",
                "recolored-kind 1: build · Build · plum",
                "changed-guide 1:  ·  · ",
                "renamed-roadmap 1:  · Bigger plan · ",
            ],
        ];
        assert_eq!(
            told,
            expected.map(|told| Some(told.iter().map(|&told| told.to_owned()).collect()))
        );
    }

    #[test]
    fn a_page_opened_before_the_web_worded_a_row_reads_one_english_sentence() {
        let roadmap = roadmap();
        let big = StepId::new("big").unwrap();
        let small = StepId::new("small").unwrap();
        let gone = StepId::new("gone").unwrap();
        let build = KindId::new("build").unwrap();
        let rows = [
            row(
                1,
                "dev",
                vec![Deed::StepRecolored {
                    step: gone.clone(),
                    hue: Hue::Brick,
                }],
            ),
            row(
                2,
                "u7",
                vec![Deed::Unlinked {
                    from: big.clone(),
                    to: small.clone(),
                }],
            ),
            row(
                3,
                "u",
                vec![
                    Deed::StepRemoved { step: gone },
                    Deed::StepRemoved {
                        step: StepId::new("unknown").unwrap(),
                    },
                    Deed::KindRenamed {
                        kind: build,
                        label: "Builder".to_owned(),
                    },
                    Deed::Linked {
                        from: small,
                        to: big,
                    },
                ],
            ),
        ];

        let told: Vec<(String, String)> = rows
            .iter()
            .filter_map(|row| ActivityEvent::new(&roadmap, row, &Reader::Anonymous))
            .map(|event| (event.actor().to_owned(), event.summary().to_owned()))
            .collect();

        let expected = [
            ("You", "recolored Gone task brick"),
            ("Guest 7", "unlinked Big task → Small task"),
            (
                "",
                "removed 2 nodes and linked Small task → Big task and renamed a kind to Builder",
            ),
        ];
        assert_eq!(
            told,
            expected.map(|(actor, summary)| (actor.to_owned(), summary.to_owned()))
        );
    }

    #[test]
    fn a_change_counts_all_it_did_and_names_the_first_50() {
        let roadmap = roadmap();
        let added = (0..120)
            .map(|step| Deed::StepAdded {
                step: StepId::new(&format!("step-{step}")).unwrap(),
                label: format!("Task {step}"),
            })
            .collect();

        let event =
            ActivityEvent::new(&roadmap, &row(1, "John Doe", added), &Reader::Anonymous).unwrap();

        let counted: Vec<(usize, usize, &str)> = event
            .changes()
            .iter()
            .map(|change| {
                (
                    change.count(),
                    change.named().len(),
                    change.named()[49].label(),
                )
            })
            .collect();
        assert_eq!(counted, [(120, 50, "Task 49")]);
        assert_eq!(event.summary(), "added 120 nodes");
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
                "changed the name and description of Big task",
                "renamed a step to Big task",
                "renamed a step to Small task and changed the description of Big task",
                "cleared a step's name",
                "renamed 2 nodes and changed the description of Big task",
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
                    "added Small task and changed the description of Big task",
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
