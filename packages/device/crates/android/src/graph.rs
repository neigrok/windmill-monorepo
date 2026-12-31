use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use device_graph::captions::caption::{Addition, Anchor, Caption, CaptionRecords};
use device_graph::captions::placer::{CaptionPlacer, Moment};
use device_graph::captions::wrapping::{CaptionSize, CaptionTexts, Lacks, Wrapping};
use device_graph::framing::{Camera, Canvas, Insets, Viewport};
use device_graph::geometry::Point;
use device_graph::picture::{Picture, Tier};
use device_graph::steps::{Step, StepId};
use device_graph::theme::{
    BODY_WU, CAPTION_PAD_PX, MIN_BODY_PX, MIN_ROOT_BODY_PX, ROOT_BODY_SCALE,
};
use device_roadmap::coach::proposals::review::ReviewMark;
use device_roadmap::coach::proposals::review_graph::ReviewGraph;
use device_roadmap::graph::RoadmapGraph;
use product_roadmap::records::Hue;

use crate::device::Device;
use crate::roadmap::{BoardStepOut, HeldRoadmap, RoadmapHue};
use crate::roadmap_proposals::HeldRoadmapProposal;
use crate::turn::{FailureOut, TurnOut};

#[uniffi::export]
impl Device {
    // The Graph of an open roadmap. An earlier one lends its seats while they stand, and with none to lend it takes time.
    pub fn roadmap_graph(
        &self,
        roadmap: Arc<HeldRoadmap>,
        earlier: Option<Arc<HeldGraph>>,
    ) -> GraphReadOut {
        let earlier = earlier.as_deref().map(|earlier| &earlier.0);
        let (graph, turn) = self.0.roadmap_graph(roadmap.held(), earlier);

        GraphReadOut {
            graph: graph.map(|graph| Arc::new(HeldGraph(graph))),
            turn: TurnOut::from(&turn),
        }
    }

    // The Graph of an open proposal, for its review or its record. None where its roadmap is not here, or where the steps cannot be seated, which the turn tells.
    pub fn roadmap_review_graph(&self, proposal: Arc<HeldRoadmapProposal>) -> ReviewGraphReadOut {
        let (graph, turn) = self.0.roadmap_review_graph(&proposal.0);

        ReviewGraphReadOut {
            graph: graph.as_ref().map(ReviewGraphOut::from),
            turn: TurnOut::from(&turn),
        }
    }
}

// Without a graph its steps cannot be seated.
#[derive(uniffi::Record)]
#[uniffi(name = "GraphRead")]
pub struct GraphReadOut {
    pub graph: Option<Arc<HeldGraph>>,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "ReviewGraphRead")]
pub struct ReviewGraphReadOut {
    pub graph: Option<ReviewGraphOut>,
    pub turn: TurnOut,
}

// A roadmap before and after a proposal at once. A byte for each step and each link of the picture: 0 where it stays as it is, 1 where it comes, 2 where it changes, 3 where it goes.
#[derive(uniffi::Record)]
#[uniffi(name = "ReviewGraph")]
pub struct ReviewGraphOut {
    pub picture: Arc<HeldPicture>,
    pub steps: Vec<u8>,
    pub links: Vec<u8>,
}

impl From<&ReviewGraph> for ReviewGraphOut {
    fn from(graph: &ReviewGraph) -> Self {
        let mark = |mark: &ReviewMark| match mark {
            ReviewMark::Kept => 0,
            ReviewMark::Added => 1,
            ReviewMark::Changed => 2,
            ReviewMark::Removed => 3,
        };

        ReviewGraphOut {
            picture: Arc::new(HeldPicture {
                picture: graph.picture().clone(),
                hues: graph.hues().to_vec(),
            }),
            steps: graph.steps().iter().map(mark).collect(),
            links: graph.links().iter().map(mark).collect(),
        }
    }
}

// A roadmap's Graph as it stood at one moment. A step goes by its place in the roadmap's order.
#[derive(uniffi::Object)]
pub struct HeldGraph(pub(crate) RoadmapGraph);

#[uniffi::export]
impl HeldGraph {
    pub fn picture(&self) -> Result<Arc<HeldPicture>, FailureOut> {
        FailureOut::or_read("roadmap.graph_picture", || {
            Arc::new(HeldPicture {
                picture: self.0.picture().clone(),
                hues: self.0.rows().iter().map(|row| row.hue()).collect(),
            })
        })
    }

    // The places of the steps that open a roadmap.
    pub fn openings(&self) -> Result<Vec<u32>, FailureOut> {
        FailureOut::or_read("roadmap.graph_openings", || {
            let rows = self.0.rows().iter().enumerate();
            rows.filter(|(_, row)| row.opens().is_some()).map(|(at, _)| at as u32).collect()
        })
    }

