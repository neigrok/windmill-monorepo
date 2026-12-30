use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::coach::{CoachMessage, MessageRole};
use product_roadmap::ids::{MessageId, StepId, TreeId};
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::ability::{ReadAbility, RoadmapAbility};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::recorded::{RecordedAbility, RecordedCall};
use crate::coach::room::names::RoomNames;
use crate::coach::standing_roadmap::StepField;
use crate::errors::{ReadingError, Unreadable};
use crate::reading::RoadmapReading;

// What an answer rests on, in one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadLine {
    Roadmaps(u64),
    // One, with those of its steps that were read, each once. There are none where Coach read something else of it.
    Roadmap { steps: u64, has_photo: bool },
}

// One thing that Coach read for an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadRow {
    Roadmaps(u64),
    Roadmap {
        title: Option<String>,
        steps: u64,
        // None where the turn was not told of each.
        done: Option<u64>,
    },
    Step {
        label: String,
        fields: Vec<StepField>,
    },
    // How many are done.
    Progress(u64),
    Found(u64),
    Problems,
}

// The calls of an answer that Coach was not refused, in their order.
pub struct AnswerReading(Vec<RecordedCall>);

impl AnswerReading {
    pub fn new(answer: &CoachMessage) -> AnswerReading {
        let mut calls = RecordedCall::listed(answer);
        calls.retain(RecordedCall::is_done);

        AnswerReading(calls)
    }

    // None where it read nothing. An answer from before Coach read for itself says what its turn was told.
    pub fn line(&self, has_photo: bool) -> Option<ReadLine> {
        let of_context = |call: &&RecordedCall| call.ability() == RecordedAbility::Context;
        let mut read: Vec<&RecordedCall> = self.0.iter().filter(of_context).collect();
        if read.is_empty() {
            read.extend(self.0.iter().filter(|call| AnswerReading::read(call).is_some()));
        }
        if read.is_empty() {
            return None;
        }

        let trees: BTreeSet<TreeId> = read.iter().filter_map(|call| call.tree()).collect();
        let mut of_every_roadmap = read.iter().filter(|call| call.tree().is_none()).peekable();
        if of_every_roadmap.peek().is_some() {
            return Some(ReadLine::Roadmaps(
                of_every_roadmap.map(|call| call.count()).sum(),
            ));
        }
        if trees.len() > 1 {
            return Some(ReadLine::Roadmaps(trees.len() as u64));
        }

        let steps = read.iter().map(|call| match call.ability() {
            RecordedAbility::Context => call.count(),
            RecordedAbility::Ran(_) | RecordedAbility::Draft | RecordedAbility::Unknown => {
                call.fresh().unwrap_or_default()
            }
        });
        Some(ReadLine::Roadmap {
            steps: steps.sum(),
            has_photo,
        })
    }

    // The roadmaps and the steps that its rows are to name.
    pub fn asked(&self) -> BTreeMap<TreeId, BTreeSet<StepId>> {
        let mut asked: BTreeMap<TreeId, BTreeSet<StepId>> = BTreeMap::new();
        for call in &self.0 {
            if let Some(tree) = call.tree() {
                asked.entry(tree).or_default().extend(call.steps().iter().cloned());
            }
        }

        asked
    }

