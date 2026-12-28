use std::cmp::Ordering;
use std::collections::HashMap;

use crate::arithmetic::max;
use crate::captions::caption::{Addition, Anchor, Caption, CaptionRecords, Rank, Record};
use crate::captions::obstacles::{Obstacle, Obstacles};
use crate::captions::wrapping::{CaptionText, CaptionTexts};
use crate::framing::{Camera, Canvas};
use crate::geometry::{Circle, Point, Rect, Segment};
use crate::picture::{Picture, Tier};
use crate::steps::{Place, StepId};
use crate::theme::{
    BODY_FRACTION, MIN_BODY_PX, MIN_ROOT_BODY_PX, NODE_SIZE, ROOT_BODY_SCALE, SELECTED_SCALE,
};

// The most captions on the canvas at once, and the most steps weighed for one.
const POOL: usize = 96;
const MAX_CANDIDATES: usize = POOL * 3;

// A step this far outside the canvas can still have a caption on it.
const REACH_PX: f64 = 200.0;

// A branch this large has its head for a landmark.
const LARGE_BRANCH: usize = 8;

// One moment of the canvas, its clock in ms. A selected or hovered step the roadmap does not have counts for none.
#[derive(Clone, Debug)]
pub struct Moment {
    camera: Camera,
    now: u64,
    selected: Option<StepId>,
    hovered: Option<StepId>,
}

impl Moment {
    pub fn new(
        camera: Camera,
        now: u64,
        selected: Option<StepId>,
        hovered: Option<StepId>,
    ) -> Moment {
        Moment {
            camera,
            now,
            selected,
            hovered,
        }
    }
}

// The captions of one moment, those of the strongest claim first, and what the next moment starts from.
#[derive(Clone, Debug)]
pub struct Placed<'a> {
    captions: Vec<Caption<'a>>,
    records: CaptionRecords,
}

impl<'a> Placed<'a> {
    pub fn captions(&self) -> &[Caption<'a>] {
        &self.captions
    }

    pub fn records(&self) -> &CaptionRecords {
        &self.records
    }

    pub fn into_records(self) -> CaptionRecords {
        self.records
    }
}

// Decides which steps of a picture are named on a canvas, where each name sits and when it shows.
#[derive(Clone, Copy)]
pub struct CaptionPlacer<'a> {
    picture: &'a Picture,
    texts: &'a CaptionTexts,
    canvas: &'a Canvas,
    additions: Option<&'a HashMap<StepId, Addition>>,
}

impl<'a> CaptionPlacer<'a> {
    pub fn new(
        picture: &'a Picture,
        texts: &'a CaptionTexts,
        canvas: &'a Canvas,
    ) -> CaptionPlacer<'a> {
        CaptionPlacer {
            picture,
            texts,
            canvas,
            additions: None,
        }
    }

    pub fn with_additions(self, additions: &'a HashMap<StepId, Addition>) -> CaptionPlacer<'a> {
        CaptionPlacer {
            additions: Some(additions),
            ..self
        }
    }

    // The strongest claim is placed first, and each caption is an obstacle to those after it.
    pub fn place(&self, moment: &Moment, held: &CaptionRecords) -> Placed<'a> {
        let roadmap = self.picture.roadmap();
        let view = View::new(self.picture, self.canvas, moment);

        let mut obstacles = view.obstacles();
        let mut captions = Vec::new();
        let mut records = CaptionRecords::empty();
        for candidate in view.candidates(self.texts, self.additions, held) {
            if captions.len() == POOL {
                break;
            }
            let Some(record) = candidate.record(&obstacles, moment.now) else {
                continue;
            };

            let bounds = candidate.bounds(record.anchor());
            obstacles.keep_clear(Obstacle::Name, &bounds);
            captions.push(Caption::new(
                candidate.step,
                candidate.text,
                &record,
                Point::new(bounds.left(), bounds.top()),
                candidate.size,
            ));
            records.insert(roadmap.step(candidate.step).id(), record);
        }

        Placed { captions, records }
    }
}

