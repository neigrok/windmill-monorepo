use std::collections::HashSet;
use std::sync::Arc;

use crate::arithmetic::AngleTooLarge;
use crate::curve::{Curve, Sway};
use crate::geometry::{Point, Rect, Segment};
use crate::layout::engine::LayoutName;
use crate::layout::seating::Seating;
use crate::roadmap::Roadmap;
use crate::steps::{PerStep, Place, StepId};
use crate::theme::NODE_SIZE;

// How far along a step is. The higher tier is the further one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Locked,
    Available,
    Complete,
}

impl Tier {
    // A step is available once all it follows is done.
    fn new(roadmap: &Roadmap, place: Place, done: &HashSet<StepId>) -> Tier {
        let is_done = |place: &Place| done.contains(roadmap.step(*place).id());
        if is_done(&place) {
            return Tier::Complete;
        }
        if roadmap.followed(place).iter().all(is_done) {
            return Tier::Available;
        }

        Tier::Locked
    }
}

// A trunk link is the one its follower is seated by; any other stays in one branch or crosses between two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Trunk,
    InBranch,
    CrossBranch,
}

impl LinkKind {
    fn new(roadmap: &Roadmap, from: Place, to: Place) -> LinkKind {
        let trunk = roadmap.trunk();
        if trunk.parent(to) == Some(from) {
            return LinkKind::Trunk;
        }
        if trunk.branch(from) == trunk.branch(to) {
            return LinkKind::InBranch;
        }

        LinkKind::CrossBranch
    }
}

// One step followed by another, and the curve between their seats.
#[derive(Clone, Debug)]
pub struct Link {
    from: Place,
    to: Place,
    kind: LinkKind,
    sway: Sway,
    curve: Curve,
}

impl Link {
    pub fn from(&self) -> Place {
        self.from
    }

    pub fn to(&self) -> Place {
        self.to
    }

    pub fn kind(&self) -> LinkKind {
        self.kind
    }

    pub fn sway(&self) -> Sway {
        self.sway
    }

    pub fn curve(&self) -> &Curve {
        &self.curve
    }
}

// All of a picture that stands while the roadmap keeps its shape.
#[derive(Debug)]
struct Shape {
    roadmap: Roadmap,
    seating: Seating,
    links: Vec<Link>,
    bounds: Rect,
}

// A roadmap seated: where every step is, the link to every step it follows, and the box around it all. A copy shares the shape.
#[derive(Clone, Debug)]
pub struct Picture {
    shape: Arc<Shape>,
    tiers: PerStep<Tier>,
}

impl Picture {
    // Seated by the layout named, or by its fallback where that refuses the roadmap. No step is done yet.
    pub fn new(roadmap: Roadmap, layout: LayoutName) -> Result<Picture, AngleTooLarge> {
        Picture::with_proposed(roadmap, layout, &[])
    }

    // One where some steps are only proposed: they stand near what they are linked to, and not where the layout grows the roadmap.
    pub fn with_proposed(
        roadmap: Roadmap,
        layout: LayoutName,
        proposed: &[StepId],
    ) -> Result<Picture, AngleTooLarge> {
        let proposed = proposed.iter().filter_map(|step| roadmap.place(step)).collect();
        let seating = Seating::new(&roadmap, layout)?.with_proposed(&roadmap, proposed)?;
        let seats = seating.seats();

        let mut links = Vec::new();
        for to in roadmap.places() {
            for from in roadmap.followed(to) {
                let sway = Sway::new(roadmap.step(*from).id(), roadmap.step(to).id());
                links.push(Link {
                    from: *from,
                    to,
                    kind: LinkKind::new(&roadmap, *from, to),
                    sway,
                    curve: Curve::new(Segment::new(*seats.at(*from), *seats.at(to)), sway),
                });
            }
        }

        // A roadmap with no steps takes the room of one at the origin.
        let origin = Point::new(0.0, 0.0);
        let first = seats.values().first().copied().unwrap_or(origin);
        let around_seats =
            seats.values().iter().fold(Rect::new(first, first), |bounds, seat| bounds.with(*seat));

        Ok(Picture {
            tiers: roadmap.per_step(|step| Tier::new(&roadmap, step, &HashSet::new())),
            shape: Arc::new(Shape {
                links,
                bounds: around_seats.grown(NODE_SIZE),
                seating,
                roadmap,
            }),
        })
    }