    // A roadmap is one however often it was read, and so is a step. One that its roadmap shows no more is left out.
    pub fn rows(&self, names: &RoomNames) -> Vec<ReadRow> {
        let mut told_trees: BTreeSet<TreeId> = BTreeSet::new();
        let mut told_steps: BTreeSet<(TreeId, &StepId)> = BTreeSet::new();

        let mut rows = Vec::new();
        for call in &self.0 {
            let whole = |tree: TreeId| ReadRow::Roadmap {
                title: names.title(tree).map(str::to_owned),
                steps: call.count(),
                done: call.done(),
            };
            if call.ability() == RecordedAbility::Context {
                rows.push(call.tree().map_or(ReadRow::Roadmaps(call.count()), whole));
                continue;
            }

            match (AnswerReading::read(call), call.tree()) {
                (Some(ReadAbility::ListTrees), _) => rows.push(ReadRow::Roadmaps(call.count())),
                (Some(ReadAbility::GetProgress), _) => rows.push(ReadRow::Progress(call.count())),
                (Some(ReadAbility::FindNodes), _) => rows.push(ReadRow::Found(call.count())),
                (Some(ReadAbility::GetDiagnostics), _) => rows.push(ReadRow::Problems),
                (Some(ReadAbility::GetTree), Some(tree)) if call.fresh().is_none() => {
                    rows.push(whole(tree));
                }
                (Some(ReadAbility::GetTree), Some(tree)) if told_trees.insert(tree) => {
                    rows.push(self.pages(tree, names));
                }
                (Some(ReadAbility::GetNodes), Some(tree)) => {
                    for step in call.steps() {
                        let is_new = told_steps.insert((tree, step));
                        let label = names.label(tree, step).filter(|_| is_new);
                        rows.extend(label.map(|label| ReadRow::Step {
                            label: label.to_owned(),
                            fields: call.fields().to_vec(),
                        }));
                    }
                }
                (Some(ReadAbility::GetTree | ReadAbility::GetNodes) | None, _) => {}
            }
        }
        rows
    }

    // A roadmap as the calls that open it gave it: one that came whole by the last of them, and one that opened without its steps by the pages that followed.
    fn pages(&self, tree: TreeId, names: &RoomNames) -> ReadRow {
        let opens = |call: &&RecordedCall| {
            AnswerReading::read(call) == Some(ReadAbility::GetTree) && call.tree() == Some(tree)
        };
        let mut pages: Vec<&RecordedCall> = self.0.iter().filter(opens).collect();
        match pages.iter().any(|page| page.count() == 0) {
            true => pages.retain(|page| page.count() > 0),
            false => pages = pages.split_off(pages.len().saturating_sub(1)),
        }

        let done: Option<Vec<u64>> = pages.iter().map(|page| page.done()).collect();
        ReadRow::Roadmap {
            title: names.title(tree).map(str::to_owned),
            steps: pages.iter().map(|page| page.count()).sum(),
            done: done.map(|done| done.iter().sum()),
        }
    }

    fn read(call: &RecordedCall) -> Option<ReadAbility> {
        match call.ability() {
            RecordedAbility::Ran(RoadmapAbility::Read(read)) => Some(read),
            RecordedAbility::Ran(RoadmapAbility::Write(_) | RoadmapAbility::Propose)
            | RecordedAbility::Context
            | RecordedAbility::Draft
            | RecordedAbility::Unknown => None,
        }
    }
}

// What Coach read for an answer, thing by thing, by the names of now. None where there is no such answer.
#[derive(Clone)]
pub struct ReadAnswerRows {
    answer: MessageId,
}

impl ReadAnswerRows {
    pub fn new(answer: MessageId) -> ReadAnswerRows {
        ReadAnswerRows { answer }
    }

    fn rows(
        &self,
        reading: &mut RoadmapReading<'_, '_, '_>,
    ) -> Result<Option<Vec<ReadRow>>, ReadingError> {
        let held = CoachReading::new(reading).message(&self.answer)?;
        let Some(answer) = held.filter(|held| held.role() == Some(MessageRole::Coach)) else {
            return Ok(None);
        };

        let answer = AnswerReading::new(&answer);
        let names = RoomNames::read(reading, &answer.asked())?;
        Ok(Some(answer.rows(&names)))
    }
}

impl ReadingFunction for ReadAnswerRows {
    type Answer = Result<Option<Vec<ReadRow>>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let rows = RoadmapReading::new(store).and_then(|mut reading| self.rows(&mut reading));

        ReadingError::answered(rows)
    }
}