    pub fn place(&self, step: String) -> Result<Option<u32>, FailureOut> {
        FailureOut::or_read("roadmap.graph_place", || {
            self.0.place(&step).map(|place| place as u32)
        })
    }

    // The steps at these places, as the Board has them.
    pub fn steps(&self, places: Vec<u32>) -> Result<Vec<BoardStepOut>, FailureOut> {
        FailureOut::or_read("roadmap.graph_steps", || {
            let rows = places.iter().filter_map(|place| self.0.rows().get(*place as usize));
            rows.map(|row| BoardStepOut::new(row, None)).collect()
        })
    }
}

// What is drawn of a Graph, whatever its steps are to the one who looks. A step goes by its place in it.
#[derive(uniffi::Object)]
pub struct HeldPicture {
    picture: Picture,
    hues: Vec<Hue>,
}

#[uniffi::export]
impl HeldPicture {
    // Whether no step stands elsewhere than in the other one, whose seats then need not be asked for again.
    pub fn is_seated_as(&self, other: Arc<HeldPicture>) -> bool {
        self.picture.is_seated_as(&other.picture)
    }

    pub fn seats(&self) -> Result<GraphSeatsOut, FailureOut> {
        FailureOut::or_read("roadmap.graph_seats", || GraphSeatsOut::from(&self.picture))
    }

    // A byte for each step: 0 while it is locked, 1 up next, 2 done.
    pub fn states(&self) -> Result<Vec<u8>, FailureOut> {
        FailureOut::or_read("roadmap.graph_states", || {
            let states = self.picture.tiers().iter().map(|tier| match tier {
                Tier::Locked => 0,
                Tier::Available => 1,
                Tier::Complete => 2,
            });
            states.collect()
        })
    }

    // A byte for each step: the place of its hue in `RoadmapHue`.
    pub fn hues(&self) -> Result<Vec<u8>, FailureOut> {
        FailureOut::or_read("roadmap.graph_hues", || {
            self.hues.iter().map(|hue| RoadmapHue::from(*hue) as u8).collect()
        })
    }

    pub fn framing(&self, canvas: GraphCanvasIn) -> Result<GraphFramingOut, FailureOut> {
        FailureOut::or_read("roadmap.graph_framing", || {
            let canvas = Canvas::from(&canvas);
            let picture = &self.picture;

            GraphFramingOut {
                fit: GraphCamera::from(&canvas.fit(picture)),
                readable: canvas.working_zoom(),
                floor: canvas.floor(picture),
                ceiling: canvas.ceiling(),
            }
        })
    }

    // Begins to wrap the steps' names. Those of an earlier wrapping in the same type are not measured again.
    pub fn wrap_names(
        &self,
        size: NameSizeIn,
        earlier: Option<Arc<HeldNames>>,
    ) -> Result<Arc<NameWrapping>, FailureOut> {
        FailureOut::or_read("roadmap.graph_names", || {
            let texts = match earlier {
                Some(earlier) => earlier.0.clone(),
                None => CaptionTexts::empty(CaptionSize::new(size.line, size.widest)),
            };

            Arc::new(NameWrapping::new(texts.wrap(self.picture.roadmap())))
        })
    }

    // Which names stand on a canvas at one moment, and where. What was placed last says which of them stay.
    pub fn place_names(
        &self,
        names: Arc<HeldNames>,
        moment: GraphMomentIn,
        last: Option<Arc<PlacedNames>>,
    ) -> Result<Arc<PlacedNames>, FailureOut> {
        FailureOut::or_read("roadmap.graph_place_names", || {
            let steps = self.picture.roadmap().steps();
            let id = |place: u32| steps.get(place as usize).map(|step| step.id().clone());
            let additions: HashMap<StepId, Addition> = moment
                .additions
                .iter()
                .filter_map(|addition| Some((id(addition.step)?, Addition::from(addition))))
                .collect();
            let selected = moment.selected.and_then(id);
            let camera = Camera::from(&moment.camera);
            let canvas = Canvas::from(&moment.canvas);

            let placer =
                CaptionPlacer::new(&self.picture, &names.0, &canvas).with_additions(&additions);
            let none = CaptionRecords::empty();
            let last = last.as_ref().map_or(&none, |last| &last.records);
            let placed = placer.place(&Moment::new(camera, moment.now, selected, None), last);

            Arc::new(PlacedNames {
                names: placed.captions().iter().map(PlacedNameOut::from).collect(),
                records: placed.into_records(),
            })
        })
    }
}

