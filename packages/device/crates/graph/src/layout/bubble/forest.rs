use crate::footprint::Footprint;
use crate::geometry::{Point, Segment};
use crate::layout::bubble::clearance::{Body, TUCK_MARGIN, Thread};
use crate::roadmap::Roadmap;
use crate::steps::{PerStep, Place};
use crate::trunk::Trunk;

// A roadmap as the bubble layout reads it: a tree for each root, the largest first, and the box every step reserves.
pub(super) struct Forest<'a> {
    roadmap: &'a Roadmap,
    footprints: PerStep<Footprint>,
    roots: Vec<Place>,
    ranks: PerStep<usize>,
}

impl<'a> Forest<'a> {
    pub(super) fn new(roadmap: &'a Roadmap) -> Forest<'a> {
        let trunk = roadmap.trunk();
        let footprints = roadmap.per_step(|step| {
            let root = trunk.parent(step).is_none();
            Footprint::new(roadmap.step(step).label(), root)
        });

        let mut roots: Vec<Place> = trunk.roots().collect();
        order::sort_by(&mut roots, |a, b| {
            let larger_first = trunk.steps(*b).cmp(&trunk.steps(*a));
            larger_first.then_with(|| roadmap.step(*a).sibling_order(roadmap.step(*b)))
        });

        let mut ranks = roadmap.per_step(|_| 0);
        let steps = roots.iter().flat_map(|root| trunk.post_order(*root));
        for (rank, step) in steps.enumerate() {
            *ranks.at_mut(step) = rank;
        }

        Forest {
            roadmap,
            footprints,
            roots,
            ranks,
        }
    }

    pub(super) fn roadmap(&self) -> &Roadmap {
        self.roadmap
    }

    pub(super) fn trunk(&self) -> &Trunk {
        self.roadmap.trunk()
    }

    pub(super) fn roots(&self) -> &[Place] {
        &self.roots
    }

    // The radius a step takes for itself: two circles that touch keep the margin between the boxes inside them.
    pub(super) fn own_radius(&self, step: Place) -> f64 {
        self.footprints.at(step).reach() + TUCK_MARGIN / 2.0
    }

    pub(super) fn body(&self, step: Place, seats: &PerStep<Point>) -> Body {
        let footprint = self.footprints.at(step);
        let seat = *seats.at(step);
        Body::new(step, footprint.bounds_at(seat), footprint.disc_at(seat))
    }

    // A root has no trunk link.
    pub(super) fn thread(&self, step: Place, seats: &PerStep<Point>) -> Option<Thread> {
        let parent = self.trunk().parent(step)?;
        Some(Thread::new(
            step,
            Segment::new(*seats.at(parent), *seats.at(step)),
        ))
    }

    // Whether a step is the head or hangs from it: those rank right before the head, as post-order has them.
    pub(super) fn hangs_from(&self, step: Place, head: Place) -> bool {
        let rank = self.ranks.at(step);
        let last = self.ranks.at(head);
        rank <= last && last - rank < self.trunk().steps(head)
    }
}
