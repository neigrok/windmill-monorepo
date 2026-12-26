use crate::arithmetic::{max, min};
use crate::cells::{Bounded, Cells};
use crate::curve::{BEND_REACH, Curve, Sway};
use crate::geometry::{Rect, Segment};

const CELL_PX: f64 = 64.0;

// The least px a caption keeps from anything it may not cover.
const GAP_PX: f64 = 2.0;

// Half of a drawn ribbon, with its halo, and the longest stretch of one that is tested as a straight run.
const RIBBON_HALF_PX: f64 = 3.0;
const RIBBON_STEP_PX: f64 = 16.0;
const MAX_RIBBON_STEPS: f64 = 96.0;

// What a caption keeps clear of. It may cross the later ones where it finds no better place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Obstacle {
    // A caption already placed, or the chrome.
    Name,
    Disc,
    // The ribbon a link is drawn as.
    Ribbon,
}

// An obstacle's box with the gap around it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kept {
    from: Obstacle,
    area: Rect,
}

impl Bounded for Kept {
    fn bounds(&self) -> Rect {
        self.area
    }
}

#[derive(Debug)]
struct Ribbon {
    curve: Curve,
    length: f64,
}

impl Ribbon {
    fn crosses(&self, seat: &Rect) -> bool {
        let near = seat.grown(BEND_REACH * self.length + RIBBON_HALF_PX + GAP_PX);
        let Some((enters, leaves)) = self.curve.run().stretch_in(&near) else {
            return false;
        };

        let stretch = leaves - enters;
        let steps = min(
            MAX_RIBBON_STEPS,
            max(1.0, (stretch * self.length / RIBBON_STEP_PX).ceil()),
        );
        let kept = seat.grown(RIBBON_HALF_PX + GAP_PX);
        let mut previous = self.curve.point(enters);
        for step in 1..=steps as u32 {
            let next = self.curve.point(enters + stretch * f64::from(step) / steps);
            if Segment::new(previous, next).stretch_in(&kept).is_some() {
                return true;
            }
            previous = next;
        }

        false
    }
}

// All that the captions of one pass keep clear of, and the area they stay inside.
#[derive(Debug)]
pub(super) struct Obstacles {
    area: Rect,
    boxes: Cells<Kept>,
    ribbons: Vec<Ribbon>,
}

impl Obstacles {
    pub(super) fn new(area: Rect) -> Obstacles {
        Obstacles {
            area,
            boxes: Cells::new(CELL_PX),
            ribbons: Vec::new(),
        }
    }

    pub(super) fn keep_clear(&mut self, from: Obstacle, bounds: &Rect) {
        self.boxes.insert(Kept {
            from,
            area: bounds.grown(GAP_PX),
        });
    }

    // A ribbon that never comes into the area meets no caption, and its curve is not drawn up.
    pub(super) fn keep_clear_of_ribbon(&mut self, run: Segment, sway: Sway) {
        let length = run.length();
        let near = self.area.grown(BEND_REACH * length + RIBBON_HALF_PX);
        if run.stretch_in(&near).is_none() {
            return;
        }

        self.ribbons.push(Ribbon {
            curve: Curve::new(run, sway),
            length,
        });
    }

    // Whether a seat lies inside the area and touches none of the obstacles up to and including one.
    pub(super) fn leave_free(&self, seat: &Rect, up_to: Obstacle) -> bool {
        if !self.area.holds(seat) {
            return false;
        }
        let mut near = self.boxes.near(*seat).filter(|kept| kept.from <= up_to);
        if near.any(|kept| seat.overlaps(&kept.area)) {
            return false;
        }

        match up_to {
            Obstacle::Name | Obstacle::Disc => true,
            Obstacle::Ribbon => !self.ribbons.iter().any(|ribbon| ribbon.crosses(seat)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Point;
    use crate::steps::StepId;

    // Both answers are the web's for the same ribbons: runs of 17 px would change the first, and of 15 the second.
    #[test]
    fn a_ribbon_is_met_along_runs_of_16_px() {
        let over = |left: f64, top: f64, right: f64, bottom: f64| {
            Rect::new(Point::new(left, top), Point::new(right, bottom))
        };
        let is_free = |seat: Rect, ribbon_end: Point| {
            let run = Segment::new(Point::new(0.0, 0.0), ribbon_end);
            let sway = Sway::new(&StepId::new("a"), &StepId::new("b"));

            let mut obstacles = Obstacles::new(over(-500.0, -500.0, 500.0, 500.0));
            obstacles.keep_clear_of_ribbon(run, sway);
            obstacles.leave_free(&seat, Obstacle::Ribbon)
        };

        let past_a_bend = is_free(over(70.0, 20.0, 110.0, 40.0), Point::new(240.0, 50.0));
        let at_an_end = is_free(over(160.0, -20.0, 200.0, -10.0), Point::new(200.0, 0.0));
        assert_eq!([past_a_bend, at_an_end], [true, false]);
    }
}
