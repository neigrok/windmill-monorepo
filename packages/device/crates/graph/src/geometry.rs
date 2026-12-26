use crate::arithmetic::{hypot, max, min};

// Less than this apart, two numbers of the picture are the same.
pub(crate) const EPSILON: f64 = 1e-9;

// World units or px, with y running down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    x: f64,
    y: f64,
}

impl Point {
    pub fn new(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    pub fn x(self) -> f64 {
        self.x
    }

    pub fn y(self) -> f64 {
        self.y
    }

    pub(crate) fn to(self, end: Point) -> Vector {
        Vector::new(end.x - self.x, end.y - self.y)
    }

    pub(crate) fn moved(self, by: Vector) -> Point {
        Point::new(self.x + by.dx, self.y + by.dy)
    }
}

// A way across the plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Vector {
    dx: f64,
    dy: f64,
}

impl Vector {
    pub(crate) fn new(dx: f64, dy: f64) -> Vector {
        Vector { dx, dy }
    }

    pub(crate) fn dx(self) -> f64 {
        self.dx
    }

    pub(crate) fn dy(self) -> f64 {
        self.dy
    }

    pub(crate) fn length(self) -> f64 {
        hypot(self.dx, self.dy)
    }

    pub(crate) fn scaled(self, by: f64) -> Vector {
        Vector::new(by * self.dx, by * self.dy)
    }

    pub(crate) fn divided(self, by: f64) -> Vector {
        Vector::new(self.dx / by, self.dy / by)
    }
}

// Its sides are named as the plane lies: the least x is at the left and the least y at the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

// When a moving rectangle first overlaps a still one, as a share of the move, and whether it did before it moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Meeting {
    share: f64,
    already: bool,
}

impl Meeting {
    pub(crate) fn share(self) -> f64 {
        self.share
    }

    pub(crate) fn already(self) -> bool {
        self.already
    }
}

impl Rect {
    pub fn new(top_left: Point, bottom_right: Point) -> Rect {
        Rect {
            left: top_left.x,
            top: top_left.y,
            right: bottom_right.x,
            bottom: bottom_right.y,
        }
    }

    // The box two points stand at opposite corners of.
    pub(crate) fn between(a: Point, b: Point) -> Rect {
        Rect {
            left: min(a.x, b.x),
            top: min(a.y, b.y),
            right: max(a.x, b.x),
            bottom: max(a.y, b.y),
        }
    }

    pub fn left(&self) -> f64 {
        self.left
    }

    pub fn top(&self) -> f64 {
        self.top
    }

    pub fn right(&self) -> f64 {
        self.right
    }

    pub fn bottom(&self) -> f64 {
        self.bottom
    }

    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    pub fn height(&self) -> f64 {
        self.bottom - self.top
    }

    pub(crate) fn centre(&self) -> Point {
        Point::new(
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }

    pub(crate) fn corners(&self) -> [Point; 4] {
        [
            Point::new(self.left, self.top),
            Point::new(self.right, self.top),
            Point::new(self.left, self.bottom),
            Point::new(self.right, self.bottom),
        ]
    }

    pub(crate) fn moved(&self, by: Vector) -> Rect {
        Rect {
            left: self.left + by.dx,
            top: self.top + by.dy,
            right: self.right + by.dx,
            bottom: self.bottom + by.dy,
        }
    }

    pub(crate) fn grown(&self, margin: f64) -> Rect {
        Rect {
            left: self.left - margin,
            top: self.top - margin,
            right: self.right + margin,
            bottom: self.bottom + margin,
        }
    }

    pub(crate) fn with(&self, point: Point) -> Rect {
        Rect {
            left: min(self.left, point.x),
            top: min(self.top, point.y),
            right: max(self.right, point.x),
            bottom: max(self.bottom, point.y),
        }
    }

    // All that the rectangle passes over in a move.
    pub(crate) fn swept(&self, by: Vector) -> Rect {
        Rect {
            left: min(self.left, self.left + by.dx),
            top: min(self.top, self.top + by.dy),
            right: max(self.right, self.right + by.dx),
            bottom: max(self.bottom, self.bottom + by.dy),
        }
    }

    pub(crate) fn holds(&self, other: &Rect) -> bool {
        other.left >= self.left
            && other.right <= self.right
            && other.top >= self.top
            && other.bottom <= self.bottom
    }

    // Whether the two share a point, a rim that meets a rim included.
    pub(crate) fn touches(&self, other: &Rect) -> bool {
        self.left <= other.right
            && self.right >= other.left
            && self.top <= other.bottom
            && self.bottom >= other.top
    }

    // Whether the two share more than their rims.
    pub(crate) fn overlaps(&self, other: &Rect) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }

