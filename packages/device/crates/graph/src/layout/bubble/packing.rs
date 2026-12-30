use std::collections::VecDeque;

use crate::arithmetic::max;
use crate::geometry::{Circle, Point};

// Circles in their order, the first at the origin and each later one against two on the front, as near it as can be.
pub(super) fn packed(radii: &[f64]) -> Vec<Point> {
    let mut radii = radii.iter();
    let Some(first) = radii.next() else {
        return Vec::new();
    };
    let first = Circle::new(Point::new(0.0, 0.0), *first);
    let Some(second) = radii.next() else {
        return vec![first.centre()];
    };
    let second = Circle::new(Point::new(first.radius() + second, 0.0), *second);

    let mut centres = vec![first.centre(), second.centre()];
    let mut front = Front {
        before: second,
        after: first,
        others: VecDeque::new(),
    };
    for radius in radii {
        centres.push(front.take(*radius).centre());
    }

    centres
}

// The circles around the outside, in a ring that is open between two of them, where the next one goes.
struct Front {
    before: Circle,
    after: Circle,
    others: VecDeque<Circle>,
}

impl Front {
    // A circle that would overlap the front closes over what lies between, and is tried again there.
    fn take(&mut self, radius: f64) -> Circle {
        let mut newcomer = tangent(&self.before, &self.after, radius);
        while self.close_over(&newcomer) {
            newcomer = tangent(&self.before, &self.after, radius);
        }

        self.others.push_front(self.after);
        self.after = newcomer;
        self.open_nearest();

        newcomer
    }

    // Looks outwards from the opening for a circle the newcomer overlaps, on the side that has passed the lesser radii.
    fn close_over(&mut self, newcomer: &Circle) -> bool {
        let mut passed_after = self.after.radius();
        let mut passed_before = self.before.radius();
        let mut others = self.others.iter().enumerate();
        loop {
            if passed_after <= passed_before {
                let Some((at, other)) = others.next() else {
                    return false;
                };
                if overlaps(other, newcomer) {
                    self.after = *other;
                    self.others.drain(..=at);
                    return true;
                }
                passed_after += other.radius();
            } else {
                let Some((at, other)) = others.next_back() else {
                    return false;
                };
                if overlaps(other, newcomer) {
                    self.before = *other;
                    self.others.truncate(at);
                    return true;
                }
                passed_before += other.radius();
            }
        }
    }

    // Moves the opening to the link nearest the origin. The link past the newcomer, one turn on, is never weighed.
    fn open_nearest(&mut self) {
        let mut nearest = 0;
        let mut least = self.distance();
        self.turn();
        let links = self.others.len() + 2;
        for turns in 1..links {
            let distance = self.distance();
            if turns > 1 && distance < least {
                nearest = turns;
                least = distance;
            }
            self.turn();
        }

        for _ in 0..nearest {
            self.turn();
        }
    }

    fn turn(&mut self) {
        self.others.push_back(self.before);
        self.before = self.after;
        if let Some(next) = self.others.pop_front() {
            self.after = next;
        }
    }

    // How far from the origin the opening lies, squared.
    fn distance(&self) -> f64 {
        let (a, b) = (&self.before, &self.after);
        let radii = a.radius() + b.radius();
        let x = (a.centre().x() * b.radius() + b.centre().x() * a.radius()) / radii;
        let y = (a.centre().y() * b.radius() + b.centre().y() * a.radius()) / radii;
        x * x + y * y
    }
}

fn overlaps(a: &Circle, b: &Circle) -> bool {
    let reach = a.radius() + b.radius() - 1e-6;
    let way = a.centre().to(b.centre());
    reach > 0.0 && reach * reach > way.dx() * way.dx() + way.dy() * way.dy()
}

// The circle of a radius that touches both, on the outer side of the front.
fn tangent(before: &Circle, after: &Circle, radius: f64) -> Circle {
    let way = after.centre().to(before.centre());
    let (dx, dy) = (way.dx(), way.dy());
    let d2 = dx * dx + dy * dy;
    if d2 == 0.0 {
        let x = after.centre().x() + radius;
        return Circle::new(Point::new(x, after.centre().y()), radius);
    }

    let a2 = (after.radius() + radius) * (after.radius() + radius);
    let b2 = (before.radius() + radius) * (before.radius() + radius);
    if a2 > b2 {
        let x = (d2 + b2 - a2) / (2.0 * d2);
        let y = max(0.0, b2 / d2 - x * x).sqrt();
        let centre = before.centre();
        let seat = Point::new(centre.x() - x * dx - y * dy, centre.y() - x * dy + y * dx);
        return Circle::new(seat, radius);
    }

    let x = (d2 + a2 - b2) / (2.0 * d2);
    let y = max(0.0, a2 / d2 - x * x).sqrt();
    let centre = after.centre();
    let seat = Point::new(centre.x() + x * dx - y * dy, centre.y() + x * dy + y * dx);
    Circle::new(seat, radius)
}
