use crate::arithmetic::max;
use crate::cells::Bounded;
use crate::geometry::{Circle, EPSILON, Rect, Segment, Vector};
use crate::steps::Place;
use crate::theme::{BODY_WU, WORKING_ZOOM};

// The least two steps' boxes, or a box and a trunk link, keep between them.
pub(super) const TUCK_MARGIN: f64 = 8.0 / WORKING_ZOOM;

// The least air between the rims of two discs, whatever their boxes reserve.
const DISC_AIR: f64 = BODY_WU * 0.75;

// A step where it sits: the box it reserves and its disc.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Body {
    step: Place,
    footprint: Rect,
    disc: Circle,
}

// The trunk link of a step where it lies, from the step's parent to the step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Thread {
    step: Place,
    run: Segment,
}

impl Body {
    pub(super) fn new(step: Place, footprint: Rect, disc: Circle) -> Body {
        Body {
            step,
            footprint,
            disc,
        }
    }

    pub(super) fn footprint(&self) -> &Rect {
        &self.footprint
    }

    pub(super) fn moved(&self, by: Vector) -> Body {
        Body {
            step: self.step,
            footprint: self.footprint.moved(by),
            disc: self.disc.moved(by),
        }
    }
}

impl Thread {
    pub(super) fn new(step: Place, run: Segment) -> Thread {
        Thread { step, run }
    }

    pub(super) fn moved(&self, by: Vector) -> Thread {
        Thread::new(self.step, self.run.moved(by))
    }

    // Inside a box's margin already, it stops at the bare rim. A box it crosses already never stops it.
    fn stop(&self, by: Vector, still: &Rect) -> f64 {
        let margined = still.grown(TUCK_MARGIN);
        if !self.run.crosses(&margined) {
            return self.run.entry(by, &margined).unwrap_or(1.0);
        }
        if self.run.crosses(still) {
            return 1.0;
        }

        self.run.entry(by, still).unwrap_or(1.0)
    }
}

impl Bounded for Body {
    fn bounds(&self) -> Rect {
        self.footprint
    }
}

impl Bounded for Thread {
    fn bounds(&self) -> Rect {
        self.run.bounds()
    }
}

// What can lie still in the way of others, and whose it is.
pub(super) trait Still: Bounded + Copy + PartialEq {
    fn step(&self) -> Place;
}

impl Still for Body {
    fn step(&self) -> Place {
        self.step
    }
}

impl Still for Thread {
    fn step(&self) -> Place {
        self.step
    }
}

// Something on the move, and the area in which it may come too close to what lies still.
pub(super) trait Moving {
    fn area(&self) -> Rect;
}

// The share of its move that a thing can take before it comes too close to one that lies still.
pub(super) trait StoppedBy<T: Still>: Moving {
    fn stop(&self, still: &T) -> f64;
}

pub(super) struct MovingFootprint {
    footprint: Rect,
    by: Vector,
}

impl MovingFootprint {
    pub(super) fn new(body: &Body, by: Vector) -> MovingFootprint {
        MovingFootprint {
            footprint: body.footprint,
            by,
        }
    }
}

impl Moving for MovingFootprint {
    fn area(&self) -> Rect {
        self.footprint.swept(self.by).grown(TUCK_MARGIN)
    }
}

impl StoppedBy<Body> for MovingFootprint {
    // Two boxes inside each other's margin already stop at their bare rims.
    fn stop(&self, still: &Body) -> f64 {
        match self.footprint.meeting(self.by, &still.footprint.grown(TUCK_MARGIN)) {
            None => 1.0,
            Some(margined) if !margined.already() => margined.share(),
            Some(_) => {
                let bare = self.footprint.meeting(self.by, &still.footprint);
                bare.map_or(1.0, |bare| bare.share())
            }
        }
    }
}

impl StoppedBy<Thread> for MovingFootprint {
    // As if the box stood still and the link came to meet it.
    fn stop(&self, still: &Thread) -> f64 {
        still.stop(self.by.scaled(-1.0), &self.footprint)
    }
}

pub(super) struct MovingDisc {
    disc: Circle,
    by: Vector,
}

impl MovingDisc {
    pub(super) fn new(body: &Body, by: Vector) -> MovingDisc {
        MovingDisc {
            disc: body.disc,
            by,
        }
    }
}

impl Moving for MovingDisc {
    fn area(&self) -> Rect {
        self.disc.bounds().swept(self.by).grown(DISC_AIR)
    }
}

impl StoppedBy<Body> for MovingDisc {
    // Discs are judged by their true distance. Two inside each other's air already stop at their bare rims.
    fn stop(&self, still: &Body) -> f64 {
        let way = still.disc.centre().to(self.disc.centre());
        let apart = way.length();
        let rims = self.disc.radius() + still.disc.radius();
        if apart < rims - EPSILON {
            return 1.0;
        }
        let reach = if apart < rims + DISC_AIR - EPSILON {
            rims
        } else {
            rims + DISC_AIR
        };

        let a = self.by.dx() * self.by.dx() + self.by.dy() * self.by.dy();
        let b = 2.0 * (way.dx() * self.by.dx() + way.dy() * self.by.dy());
        let c = apart * apart - reach * reach;
        let discriminant = b * b - 4.0 * a * c;
        if a < EPSILON || b >= 0.0 || discriminant < 0.0 {
            return 1.0;
        }

        let share = (-b - discriminant.sqrt()) / (2.0 * a);
        if share >= 1.0 {
            return 1.0;
        }

        max(0.0, share)
    }
}

pub(super) struct MovingThread {
    thread: Thread,
    by: Vector,
}

impl MovingThread {
    pub(super) fn new(thread: &Thread, by: Vector) -> MovingThread {
        MovingThread {
            thread: *thread,
            by,
        }
    }
}

impl Moving for MovingThread {
    fn area(&self) -> Rect {
        self.thread.bounds().swept(self.by).grown(TUCK_MARGIN)
    }
}

impl StoppedBy<Body> for MovingThread {
    fn stop(&self, still: &Body) -> f64 {
        self.thread.stop(self.by, &still.footprint)
    }
}