    // None where the move never brings the two to overlap.
    pub(crate) fn meeting(&self, by: Vector, still: &Rect) -> Option<Meeting> {
        let mut enter = f64::NEG_INFINITY;
        let mut exit = f64::INFINITY;
        let across = (by.dx, still.left - self.right, still.right - self.left);
        let down = (by.dy, still.top - self.bottom, still.bottom - self.top);
        for (speed, to_near, to_far) in [across, down] {
            if speed == 0.0 {
                if to_near >= 0.0 || to_far <= 0.0 {
                    return None;
                }
                continue;
            }
            enter = max(enter, min(to_near / speed, to_far / speed));
            exit = min(exit, max(to_near / speed, to_far / speed));
        }
        if enter >= exit || exit <= 0.0 || enter >= 1.0 {
            return None;
        }

        Some(Meeting {
            share: max(enter, 0.0),
            already: enter < -EPSILON,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Circle {
    centre: Point,
    radius: f64,
}

impl Circle {
    pub(crate) fn new(centre: Point, radius: f64) -> Circle {
        Circle { centre, radius }
    }

    pub(crate) fn centre(&self) -> Point {
        self.centre
    }

    pub(crate) fn radius(&self) -> f64 {
        self.radius
    }

    pub(crate) fn moved(&self, by: Vector) -> Circle {
        Circle::new(self.centre.moved(by), self.radius)
    }

    pub(crate) fn bounds(&self) -> Rect {
        Rect {
            left: self.centre.x - self.radius,
            top: self.centre.y - self.radius,
            right: self.centre.x + self.radius,
            bottom: self.centre.y + self.radius,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Segment {
    from: Point,
    to: Point,
}

impl Segment {
    pub(crate) fn new(from: Point, to: Point) -> Segment {
        Segment { from, to }
    }

    pub(crate) fn from(&self) -> Point {
        self.from
    }

    pub(crate) fn to(&self) -> Point {
        self.to
    }

    pub(crate) fn moved(&self, by: Vector) -> Segment {
        Segment::new(self.from.moved(by), self.to.moved(by))
    }

    pub(crate) fn bounds(&self) -> Rect {
        Rect::between(self.from, self.to)
    }

    pub(crate) fn length(&self) -> f64 {
        self.from.to(self.to).length()
    }

    // The stretch that lies in a rectangle, its rim included, as two shares of the length; none where nothing does.
    pub(crate) fn stretch_in(&self, rect: &Rect) -> Option<(f64, f64)> {
        let mut enters = 0.0;
        let mut leaves = 1.0;
        let run = self.from.to(self.to);
        let across = (run.dx, rect.left - self.from.x, rect.right - self.from.x);
        let down = (run.dy, rect.top - self.from.y, rect.bottom - self.from.y);
        for (run, to_near, to_far) in [across, down] {
            if run.abs() < EPSILON {
                if to_near > 0.0 || to_far < 0.0 {
                    return None;
                }
                continue;
            }
            enters = max(enters, min(to_near / run, to_far / run));
            leaves = min(leaves, max(to_near / run, to_far / run));
        }

        (enters <= leaves).then_some((enters, leaves))
    }

    // Whether it runs through the inside of a rectangle, for more than a touch.
    pub(crate) fn crosses(&self, rect: &Rect) -> bool {
        let mut enters = 0.0;
        let mut leaves = 1.0;
        let run = self.from.to(self.to);
        let sides = [
            (-run.dx, self.from.x - rect.left),
            (run.dx, rect.right - self.from.x),
            (-run.dy, self.from.y - rect.top),
            (run.dy, rect.bottom - self.from.y),
        ];
        for (outwards, room) in sides {
            if outwards == 0.0 {
                if room < 0.0 {
                    return false;
                }
                continue;
            }
            if outwards < 0.0 {
                enters = max(enters, room / outwards);
            } else {
                leaves = min(leaves, room / outwards);
            }
            if enters > leaves {
                return false;
            }
        }

        leaves - enters > 1e-6
    }

    // The share of a move at which it enters the inside of a rectangle it does not cross yet; none where it never does.
    pub(crate) fn entry(&self, by: Vector, rect: &Rect) -> Option<f64> {
        // A corner it crossed this small a share before the move only grazed it, and stops it at once.
        let graze = 1e-3;

        let ends = [self.from, self.to].map(|end| Rect::new(end, end).meeting(by, rect));
        let mut first = ends.into_iter().flatten().map(Meeting::share).reduce(min);

        let run = self.from.to(self.to);
        let det = by.dx * run.dy - run.dx * by.dy;
        if det.abs() <= 1e-12 {
            return first;
        }
        for corner in rect.corners() {
            let way = self.from.to(corner);
            let share = (way.dx * run.dy - run.dx * way.dy) / det;
            let along = (by.dx * way.dy - by.dy * way.dx) / det;
            if (0.0..=1.0).contains(&along) && share >= -graze && share <= 1.0 {
                let share = max(share, 0.0);
                first = Some(first.map_or(share, |first| min(first, share)));
            }
        }

        first
    }
}
