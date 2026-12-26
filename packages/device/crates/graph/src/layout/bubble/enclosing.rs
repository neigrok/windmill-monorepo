use std::iter;

use crate::arithmetic::max;
use crate::geometry::{Circle, EPSILON, Point};

// The smallest circle around a circle and others: a basis of at most three grows by whichever lies furthest outside.
pub(super) fn smallest_circle(first: Circle, others: &[Circle]) -> Circle {
    let mut basis = Basis::One(first);
    let mut circle = first;
    for _ in 0..64 + 1 + others.len() {
        let mut outermost = None;
        let mut out_by = slack(&circle);
        for one in iter::once(&first).chain(others) {
            let by = distance(&circle, one) + one.radius() - circle.radius();
            if by > out_by {
                outermost = Some(*one);
                out_by = by;
            }
        }

        let Some(outermost) = outermost else {
            return circle;
        };
        let Some((better_basis, better_circle)) = basis.grown(outermost) else {
            break;
        };
        basis = better_basis;
        circle = better_circle;
    }

    // The last resort: the circle last found, widened until it reaches them all.
    let radius = iter::once(&first).chain(others).fold(0.0, |radius, one| {
        max(radius, distance(&circle, one) + one.radius())
    });
    Circle::new(circle.centre(), radius)
}

fn distance(circle: &Circle, one: &Circle) -> f64 {
    circle.centre().to(one.centre()).length()
}

// How far outside a circle something may lie and still count as inside it.
fn slack(circle: &Circle) -> f64 {
    EPSILON * (1.0 + circle.radius())
}

fn encloses(circle: &Circle, one: &Circle) -> bool {
    distance(circle, one) + one.radius() <= circle.radius() + slack(circle)
}

// The circles that hold an enclosing circle in place.
#[derive(Clone, Copy)]
enum Basis {
    One(Circle),
    Two(Circle, Circle),
    Three(Circle, Circle, Circle),
}

impl Basis {
    // The smallest circle that encloses this basis and one circle more, with the circles that hold it.
    fn grown(&self, newcomer: Circle) -> Option<(Basis, Circle)> {
        let circles = match *self {
            Basis::One(a) => vec![a, newcomer],
            Basis::Two(a, b) => vec![a, b, newcomer],
            Basis::Three(a, b, c) => vec![a, b, c, newcomer],
        };

        let mut best: Option<(Basis, Circle)> = None;
        for basis in Basis::within(&circles) {
            let Some(circle) = basis.circle() else {
                continue;
            };
            if !circles.iter().all(|one| encloses(&circle, one)) {
                continue;
            }
            if best.is_none_or(|(_, smallest)| circle.radius() < smallest.radius()) {
                best = Some((basis, circle));
            }
        }

        best
    }

    // Every choice of one, two or three of the circles: of two bases as good as each other the first is kept.
    fn within(circles: &[Circle]) -> Vec<Basis> {
        let mut bases = Vec::new();
        for (at, a) in circles.iter().enumerate() {
            bases.push(Basis::One(*a));
            for (next, b) in circles.iter().enumerate().skip(at + 1) {
                bases.push(Basis::Two(*a, *b));
                for c in circles.iter().skip(next + 1) {
                    bases.push(Basis::Three(*a, *b, *c));
                }
            }
        }

        bases
    }

    fn circle(&self) -> Option<Circle> {
        match self {
            Basis::One(a) => Some(*a),
            Basis::Two(a, b) => Some(circle_of_two(a, b)),
            Basis::Three(a, b, c) => circle_of_three(a, b, c),
        }
    }
}

fn circle_of_two(a: &Circle, b: &Circle) -> Circle {
    let distance = distance(a, b);
    if distance + b.radius() <= a.radius() + EPSILON {
        return *a;
    }
    if distance + a.radius() <= b.radius() + EPSILON {
        return *b;
    }

    let radius = (distance + a.radius() + b.radius()) / 2.0;
    let share = (radius - a.radius()) / distance;
    Circle::new(
        a.centre().moved(a.centre().to(b.centre()).scaled(share)),
        radius,
    )
}

// The circle that touches three from outside: its centre is affine in its radius, which a quadratic then fixes.
fn circle_of_three(a: &Circle, b: &Circle, c: &Circle) -> Option<Circle> {
    let (ax, ay, ar) = (a.centre().x(), a.centre().y(), a.radius());
    let (bx, by, br) = (b.centre().x(), b.centre().y(), b.radius());
    let (cx, cy, cr) = (c.centre().x(), c.centre().y(), c.radius());

    let m00 = 2.0 * (ax - bx);
    let m01 = 2.0 * (ay - by);
    let m10 = 2.0 * (ax - cx);
    let m11 = 2.0 * (ay - cy);
    let det = m00 * m11 - m01 * m10;
    if det.abs() < 1e-12 {
        return None;
    }

    // The centre is (px + qx · radius, py + qy · radius).
    let kab = (ax * ax + ay * ay - bx * bx - by * by) - (ar * ar - br * br);
    let kac = (ax * ax + ay * ay - cx * cx - cy * cy) - (ar * ar - cr * cr);
    let vab = 2.0 * (ar - br);
    let vac = 2.0 * (ar - cr);
    let px = (m11 * kab - m01 * kac) / det;
    let py = (-m10 * kab + m00 * kac) / det;
    let qx = (m11 * vab - m01 * vac) / det;
    let qy = (-m10 * vab + m00 * vac) / det;

    let wx = px - ax;
    let wy = py - ay;
    let qa = qx * qx + qy * qy - 1.0;
    let qb = 2.0 * (wx * qx + wy * qy + ar);
    let qc = wx * wx + wy * wy - ar * ar;
    let discriminant = qb * qb - 4.0 * qa * qc;
    let mut radii = Vec::new();
    if qa.abs() < 1e-12 {
        if qb.abs() > 1e-12 {
            radii.push(-qc / qb);
        }
    } else if discriminant >= 0.0 {
        let root = discriminant.sqrt();
        radii.push((-qb - root) / (2.0 * qa));
        radii.push((-qb + root) / (2.0 * qa));
    }

    let widest = max(max(ar, br), cr);
    let mut best: Option<Circle> = None;
    for radius in radii {
        if radius < widest - EPSILON {
            continue;
        }
        let circle = Circle::new(Point::new(px + radius * qx, py + radius * qy), radius);
        if ![a, b, c].iter().all(|one| encloses(&circle, one)) {
            continue;
        }
        if best.is_none_or(|smallest| circle.radius() < smallest.radius()) {
            best = Some(circle);
        }
    }

    best
}

#[cfg(test)]
mod tests {
    use super::*;

    // Both circles are the web's for the same three: the last choice in place of the first moves the centre.
    #[test]
    fn of_two_choices_as_good_as_each_other_the_first_is_kept() {
        let circle = |x: f64, y: f64, radius: f64| Circle::new(Point::new(x, y), radius);

        let two_bases_as_small = smallest_circle(
            circle(-3.0, -4.0, 2.0),
            &[circle(-2.0, -4.0, 2.0), circle(-3.0, -1.0, 2.0)],
        );
        assert_eq!(two_bases_as_small, circle(-2.5, -2.5, 3.58113883008419));

        let two_circles_as_far_out = smallest_circle(
            circle(0.0, -2.0, 1.0),
            &[circle(-2.0, -4.0, 2.0), circle(2.0, 0.0, 2.0)],
        );
        assert_eq!(
            two_circles_as_far_out,
            circle(-2.220446049250313e-16, -2.0, 4.82842712474619)
        );
    }
}