// The canvas at one moment: which steps are named at its zoom, and the disc of every step near enough to matter.
struct View<'a> {
    picture: &'a Picture,
    canvas: &'a Canvas,
    camera: Camera,
    last_named: Rank,
    selected: Option<Place>,
    hovered: Option<Place>,
    discs: Vec<(Place, Circle)>,
}

impl<'a> View<'a> {
    fn new(picture: &'a Picture, canvas: &'a Canvas, moment: &Moment) -> View<'a> {
        let place = |step: &StepId| picture.roadmap().place(step);
        let mut view = View {
            picture,
            canvas,
            camera: moment.camera,
            last_named: Rank::last_named(moment.camera.zoom()),
            selected: moment.selected.as_ref().and_then(place),
            hovered: moment.hovered.as_ref().and_then(place),
            discs: Vec::new(),
        };

        let near = canvas.world(&view.camera, REACH_PX);
        for step in picture.roadmap().places() {
            let seat = picture.seat(step);
            if near.touches(&Rect::new(seat, seat)) {
                let disc = view.disc(step);
                view.discs.push((step, disc));
            }
        }

        view
    }

    // A step's disc as it is drawn: a crowned root's is larger, and so is the selected step's.
    fn disc(&self, step: Place) -> Circle {
        let mut scale = 1.0;
        let mut least_px = MIN_BODY_PX;
        if self.picture.crowned(step) {
            scale += ROOT_BODY_SCALE - 1.0;
            least_px = MIN_ROOT_BODY_PX;
        }
        if self.selected == Some(step) {
            scale += SELECTED_SCALE - 1.0;
        }

        let rim = NODE_SIZE * (BODY_FRACTION / 2.0) * self.camera.zoom() * scale;
        Circle::new(
            self.canvas.screen(&self.camera, self.picture.seat(step)),
            max(rim, least_px / 2.0),
        )
    }

    // The chrome, the discs, and the ribbons too where more than the landmarks are named.
    fn obstacles(&self) -> Obstacles {
        let mut obstacles = Obstacles::new(self.canvas.clear_area());
        for block in self.canvas.blocks() {
            obstacles.keep_clear(Obstacle::Name, &block);
        }
        for (_, disc) in &self.discs {
            obstacles.keep_clear(Obstacle::Disc, &disc.bounds());
        }

        if self.last_named > Rank::Landmark {
            for link in self.picture.links() {
                let from = self.canvas.screen(&self.camera, link.curve().from());
                let to = self.canvas.screen(&self.camera, link.curve().to());
                obstacles.keep_clear_of_ribbon(Segment::new(from, to), link.sway());
            }
        }

        obstacles
    }

    // The steps named at this zoom and those whose captions are still on screen, by their claims.
    fn candidates(
        &self,
        texts: &'a CaptionTexts,
        additions: Option<&HashMap<StepId, Addition>>,
        held: &CaptionRecords,
    ) -> Vec<Candidate<'a>> {
        let roadmap = self.picture.roadmap();
        let mut records = roadmap.per_step(|_| None);
        for (step, record) in held.iter() {
            if let Some(place) = roadmap.place(step) {
                *records.at_mut(place) = Some(*record);
            }
        }

        let mut candidates = Vec::new();
        for (step, disc) in &self.discs {
            let rank = self.rank(*step);
            let held: Option<Record> = *records.at(*step);
            let on_screen = held.is_some_and(|record| record.on_screen());
            if rank > self.last_named && !on_screen {
                continue;
            }
            let Some(text) = texts.text(roadmap.step(*step).label()) else {
                continue;
            };

            let addition = additions.and_then(|additions| additions.get(roadmap.step(*step).id()));
            let weight = if rank == Rank::Landmark {
                roadmap.trunk().steps(*step)
            } else {
                0
            };
            let from_centre = self.camera.centre().to(self.picture.seat(*step));
            candidates.push(Candidate {
                step: *step,
                disc: *disc,
                text,
                size: addition.copied().unwrap_or_default().around(text),
                rank,
                named: rank <= self.last_named,
                overview_crown: self.picture.crowned(*step) && self.last_named < Rank::Rest,
                weight,
                held,
                on_screen,
                distance: from_centre.dx() * from_centre.dx() + from_centre.dy() * from_centre.dy(),
            });
        }

        candidates.sort_by(|a, b| {
            a.claim_order(b)
                .then_with(|| roadmap.step(a.step).id().order(roadmap.step(b.step).id()))
        });
        candidates.truncate(MAX_CANDIDATES);
        candidates
    }

    fn rank(&self, step: Place) -> Rank {
        let trunk = self.picture.roadmap().trunk();
        if self.selected == Some(step) {
            return Rank::Selected;
        }
        if self.hovered == Some(step) {
            return Rank::Hovered;
        }
        if let Some(selected) = self.selected
            && (trunk.parent(selected) == Some(step) || trunk.parent(step) == Some(selected))
        {
            return Rank::Family;
        }

        let heads_large_branch = trunk.branch(step) == step && trunk.steps(step) >= LARGE_BRANCH;
        if self.picture.crowned(step) || heads_large_branch {
            return Rank::Landmark;
        }

        match self.picture.tier(step) {
            Tier::Available => Rank::Frontier,
            Tier::Locked | Tier::Complete => Rank::Rest,
        }
    }
}

