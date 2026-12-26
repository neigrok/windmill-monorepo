use std::convert::Infallible;

use crate::arithmetic::min;
use crate::cells::Cells;
use crate::geometry::{Point, Vector};
use crate::layout::bubble::clearance::{
    Body, MovingDisc, MovingFootprint, MovingThread, Still, StoppedBy, Thread,
};
use crate::layout::bubble::forest::Forest;
use crate::steps::{PerStep, Place};

const CELL: f64 = 256.0;

// What the questions put to the resting things are paid from.
pub(super) trait Purse {
    type Spent;

    fn pay(&mut self, cost: i64) -> Result<(), Self::Spent>;
}

pub(super) struct Unlimited;

impl Purse for Unlimited {
    type Spent = Infallible;

    fn pay(&mut self, _: i64) -> Result<(), Infallible> {
        Ok(())
    }
}

// A fixed amount of work, so that a deep roadmap is seated in good time: what it no longer buys stays where it grew.
pub(super) struct Budget {
    left: i64,
}

pub(super) struct BudgetSpent;

impl Budget {
    pub(super) fn new(steps: usize) -> Budget {
        Budget {
            left: (steps as i64 * 2048).max(1_000_000),
        }
    }
}

impl Purse for Budget {
    type Spent = BudgetSpent;

    // Once spent it stays spent, and whoever asks next is refused as well.
    fn pay(&mut self, cost: i64) -> Result<(), BudgetSpent> {
        self.left -= cost;
        if self.left < 0 {
            return Err(BudgetSpent);
        }

        Ok(())
    }
}

// A step and all that hangs from it, where they lie, about to move as one.
pub(super) struct Slide<'a> {
    forest: &'a Forest<'a>,
    head: Place,
    bodies: Vec<Body>,
    threads: Vec<Thread>,
}

impl<'a> Slide<'a> {
    pub(super) fn new(forest: &'a Forest<'a>, head: Place, seats: &PerStep<Point>) -> Slide<'a> {
        let steps = forest.trunk().post_order(head);
        Slide {
            forest,
            head,
            bodies: steps.iter().map(|step| forest.body(*step, seats)).collect(),
            threads: steps.iter().filter_map(|step| forest.thread(*step, seats)).collect(),
        }
    }

    pub(super) fn bodies(&self) -> &[Body] {
        &self.bodies
    }

    pub(super) fn shift(&self, seats: &mut PerStep<Point>, by: Vector) {
        for body in &self.bodies {
            let seat = seats.at_mut(body.step());
            *seat = seat.moved(by);
        }
    }

    fn holds(&self, step: Place) -> bool {
        self.forest.hangs_from(step, self.head)
    }

    // The links between two of the steps that slide: the head's own link has its other end at rest.
    fn riding_threads(&self) -> impl Iterator<Item = &Thread> {
        self.threads.iter().filter(|thread| thread.step() != self.head)
    }

    // The share of a move that one thing of the slide can take among those at rest, its own steps left out.
    fn room<T: Still, P: Purse>(
        &self,
        moving: &impl StoppedBy<T>,
        resting: &Cells<T>,
        purse: &mut P,
    ) -> Result<f64, P::Spent> {
        let area = moving.area();
        purse.pay(resting.cost(&area))?;

        let others = resting.near(area).filter(|still| !self.holds(still.step()));
        Ok(others.map(|still| moving.stop(still)).fold(1.0, min))
    }
}

// The steps and the trunk links that lie still, and how far others may slide among them.
pub(super) struct Resting {
    bodies: Cells<Body>,
    threads: Cells<Thread>,
}

impl Resting {
    pub(super) fn new() -> Resting {
        Resting {
            bodies: Cells::new(CELL),
            threads: Cells::new(CELL),
        }
    }

    pub(super) fn rest(&mut self, slide: &Slide<'_>) {
        for body in &slide.bodies {
            self.bodies.insert(*body);
        }
        for thread in &slide.threads {
            self.threads.insert(*thread);
        }
    }

    pub(super) fn lift(&mut self, slide: &Slide<'_>) {
        for body in &slide.bodies {
            self.bodies.remove(body);
        }
        for thread in &slide.threads {
            self.threads.remove(thread);
        }
    }

    // The share of a move that all of a slide can take together, asked for a cell's length at a time.
    pub(super) fn room<P: Purse>(
        &self,
        slide: &Slide<'_>,
        by: Vector,
        purse: &mut P,
    ) -> Result<f64, P::Spent> {
        let length = by.length();
        let heading = by.divided(length);
        let mut travelled = 0.0;
        while travelled < length {
            let stride = min(CELL, length - travelled);
            let so_far = heading.scaled(travelled);
            let next = heading.scaled(stride);

            let mut room = 1.0;
            purse.pay(slide.bodies.len() as i64)?;
            for body in &slide.bodies {
                let body = body.moved(so_far);
                let footprint = MovingFootprint::new(&body, next);
                let disc = MovingDisc::new(&body, next);
                room = min(room, slide.room(&footprint, &self.bodies, purse)?);
                room = min(room, slide.room(&disc, &self.bodies, purse)?);
                room = min(room, slide.room(&footprint, &self.threads, purse)?);
            }
            for thread in slide.riding_threads() {
                let thread = MovingThread::new(&thread.moved(so_far), next);
                room = min(room, slide.room(&thread, &self.bodies, purse)?);
            }
            if room < 1.0 {
                return Ok((travelled + room * stride) / length);
            }

            travelled += CELL;
        }

        Ok(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_pays_to_its_last_unit_and_nothing_once_it_is_spent() {
        let mut small = Budget::new(10);
        let paid = [1_000_000, 0, 1, 0].map(|cost| small.pay(cost).is_ok());
        assert_eq!(paid, [true, true, false, false]);

        let mut large = Budget::new(5000);
        let paid = [10_240_000, 0, 1, 0].map(|cost| large.pay(cost).is_ok());
        assert_eq!(paid, [true, true, false, false]);
    }
}
