use crate::geometry::{Point, Segment};
use crate::steps::StepId;

const BEND_FACTOR: f64 = 0.18;

// The furthest a bow carries a link off the straight run between its ends, as a share of its length.
pub(crate) const BEND_REACH: f64 = BEND_FACTOR / 2.0;

// Which way a link bows and how far, from -0.5 up to but not 0.5: from its two ids, never from where its steps sit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sway(f64);

impl Sway {
    // JavaScript's shift wraps to 32 bits and its sums do not, so the hash outgrows them.
    pub(crate) fn new(from: &StepId, to: &StepId) -> Sway {
        let name = format!("{}-{}", from.as_str(), to.as_str());
        let hash = name.encode_utf16().fold(0_i64, |hash, unit| {
            let shifted = i64::from((hash as i32) << 5);
            i64::from(unit) + (shifted - hash)
        });

        Sway((hash.abs() % 100) as f64 / 100.0 - 0.5)
    }

    pub fn value(self) -> f64 {
        self.0
    }
}

// The quadratic curve a link is drawn along. It keeps its shape under a zoom, so world units and px serve alike.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    run: Segment,
    control: Point,
}

impl Curve {
    pub(crate) fn new(run: Segment, sway: Sway) -> Curve {
        let way = run.from().to(run.to());
        let length = run.length();
        // Two steps on one seat have no way between them, and nothing divides by it.
        let length = if length > 0.0 { length } else { 1.0 };
        let bend = sway.0 * length * BEND_FACTOR;
        let control = Point::new(
            (run.from().x() + run.to().x()) / 2.0 - way.dy() / length * bend,
            (run.from().y() + run.to().y()) / 2.0 + way.dx() / length * bend,
        );

        Curve { run, control }
    }

    pub fn from(&self) -> Point {
        self.run.from()
    }

    pub fn control(&self) -> Point {
        self.control
    }

    pub fn to(&self) -> Point {
        self.run.to()
    }

    // The straight run between its ends.
    pub(crate) fn run(&self) -> Segment {
        self.run
    }

    pub(crate) fn point(&self, at: f64) -> Point {
        let rest = 1.0 - at;
        let on = |from: f64, control: f64, to: f64| {
            rest * rest * from + 2.0 * rest * at * control + at * at * to
        };
        Point::new(
            on(self.from().x(), self.control.x(), self.to().x()),
            on(self.from().y(), self.control.y(), self.to().y()),
        )
    }
}