// What stands while the seats do. Every list is flat, in the least byte first, since it is long and read whole.
#[derive(uniffi::Record)]
#[uniffi(name = "GraphSeats")]
pub struct GraphSeatsOut {
    // Two f64 for each step, across and down.
    pub seats: Vec<u8>,
    // A byte for each step: 1 where it follows none and is drawn larger.
    pub crowned: Vec<u8>,
    // Two u32 for each link, the places of the step it leaves and of the one it leads to.
    pub links: Vec<u8>,
    // Two f64 for each link, the point that its curve bends towards.
    pub bends: Vec<u8>,
    // A u32 for each step, their places in the order of a walk along the branches.
    pub walk: Vec<u8>,
    pub bounds: GraphBoundsOut,
    pub disc: GraphDiscOut,
}

impl From<&Picture> for GraphSeatsOut {
    fn from(picture: &Picture) -> Self {
        let point = |point: Point| [point.x(), point.y()].map(f64::to_le_bytes);
        let place = |place: usize| (place as u32).to_le_bytes();
        let links = picture.links().iter();
        let ends = links.clone().flat_map(|link| [link.from(), link.to()]);
        let places = picture.walk();

        let is_crowned = |step: &Step| u8::from(step.follows().is_empty());

        GraphSeatsOut {
            seats: picture.seats().iter().flat_map(|seat| point(*seat)).flatten().collect(),
            crowned: picture.roadmap().steps().iter().map(is_crowned).collect(),
            links: ends.flat_map(|end| place(end.index())).collect(),
            bends: links.flat_map(|link| point(link.curve().control())).flatten().collect(),
            walk: places.iter().flat_map(|step| place(step.index())).collect(),
            bounds: GraphBoundsOut {
                left: picture.bounds().left(),
                top: picture.bounds().top(),
                right: picture.bounds().right(),
                bottom: picture.bounds().bottom(),
            },
            disc: GraphDiscOut {
                width: BODY_WU,
                least: MIN_BODY_PX,
                crowned_scale: ROOT_BODY_SCALE,
                crowned_least: MIN_ROOT_BODY_PX,
                name_pad: CAPTION_PAD_PX,
            },
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "GraphBounds")]
pub struct GraphBoundsOut {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

// How wide a step's disc is in the world, and at least on a screen, and the pad within a name's box.
#[derive(uniffi::Record)]
#[uniffi(name = "GraphDisc")]
pub struct GraphDiscOut {
    pub width: f64,
    pub least: f64,
    pub crowned_scale: f64,
    pub crowned_least: f64,
    pub name_pad: f64,
}

// The point of the world in the middle of the canvas, and how many dp a unit of the world takes.
#[derive(Clone, Copy, uniffi::Record)]
pub struct GraphCamera {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

impl From<&Camera> for GraphCamera {
    fn from(camera: &Camera) -> Self {
        GraphCamera {
            x: camera.centre().x(),
            y: camera.centre().y(),
            zoom: camera.zoom(),
        }
    }
}

impl From<&GraphCamera> for Camera {
    fn from(camera: &GraphCamera) -> Self {
        Camera::new(Point::new(camera.x, camera.y), camera.zoom)
    }
}

// The canvas in dp, what the bars and the phone's own edges cover of it, and how wide a step's disc reads well.
#[derive(uniffi::Record)]
#[uniffi(name = "GraphCanvas")]
pub struct GraphCanvasIn {
    pub width: f64,
    pub height: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
    pub disc: f64,
}

impl From<&GraphCanvasIn> for Canvas {
    fn from(canvas: &GraphCanvasIn) -> Self {
        Canvas::new(
            Viewport::new(canvas.width, canvas.height),
            Insets::new(canvas.top, canvas.right, canvas.bottom, canvas.left),
            Vec::new(),
            canvas.disc / BODY_WU,
        )
    }
}

// The camera that shows the whole roadmap, the zoom at which a step reads well, and those a pinch stops at.
#[derive(uniffi::Record)]
#[uniffi(name = "GraphFraming")]
pub struct GraphFramingOut {
    pub fit: GraphCamera,
    pub readable: f64,
    pub floor: f64,
    pub ceiling: f64,
}

// How high a line of a name is, and the most that its words take across, in dp.
#[derive(uniffi::Record)]
#[uniffi(name = "NameSize")]
pub struct NameSizeIn {
    pub line: f64,
    pub widest: f64,
}

// Names on the way to being wrapped: it asks how wide the phone draws some words, until it asks for none.
#[derive(uniffi::Object)]
pub struct NameWrapping {
    asked: Vec<String>,
    names: Option<Arc<HeldNames>>,
    // One answer takes it.
    lacks: Mutex<Option<Lacks>>,
}

impl NameWrapping {
    fn new(wrapping: Wrapping) -> NameWrapping {
        match wrapping {
            Wrapping::Wrapped(texts) => NameWrapping {
                asked: Vec::new(),
                names: Some(Arc::new(HeldNames(texts))),
                lacks: Mutex::new(None),
            },
            Wrapping::Lacks(lacks) => NameWrapping {
                asked: lacks.texts().to_vec(),
                names: None,
                lacks: Mutex::new(Some(lacks)),
            },
        }
    }
}

#[uniffi::export]
impl NameWrapping {
    pub fn asked(&self) -> Vec<String> {
        self.asked.clone()
    }