// A step that may get a caption, and what its claim to one rests on.
struct Candidate<'a> {
    step: Place,
    disc: Circle,
    text: &'a CaptionText,
    size: (f64, f64),
    rank: Rank,
    // Whether this zoom names it. One it does not is on screen still, and only leaves.
    named: bool,
    // A crowned root seen from so far that not every step is named.
    overview_crown: bool,
    // The steps of the tree a landmark heads.
    weight: usize,
    held: Option<Record>,
    on_screen: bool,
    distance: f64,
}

impl Candidate<'_> {
    // The rank, then the larger tree, then what is on screen already, then what is nearer the middle.
    fn claim_order(&self, other: &Candidate<'_>) -> Ordering {
        self.rank
            .cmp(&other.rank)
            .then(other.weight.cmp(&self.weight))
            .then(other.on_screen.cmp(&self.on_screen))
            .then(self.distance.total_cmp(&other.distance))
    }

    fn bounds(&self, anchor: Anchor) -> Rect {
        let (width, height) = self.size;

        anchor.bounds(&self.disc, width, height)
    }

    // None where the step gets no caption.
    fn record(&self, obstacles: &Obstacles, now: u64) -> Option<Record> {
        if self.named
            && let Some(anchor) = self.seat(obstacles)
        {
            return Some(Record::placed(
                self.held.as_ref(),
                anchor,
                self.forced(),
                now,
            ));
        }

        self.held?.leaving(now)
    }

    // What the hand is on is always named, and so is a crowned root seen from afar.
    fn forced(&self) -> bool {
        self.rank <= Rank::Hovered || self.overview_crown
    }

    // Clear of everything, else across a ribbon. A forced one may cover discs, and what the hand is on even names.
    fn seat(&self, obstacles: &Obstacles) -> Option<Anchor> {
        let free = |up_to: Obstacle| {
            let held = self.held.map(|record| record.anchor());
            Anchor::tried_after(held)
                .find(|anchor| obstacles.leave_free(&self.bounds(*anchor), up_to))
        };

        let beside_the_discs = free(Obstacle::Ribbon).or_else(|| free(Obstacle::Disc));
        if beside_the_discs.is_some() || !self.forced() {
            return beside_the_discs;
        }

        let over_the_discs = free(Obstacle::Name);
        if over_the_discs.is_some() || self.overview_crown {
            return over_the_discs;
        }

        Some(self.held.map_or(Anchor::Below, |record| record.anchor()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::wrapping::{CaptionSize, Wrapping};
    use crate::framing::{Insets, Viewport};
    use crate::layout::engine::LayoutName;
    use crate::roadmap::Roadmap;
    use crate::steps::{Stamp, Step};
    use crate::theme::WORKING_ZOOM;

    fn picture(steps: &[(&str, &str, &[&str])]) -> Picture {
        let steps = steps.iter().map(|(id, label, follows)| {
            let follows = follows.iter().map(|id| StepId::new(id)).collect();
            let born = Stamp::new(0, 0, "");
            Step::new(StepId::new(id), label, "a0", born, "sky", follows)
        });
        Picture::new(Roadmap::new(steps.collect()).unwrap(), LayoutName::Bubble).unwrap()
    }

    fn texts(picture: &Picture) -> CaptionTexts {
        let Wrapping::Lacks(lacks) =
            CaptionTexts::empty(CaptionSize::USUAL).wrap(picture.roadmap())
        else {
            panic!("no name was measured");
        };
        let widths = vec![80.0; lacks.texts().len()];
        match lacks.measured(&widths).unwrap() {
            Wrapping::Wrapped(texts) => texts,
            Wrapping::Lacks(lacks) => panic!("asked for more: {:?}", lacks.texts()),
        }
    }

    fn canvas(width: f64, height: f64) -> Canvas {
        let insets = Insets::new(0.0, 0.0, 0.0, 0.0);
        Canvas::new(
            Viewport::new(width, height),
            insets,
            Vec::new(),
            WORKING_ZOOM,
        )
    }

    fn placed_names(placed: &Placed<'_>) -> Vec<String> {
        let names = placed.captions().iter().map(|caption| {
            let shown = if caption.shown() { "shown" } else { "waits" };
            format!("{} {shown}", caption.lines().join(" "))
        });
        names.collect()
    }

    #[test]
    fn a_caption_on_screen_stays_through_a_change_of_the_roadmap_and_a_new_one_waits() {
        let canvas = canvas(1000.0, 1000.0);
        let before = picture(&[
            ("root", "Big task", &[]),
            ("a", "Small task", &["root"]),
            ("b", "Other task", &["root"]),
        ]);
        let after = picture(&[
            ("root", "Big task", &[]),
            ("a", "Renamed task", &["root"]),
            ("c", "New task", &["root"]),
        ]);

        let before_texts = texts(&before);
        let placer = CaptionPlacer::new(&before, &before_texts, &canvas);
        let camera = canvas.fit(&before);
        let first = placer.place(
            &Moment::new(camera, 0, None, None),
            &CaptionRecords::empty(),
        );
        let second = placer.place(&Moment::new(camera, 200, None, None), first.records());
        assert_eq!(
            placed_names(&first),
            ["Big task waits", "Small task waits", "Other task waits"]
        );
        assert_eq!(first.records().next_deadline(), Some(200));
        assert_eq!(
            placed_names(&second),
            ["Big task shown", "Small task shown", "Other task shown"]
        );
        assert_eq!(second.records().next_deadline(), None);

        let after_texts = texts(&after);
        let placer = CaptionPlacer::new(&after, &after_texts, &canvas);
        let camera = canvas.fit(&after);
        let third = placer.place(&Moment::new(camera, 300, None, None), second.records());
        assert_eq!(
            placed_names(&third),
            ["Big task shown", "Renamed task shown", "New task waits"]
        );
        assert_eq!(third.records().next_deadline(), Some(500));
    }

    #[test]
    fn of_two_steps_as_near_the_middle_the_lesser_id_is_placed_first() {
        let picture = picture(&[("b", "Task b", &[]), ("a", "Task a", &[])]);
        let texts = texts(&picture);
        let canvas = canvas(1000.0, 1000.0);

        let [b, a] = picture.seats() else {
            panic!("two steps have two seats");
        };
        let middle = Point::new((a.x() + b.x()) / 2.0, (a.y() + b.y()) / 2.0);
        let moment = Moment::new(Camera::new(middle, WORKING_ZOOM), 0, None, None);
        let placer = CaptionPlacer::new(&picture, &texts, &canvas);

        let placed = placer.place(&moment, &CaptionRecords::empty());
        assert_eq!(placed_names(&placed), ["Task a waits", "Task b waits"]);
    }

    #[test]
    fn what_a_name_holds_beside_it_takes_room_of_its_own() {
        let picture = picture(&[("root", "Big task", &[])]);
        let texts = texts(&picture);
        let canvas = canvas(1000.0, 1000.0);
        let moment = Moment::new(canvas.fit(&picture), 0, None, None);
        let additions = |addition| HashMap::from([(StepId::new("root"), addition)]);

        let sizes = [
            additions(Addition::new(20.0, 30.0, 16.0)),
            additions(Addition::new(0.0, 120.0, 16.0)),
            HashMap::new(),
        ]
        .map(|additions| {
            let placer = CaptionPlacer::new(&picture, &texts, &canvas).with_additions(&additions);
            let placed = placer.place(&moment, &CaptionRecords::empty());
            let caption = placed.captions()[0];
            (caption.width(), caption.height())
        });

        assert_eq!(sizes, [(108.0, 36.0), (128.0, 36.0), (88.0, 20.0)]);
    }

    #[test]
    fn only_the_288_strongest_claims_are_weighed() {
        let ids: Vec<String> = (0..300).map(|step| format!("s{step}")).collect();
        let steps: Vec<(&str, &str, &[&str])> =
            ids.iter().map(|id| (id.as_str(), "Big task", [].as_slice())).collect();
        let picture = picture(&steps);
        let texts = texts(&picture);

        let camera = Camera::new(Point::new(1.0, 2.0), WORKING_ZOOM);
        let mut nearest_first = picture.seats().to_vec();
        nearest_first.sort_by(|a, b| {
            let distance = |seat: &Point| camera.centre().to(*seat).length();
            distance(a).total_cmp(&distance(b))
        });

        // A canvas whose chrome leaves room for the caption of one step, a crowned root 80.6 px wide, and no other.
        let placed = [287, 288].map(|claim| {
            let side = 20000.0;
            let seat = canvas(side, side).screen(&camera, nearest_first[claim]);
            let insets = Insets::new(
                seat.y() + 48.0,
                side - (seat.x() + 45.0),
                side - (seat.y() + 69.0),
                seat.x() - 45.0,
            );
            let canvas = Canvas::new(Viewport::new(side, side), insets, Vec::new(), WORKING_ZOOM);
            let placer = CaptionPlacer::new(&picture, &texts, &canvas);
            let moment = Moment::new(camera, 0, None, None);
            placer.place(&moment, &CaptionRecords::empty()).captions().len()
        });

        assert_eq!(placed, [1, 0]);
    }

    #[test]
    fn a_canvas_or_a_camera_of_no_sense_ends_the_pass_all_the_same() {
        let picture = picture(&[("root", "Big task", &[]), ("a", "Small task", &["root"])]);
        let texts = texts(&picture);
        let counts = [
            (0.0, 1.0),
            (1000.0, 0.0),
            (1000.0, f64::NAN),
            (1000.0, f64::INFINITY),
            (f64::NAN, 1.0),
            (f64::INFINITY, 1.0),
        ]
        .map(|(side, zoom)| {
            let canvas = canvas(side, side);
            let camera = Camera::new(Point::new(0.0, 0.0), zoom);
            let moment = Moment::new(camera, 0, None, None);
            let placer = CaptionPlacer::new(&picture, &texts, &canvas);
            placer.place(&moment, &CaptionRecords::empty()).captions().len()
        });

        assert_eq!(counts, [0, 1, 0, 0, 0, 2]);
    }
}
