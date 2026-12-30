use std::collections::HashSet;
use std::f64::consts::PI;

use crate::arithmetic::{AngleTooLarge, cos, max, sin};
use crate::geometry::Point;
use crate::roadmap::Roadmap;
use crate::steps::{PerStep, Place};
use crate::theme::NODE_SIZE;

// How far a proposed step stands from every other one: room for both discs and a name between them.
const CLEARANCE: f64 = NODE_SIZE * 2.0;

const RINGS: usize = 48;
const RING_WIDTH: f64 = NODE_SIZE / 2.0;
const SEATS_ON_RING: usize = 24;

// Steps that are only proposed stand near the steps they are linked to, and where the layout would grow them they could stand anywhere.
pub(crate) struct ProposedSeats<'r> {
    roadmap: &'r Roadmap,
    proposed: Vec<Place>,
}

impl<'r> ProposedSeats<'r> {
    pub(crate) fn new(roadmap: &'r Roadmap, proposed: Vec<Place>) -> ProposedSeats<'r> {
        ProposedSeats { roadmap, proposed }
    }

    // That moves no other step from where the layout has it. One with no such link, or with no free seat near, stays there too.
    pub(crate) fn moved(&self, seats: PerStep<Point>) -> Result<PerStep<Point>, AngleTooLarge> {
        let mut moved = seats;
        for step in &self.proposed {
            let linked: Vec<Point> =
                self.linked(*step).into_iter().map(|place| *moved.at(place)).collect();
            if linked.is_empty() {
                continue;
            }

            let mut near = ProposedSeats::seats_around(&linked)?;
            near.insert(0, *moved.at(*step));
            let others = moved.places().filter(|place| place != step);
            let others: Vec<Point> = others.map(|place| *moved.at(place)).collect();
            if let Some(seat) = ProposedSeats::nearest_free(near, &linked, &others) {
                *moved.at_mut(*step) = seat;
            }
        }

        Ok(moved)
    }

    // The steps on both sides of it that are no proposal themselves.
    fn linked(&self, step: Place) -> Vec<Place> {
        let proposed: HashSet<Place> = self.proposed.iter().copied().collect();
        let followers = self.roadmap.places();
        let followers = followers.filter(|place| self.roadmap.followed(*place).contains(&step));
        let linked = self.roadmap.followed(step).iter().copied().chain(followers);

        linked.filter(|place| !proposed.contains(place)).collect()
    }

    // The point between some steps, and rings of seats around it.
    fn seats_around(linked: &[Point]) -> Result<Vec<Point>, AngleTooLarge> {
        let count = linked.len() as f64;
        let across: f64 = linked.iter().map(|point| point.x()).sum();
        let down: f64 = linked.iter().map(|point| point.y()).sum();
        let centre = Point::new(across / count, down / count);

        let mut seats = vec![centre];
        for ring in 1..=RINGS {
            let radius = ring as f64 * RING_WIDTH;
            for turn in 0..SEATS_ON_RING {
                let angle = turn as f64 * 2.0 * PI / SEATS_ON_RING as f64 - PI / 2.0;
                let across = centre.x() + radius * cos(angle)?;
                let down = centre.y() + radius * sin(angle)?;
                seats.push(Point::new(across, down));
            }
        }

        Ok(seats)
    }

    // The free one whose farthest link is the shortest, and of two alike the first.
    fn nearest_free(seats: Vec<Point>, linked: &[Point], others: &[Point]) -> Option<Point> {
        let farthest =
            |seat: Point| linked.iter().map(|point| seat.to(*point).length()).fold(0.0, max);
        let mut seats: Vec<(f64, Point)> =
            seats.into_iter().map(|seat| (farthest(seat), seat)).collect();
        seats.sort_by(|(one, _), (other, _)| one.total_cmp(other));

        let is_free =
            |seat: Point| others.iter().all(|other| seat.to(*other).length() >= CLEARANCE);
        seats.into_iter().map(|(_, seat)| seat).find(|seat| is_free(*seat))
    }
}

#[cfg(test)]
mod tests {
    use crate::layout::engine::LayoutName;
    use crate::picture::Picture;
    use crate::roadmap::Roadmap;
    use crate::steps::{Stamp, Step, StepId};

    fn step(id: &str, follows: &[&str]) -> Step {
        let follows = follows.iter().map(|id| StepId::new(id)).collect();

        Step::new(
            StepId::new(id),
            id,
            "a0",
            Stamp::new(0, 0, ""),
            "sky",
            follows,
        )
    }

    #[test]
    fn a_proposed_step_stands_free_beside_those_it_is_linked_to_and_moves_no_other() {
        let mut steps = vec![step("root", &[])];
        steps.extend((0..12).map(|branch| step(&format!("branch {branch}"), &["root"])));
        steps.extend(
            (0..12).map(|leaf| step(&format!("leaf {leaf}"), &[&format!("branch {leaf}")])),
        );
        steps.push(step("new", &["leaf 3"]));
        steps.push(step("newer", &["new"]));
        steps.push(step("follower", &["leaf 3", "new"]));
        let roadmap = Roadmap::new(steps).unwrap();
        let proposed = [StepId::new("new"), StepId::new("newer")];

        let grown = Picture::new(roadmap.clone(), LayoutName::Bubble).unwrap();
        let drawn = Picture::with_proposed(roadmap, LayoutName::Bubble, &proposed).unwrap();

        let seat = |id: &str| drawn.seat(drawn.roadmap().place(&StepId::new(id)).unwrap());
        let moved =
            drawn.roadmap().places().filter(|place| drawn.seat(*place) != grown.seat(*place));
        let moved: Vec<&str> =
            moved.map(|place| drawn.roadmap().step(place).id().as_str()).collect();
        assert_eq!(moved, ["new"]);

        let apart = |id: &str| seat("new").to(seat(id)).length();
        let others = drawn.roadmap().steps().iter().filter(|step| step.id().as_str() != "new");
        assert!(others.clone().all(|step| apart(step.id().as_str()) >= 112.0));
        assert!(apart("leaf 3").max(apart("follower")) < 400.0);

        let into_new = drawn
            .links()
            .iter()
            .find(|link| drawn.roadmap().step(link.to()).id().as_str() == "new");
        assert_eq!(into_new.unwrap().curve().to(), seat("new"));
    }
}
