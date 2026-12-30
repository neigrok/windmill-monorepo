use std::collections::BTreeSet;

use crate::account::Account;
use crate::errors::{PlanError, PlanRefusal};
use crate::ids::{StepId, TreeId};
use crate::intent::{MarkRegister, OverlayWrites, Write, Writes};
use crate::plans::planned::Caller;
use crate::reads::graph::FollowGraph;
use crate::records::{Mark, MarkStatus};
use crate::roadmap::Roadmap;
use crate::rules::step_writes::StepWrites;
use crate::time::RecordStamp;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkRequest {
    step: StepId,
    status: MarkStatus,
    out_of_order: bool,
}

impl MarkRequest {
    pub fn new(
        step: StepId,
        status: MarkStatus,
        out_of_order: bool,
    ) -> Result<MarkRequest, PlanError> {
        if out_of_order && status != MarkStatus::Complete {
            return Err(PlanError::OutOfOrderUnmarked { step });
        }

        Ok(MarkRequest {
            step,
            status,
            out_of_order,
        })
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn status(&self) -> MarkStatus {
        self.status
    }

    pub fn out_of_order(&self) -> bool {
        self.out_of_order
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbsentSteps {
    Refused,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Decided {
    Written {
        request: MarkRequest,
        unchanged: bool,
    },
    Refused {
        step: StepId,
        refusal: PlanRefusal,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedMarks {
    decided: Vec<Decided>,
    skipped: Vec<StepId>,
}

impl PlannedMarks {
    pub fn new(
        account: &Account,
        caller: &Caller,
        tree: TreeId,
        requests: &[MarkRequest],
        absent_steps: AbsentSteps,
    ) -> Result<PlannedMarks, PlanError> {
        let roadmap = caller.readable_roadmap(account, tree)?;

        let skipped: Vec<StepId> = requests
            .iter()
            .filter(|request| !roadmap.has_step(request.step()))
            .map(|request| request.step().clone())
            .collect();
        if absent_steps == AbsentSteps::Refused && !skipped.is_empty() {
            return Err(PlanError::UnknownSteps {
                tree,
                steps: skipped,
            });
        }

        let step_writes = StepWrites::new(account, tree);
        let mut decided = Vec::with_capacity(requests.len());
        for request in requests.iter().filter(|request| roadmap.has_step(request.step())) {
            if let Err(refusal) = step_writes.refuse_mark(caller.account(), request.step()) {
                let step = request.step().clone();
                decided.push(Decided::Refused { step, refusal });
                continue;
            }

            let held = roadmap.mark(request.step());
            let held_status = held.map_or(MarkStatus::Unmarked, Mark::status);
            let held_out_of_order = held.is_some_and(Mark::out_of_order);
            let unchanged =
                held_status == request.status() && held_out_of_order == request.out_of_order();
            decided.push(Decided::Written {
                request: request.clone(),
                unchanged,
            });
        }

        Ok(PlannedMarks { decided, skipped })
    }

    pub fn overlay(&self) -> OverlayWrites {
        let mut overlay = OverlayWrites::default();
        let written = self.decided.iter().filter_map(|decided| match decided {
            Decided::Written { request, .. } => Some(request),
            Decided::Refused { .. } => None,
        });
        for request in written {
            let step = request.step().clone();
            let mark = Mark::new(step, request.status(), RecordStamp::Unstamped)
                .with_out_of_order(request.out_of_order());
            overlay.add_mark(Write::new(mark, &[MarkRegister::Mark]));
        }

        overlay
    }

    pub fn answered(self, after: &Account, roadmap: &Roadmap) -> MarksAnswered {
        let completed_steps = after.completed_steps(roadmap.tree());
        let completed: BTreeSet<&StepId> = completed_steps.iter().map(|step| step.id()).collect();
        let graph = FollowGraph::new(roadmap, &completed_steps);

        let mut rows = Vec::with_capacity(self.decided.len());
        for decided in self.decided {
            let answer = match decided {
                Decided::Refused { step, refusal } => MarkAnswer::Refused { step, refusal },
                Decided::Written { request, unchanged } => {
                    let prerequisites_met = request.status() != MarkStatus::Complete
                        || graph
                            .followed(request.step())
                            .iter()
                            .all(|prerequisite| completed.contains(prerequisite.step().id()));
                    MarkAnswer::Marked {
                        step: request.step().clone(),
                        status: request.status(),
                        prerequisites_met,
                        acknowledged: request.out_of_order(),
                        unchanged,
                    }
                }
            };
            rows.push(answer);
        }

        MarksAnswered::new(rows, self.skipped)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkAnswer {
    Marked {
        step: StepId,
        status: MarkStatus,
        prerequisites_met: bool,
        acknowledged: bool,
        unchanged: bool,
    },
    Refused {
        step: StepId,
        refusal: PlanRefusal,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarksAnswered {
    rows: Vec<MarkAnswer>,
    skipped: Vec<StepId>,
}

impl MarksAnswered {
    pub fn new(rows: Vec<MarkAnswer>, skipped: Vec<StepId>) -> MarksAnswered {
        MarksAnswered { rows, skipped }
    }

    pub fn rows(&self) -> &[MarkAnswer] {
        &self.rows
    }

    pub fn skipped(&self) -> &[StepId] {
        &self.skipped
    }

    pub fn refused(&self) -> Vec<&StepId> {
        self.rows
            .iter()
            .filter_map(|row| match row {
                MarkAnswer::Refused { step, .. } => Some(step),
                MarkAnswer::Marked { .. } => None,
            })
            .collect()
    }

    pub fn changed(&self) -> bool {
        self.rows.iter().any(|row| match row {
            MarkAnswer::Marked { unchanged, .. } => !unchanged,
            MarkAnswer::Refused { .. } => false,
        })
    }

    pub fn came_to_a_refusal(&self) -> bool {
        let marked = self.rows.iter().any(|row| match row {
            MarkAnswer::Marked { .. } => true,
            MarkAnswer::Refused { .. } => false,
        });

        !marked && !self.refused().is_empty()
    }
}

pub fn unchanged(tree_writes: Option<&Writes>, answered: Option<&MarksAnswered>) -> bool {
    let tree_unchanged = tree_writes.is_none_or(Writes::is_empty);
    let marks_unchanged = !answered.is_some_and(MarksAnswered::changed);

    tree_unchanged && marks_unchanged
}
