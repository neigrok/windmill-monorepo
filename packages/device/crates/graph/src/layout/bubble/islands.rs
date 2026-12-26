use crate::arithmetic::max;
use crate::geometry::{Circle, EPSILON, Point};
use crate::layout::bubble::bubbles::stepped_up;
use crate::layout::bubble::clearance::TUCK_MARGIN;
use crate::layout::bubble::enclosing::smallest_circle;
use crate::layout::bubble::forest::Forest;
use crate::layout::bubble::packing::packed;
use crate::layout::bubble::resting::{Budget, Resting, Slide, Unlimited};
use crate::steps::{PerStep, Place};

// An island is rounded up more coarsely than a bubble, so that an edit inside one seldom moves the others.
const ISLAND_STEP: f64 = 96.0;

// Every tree by itself about its own origin, drawn together, and the circle around each, the largest tree first.
pub(super) struct Islands<'a> {
    forest: &'a Forest<'a>,
    seats: PerStep<Point>,
    circles: Vec<(Place, Circle)>,
}

impl<'a> Islands<'a> {
    // One budget serves all the trees, and what it no longer buys stays where it grew.
    pub(super) fn tucked(forest: &'a Forest<'a>, grown: PerStep<Point>) -> Islands<'a> {
        let mut islands = Islands {
            forest,
            seats: grown,
            circles: Vec::new(),
        };
        let mut budget = Budget::new(forest.roadmap().steps().len());

        for root in forest.roots() {
            islands.tuck(*root, &mut budget);
            let circle = islands.circle_around(*root);
            islands.circles.push((*root, circle));
        }

        islands
    }

    // Each step in turn slides towards its parent with all that hangs from it, which has been tucked before it.
    fn tuck(&mut self, root: Place, budget: &mut Budget) {
        let mut resting = Resting::new();
        resting.rest(&Slide::new(self.forest, root, &self.seats));

        for head in self.forest.trunk().post_order(root) {
            let Some(parent) = self.forest.trunk().parent(head) else {
                continue;
            };
            let way = self.seats.at(head).to(*self.seats.at(parent));
            if way.length() < EPSILON {
                continue;
            }

            let slide = Slide::new(self.forest, head, &self.seats);
            let Ok(room) = resting.room(&slide, way, budget) else {
                return;
            };
            if room <= 0.0 {
                continue;
            }

            resting.lift(&slide);
            slide.shift(&mut self.seats, way.scaled(room));
            resting.rest(&Slide::new(self.forest, head, &self.seats));
        }
    }

    fn circle_around(&self, root: Place) -> Circle {
        let slide = Slide::new(self.forest, root, &self.seats);
        let corners = slide.bodies().iter().flat_map(|body| body.footprint().corners());
        let mut points = corners.map(|corner| Circle::new(corner, 0.0));
        let Some(first) = points.next() else {
            unreachable!("a tree holds its root");
        };

        let others: Vec<Circle> = points.collect();
        let circle = smallest_circle(first, &others);
        Circle::new(
            circle.centre(),
            stepped_up(circle.radius() + TUCK_MARGIN, ISLAND_STEP),
        )
    }

    // The largest stays. Each other one slides towards it, from the side the packing gives, until it meets what rests.
    pub(super) fn settled(mut self) -> PerStep<Point> {
        let mut resting = Resting::new();
        let radii: Vec<f64> = self.circles.iter().map(|(_, circle)| circle.radius()).collect();
        let mut islands = self.circles.into_iter().zip(packed(&radii));

        let Some(((root, anchor), _)) = islands.next() else {
            return self.seats;
        };
        resting.rest(&Slide::new(self.forest, root, &self.seats));
        let mut reach = anchor.radius();

        for ((root, circle), side) in islands {
            let out = Point::new(0.0, 0.0).to(side);
            let out = out.divided(out.length());
            let start = reach + circle.radius();

            let berth = anchor.centre().moved(out.scaled(start));
            let island = Slide::new(self.forest, root, &self.seats);
            island.shift(&mut self.seats, circle.centre().to(berth));

            let island = Slide::new(self.forest, root, &self.seats);
            let inwards = out.scaled(-start);
            let Ok(room) = resting.room(&island, inwards, &mut Unlimited);
            island.shift(&mut self.seats, inwards.scaled(room));
            reach = max(reach, start * (1.0 - room) + circle.radius());

            resting.rest(&Slide::new(self.forest, root, &self.seats));
        }

        self.seats
    }
}
