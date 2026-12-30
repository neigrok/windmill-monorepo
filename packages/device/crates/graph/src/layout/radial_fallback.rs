use std::collections::BTreeMap;
use std::f64::consts::PI;

use crate::arithmetic::{AngleTooLarge, cos, max, min, sin};
use crate::geometry::Point;
use crate::layout::engine::{LayoutEngine, LayoutName};
use crate::roadmap::Roadmap;
use crate::steps::{PerStep, Place};
use crate::theme::NODE_SIZE;
use crate::trunk::Trunk;

// The least a ring clears the one within it, and the share of it that each ring past the first adds.
const RING: f64 = NODE_SIZE * 2.8;
const RING_GROWTH: f64 = 0.05;

// The least arc between two neighbours of a ring, centre to centre.
const MIN_ARC: f64 = NODE_SIZE * 1.7;
const FULL_CIRCLE: f64 = 2.0 * PI;

// How much of a child's slice comes from an equal share rather than from its leaves.
const EVENNESS: f64 = 0.15;

// The fallback: a step sits on the ring of its trunk depth, in the middle of a wedge its children split among them.
pub(crate) struct RadialLayout;

impl LayoutEngine for RadialLayout {
    fn name(&self) -> LayoutName {
        LayoutName::Radial
    }

    fn seats(&self, roadmap: &Roadmap) -> Result<PerStep<Point>, AngleTooLarge> {
        let trunk = roadmap.trunk();
        let mut roots: Vec<Place> = trunk.roots().collect();
        order::sort_by(&mut roots, |a, b| {
            roadmap.step(*a).sibling_order(roadmap.step(*b))
        });

        let circle = Wedge {
            start: 0.0,
            end: FULL_CIRCLE,
        };
        let mut wedges = roadmap.per_step(|_| circle);
        for (root, wedge) in circle.split(&roots, trunk) {
            *wedges.at_mut(root) = wedge;
        }
        for step in trunk.order() {
            for (child, wedge) in wedges.at(*step).split(trunk.children(*step), trunk) {
                *wedges.at_mut(child) = wedge;
            }
        }

        // One root holds the centre; several stand about it, on the first ring.
        let roots_ring = if trunk.centre().is_some() { 0 } else { 1 };
        let mut rings: BTreeMap<usize, Vec<(Place, f64)>> = BTreeMap::new();
        for step in roadmap.places() {
            let ring = roots_ring + trunk.depth(step);
            rings.entry(ring).or_default().push((step, wedges.at(step).middle()));
        }

        let mut seats = roadmap.per_step(|_| Point::new(0.0, 0.0));
        let mut radius = 0.0;
        for (ring, steps) in rings {
            if ring > 0 {
                let clearance = RING * (1.0 + RING_GROWTH * (ring - 1) as f64);
                let gap = tightest_gap(steps.iter().map(|(_, angle)| *angle).collect());
                let needed = if gap > 0.0 { MIN_ARC / gap } else { 0.0 };
                radius = max(radius + clearance, needed);
            }
            for (step, angle) in steps {
                *seats.at_mut(step) = Point::new(radius * cos(angle)?, radius * sin(angle)?);
            }
        }

        Ok(seats)
    }
}

#[derive(Clone, Copy)]
struct Wedge {
    start: f64,
    end: f64,
}

impl Wedge {
    fn middle(&self) -> f64 {
        (self.start + self.end) / 2.0
    }

    // A wedge is spent whole: the siblings' shares of it sum to one.
    fn split(&self, siblings: &[Place], trunk: &Trunk) -> Vec<(Place, Wedge)> {
        let all_leaves: usize = siblings.iter().map(|sibling| trunk.leaves(*sibling)).sum();
        let even = 1.0 / siblings.len() as f64;

        let mut wedges = Vec::new();
        let mut start = self.start;
        for sibling in siblings {
            let by_leaves = trunk.leaves(*sibling) as f64 / all_leaves as f64;
            let share = (1.0 - EVENNESS) * by_leaves + EVENNESS * even;
            let end = start + (self.end - self.start) * share;
            wedges.push((*sibling, Wedge { start, end }));
            start = end;
        }

        wedges
    }
}

// The smallest angle between two neighbours around a ring, the last and the first included.
fn tightest_gap(mut angles: Vec<f64>) -> f64 {
    angles.sort_by(f64::total_cmp);
    let (Some(first), Some(last)) = (angles.first(), angles.last()) else {
        return FULL_CIRCLE;
    };

    let between = angles.iter().zip(angles.iter().skip(1)).map(|(angle, next)| next - angle);
    between.fold(FULL_CIRCLE - (last - first), min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::{Stamp, Step, StepId};

    #[test]
    fn steps_that_follow_none_stand_around_in_their_own_order_and_not_as_they_are_listed() {
        let root = |id: &str, ord: &str| {
            let born = Stamp::new(0, 0, "");
            Step::new(StepId::new(id), "Big task", ord, born, "sky", vec![])
        };
        let in_order = vec![
            root("first", "a0"),
            root("second", "a1"),
            root("third", "a2"),
        ];
        let listed = vec![
            root("third", "a2"),
            root("first", "a0"),
            root("second", "a1"),
        ];

        let seats = RadialLayout.seats(&Roadmap::new(in_order).unwrap()).unwrap();
        let listed_seats = RadialLayout.seats(&Roadmap::new(listed).unwrap()).unwrap();

        let [first, second, third] = seats.values() else {
            unreachable!("three steps were given")
        };
        assert_eq!(listed_seats.values(), [*third, *first, *second]);
    }

    // The seats are the web's for the same steps.
    #[test]
    fn the_last_step_of_a_ring_and_the_first_keep_their_arc_as_well() {
        let step = |id: &str, follows: &[&str]| {
            let follows = follows.iter().map(|id| StepId::new(id)).collect();
            let born = Stamp::new(0, 0, "");
            Step::new(StepId::new(id), "Big task", "a0", born, "sky", follows)
        };
        let mut steps = vec![
            step("root", &[]),
            step("first", &["root"]),
            step("large", &["root"]),
            step("last", &["root"]),
        ];
        steps.extend((0..20).map(|leaf| step(&format!("leaf {leaf}"), &["large"])));
        let roadmap = Roadmap::new(steps).unwrap();

        let seats = RadialLayout.seats(&roadmap).unwrap();
        let ring: Vec<Point> = seats.values().iter().skip(1).take(3).copied().collect();

        assert_eq!(
            ring,
            [
                Point::new(164.3559510372651, 46.98723295244129),
                Point::new(-170.94057067264887, 9.684704523320356e-14),
                Point::new(164.35595103726504, -46.98723295244145),
            ]
        );
    }
}