    // The same picture with these steps done, and no others: no seat depends on it.
    pub fn with_done(self, done: &HashSet<StepId>) -> Picture {
        let roadmap = &self.shape.roadmap;

        Picture {
            tiers: roadmap.per_step(|step| Tier::new(roadmap, step, done)),
            shape: self.shape,
        }
    }

    // Whether both are of one seating, so that they can differ in nothing but what is done.
    pub fn is_seated_as(&self, other: &Picture) -> bool {
        Arc::ptr_eq(&self.shape, &other.shape)
    }

    // Every step once: a root, then all that grows from it, branch after branch, as one would follow the map with a finger.
    pub fn walk(&self) -> Vec<Place> {
        let trunk = self.roadmap().trunk();
        let roots = self.roadmap().places().rev().filter(|step| trunk.parent(*step).is_none());
        let mut ahead: Vec<Place> = roots.collect();

        let mut walked = Vec::with_capacity(self.seats().len());
        while let Some(step) = ahead.pop() {
            walked.push(step);
            ahead.extend(trunk.children(step).iter().rev());
        }

        walked
    }

    pub fn roadmap(&self) -> &Roadmap {
        &self.shape.roadmap
    }

    pub fn layout(&self) -> LayoutName {
        self.shape.seating.layout()
    }

    pub fn seats(&self) -> &[Point] {
        self.shape.seating.seats().values()
    }

    pub fn tiers(&self) -> &[Tier] {
        self.tiers.values()
    }

    pub fn links(&self) -> &[Link] {
        &self.shape.links
    }

    pub fn bounds(&self) -> &Rect {
        &self.shape.bounds
    }

    pub(crate) fn seat(&self, place: Place) -> Point {
        *self.shape.seating.seats().at(place)
    }

    pub(crate) fn tier(&self, place: Place) -> Tier {
        *self.tiers.at(place)
    }

    // A step that follows nothing wears the crown.
    pub(crate) fn crowned(&self, place: Place) -> bool {
        self.shape.roadmap.followed(place).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::{Stamp, Step};

    #[test]
    fn a_walk_goes_out_along_each_branch_before_the_next_and_a_mark_keeps_the_seats() {
        let step = |id: &str, ord: &str, follows: &[&str]| {
            let follows = follows.iter().map(|id| StepId::new(id)).collect();
            Step::new(
                StepId::new(id),
                id,
                ord,
                Stamp::new(0, 0, ""),
                "sky",
                follows,
            )
        };
        let steps = vec![
            step("joins", "a0", &["left", "right"]),
            step("right", "a2", &["root"]),
            step("root", "a0", &[]),
            step("left", "a1", &["root"]),
            step("alone", "a0", &[]),
        ];
        let picture = Picture::new(Roadmap::new(steps).unwrap(), LayoutName::Bubble).unwrap();

        let ids = picture.walk().into_iter().map(|step| picture.roadmap().step(step).id().as_str());
        assert_eq!(
            ids.collect::<Vec<_>>(),
            ["root", "left", "joins", "right", "alone"]
        );

        let marked = picture.clone().with_done(&HashSet::from([StepId::new("root")]));
        let again = Picture::new(picture.roadmap().clone(), LayoutName::Bubble).unwrap();
        assert!(marked.is_seated_as(&picture));
        assert!(!again.is_seated_as(&picture));
        assert_eq!(
            marked.tiers(),
            [
                Tier::Locked,
                Tier::Available,
                Tier::Complete,
                Tier::Available,
                Tier::Available
            ]
        );
    }
}