    // None while anything is asked.
    pub fn names(&self) -> Option<Arc<HeldNames>> {
        self.names.clone()
    }

    // Goes on with a width in dp for each of the texts asked. None where these are not their widths, or were told already.
    pub fn told(&self, widths: Vec<f64>) -> Result<Option<Arc<NameWrapping>>, FailureOut> {
        FailureOut::or_read("roadmap.graph_names_told", || {
            let lacks = self.lacks.lock().unwrap_or_else(PoisonError::into_inner).take()?;
            let wrapping = lacks.measured(&widths).ok()?;

            Some(Arc::new(NameWrapping::new(wrapping)))
        })
    }
}

// The names of a roadmap's steps, wrapped in one type.
#[derive(uniffi::Object)]
pub struct HeldNames(CaptionTexts);

// The canvas at one moment of a clock in ms.
#[derive(uniffi::Record)]
#[uniffi(name = "GraphMoment")]
pub struct GraphMomentIn {
    pub canvas: GraphCanvasIn,
    pub camera: GraphCamera,
    pub now: u64,
    pub selected: Option<u32>,
    pub additions: Vec<NameAdditionIn>,
}

// What stands with a step's name: room before its first line, and a line of its own under the last.
#[derive(uniffi::Record)]
#[uniffi(name = "NameAddition")]
pub struct NameAdditionIn {
    pub step: u32,
    pub before: f64,
    pub under_width: f64,
    pub under_height: f64,
}

impl From<&NameAdditionIn> for Addition {
    fn from(addition: &NameAdditionIn) -> Self {
        Addition::new(addition.before, addition.under_width, addition.under_height)
    }
}

#[derive(uniffi::Object)]
pub struct PlacedNames {
    names: Vec<PlacedNameOut>,
    records: CaptionRecords,
}

#[uniffi::export]
impl PlacedNames {
    pub fn names(&self) -> Vec<PlacedNameOut> {
        self.names.clone()
    }

    // When a name comes or goes by itself, or none while all of them stay.
    pub fn changes_at(&self) -> Option<u64> {
        self.records.next_deadline()
    }
}

#[derive(Clone, Copy, uniffi::Enum)]
pub enum NameSide {
    Below,
    Above,
    Right,
    Left,
}

impl From<Anchor> for NameSide {
    fn from(anchor: Anchor) -> Self {
        match anchor {
            Anchor::Below => NameSide::Below,
            Anchor::Above => NameSide::Above,
            Anchor::Right => NameSide::Right,
            Anchor::Left => NameSide::Left,
        }
    }
}

// A name in its box on the canvas, in dp, on one side of its step's disc. One that waits is not drawn yet.
#[derive(Clone, uniffi::Record)]
#[uniffi(name = "PlacedName")]
pub struct PlacedNameOut {
    pub step: u32,
    pub lines: Vec<String>,
    pub side: NameSide,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub waits: bool,
}

impl From<&Caption<'_>> for PlacedNameOut {
    fn from(caption: &Caption<'_>) -> Self {
        PlacedNameOut {
            step: caption.step().index() as u32,
            lines: caption.lines().to_vec(),
            side: NameSide::from(caption.anchor()),
            left: caption.left(),
            top: caption.top(),
            width: caption.width(),
            height: caption.height(),
            waits: !caption.shown(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::{Folder, open_roadmap};

    // Two phones without a network link the same two steps, each the other way round.
    #[test]
    fn steps_that_follow_one_another_have_no_graph_and_that_is_told() {
        let folder = Folder::new("circle");
        let id = "t_000000000000000a";
        folder.plant_roadmap(id, &["big", "small"], &[("big", "small"), ("small", "big")]);
        let device = folder.device();

        let read = device.roadmap_graph(open_roadmap(&device, id), None);

        assert!(read.graph.is_none());
        assert_eq!(
            format!("{:?}", read.turn.reports),
            r#"[ReportOut { call: "roadmap.graph", cause: Failure { word: "graph.circle", code: None } }]"#
        );
    }
}
