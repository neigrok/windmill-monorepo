use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use device_graph::framing::{Across, Block, Camera, Canvas, Down, Insets, Viewport};
use device_graph::geometry::Point;
use device_graph::layout::engine::LayoutName;
use device_graph::picture::Picture;
use device_graph::roadmap::Roadmap;
use device_graph::steps::{Stamp, Step, StepId};
use serde::Deserialize;
use serde::de::DeserializeOwned;

// A roadmap and every number the web draws of it, as its file has them. Numbers compare by value, never by a tolerance.
#[derive(Deserialize)]
pub struct Fixture {
    pub name: String,
    pub roadmap: RoadmapRow,
    pub engine: String,
    pub seats: Vec<[f64; 2]>,
    pub tiers: Vec<u8>,
    pub links: Vec<LinkRow>,
    pub bounds: BoundsRow,
    pub canvases: Vec<CanvasRow>,
}

#[derive(Deserialize)]
pub struct RoadmapRow {
    pub steps: Vec<StepRow>,
    pub done: Vec<String>,
}

#[derive(Deserialize)]
pub struct StepRow {
    pub id: String,
    pub label: String,
    pub ord: String,
    pub born: String,
    pub color: String,
    pub follows: Vec<String>,
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct LinkRow {
    pub from: String,
    pub to: String,
    pub kind: String,
    pub sway: f64,
    pub cx: f64,
    pub cy: f64,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BoundsRow {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasRow {
    pub name: String,
    pub viewport: ViewportRow,
    pub insets: InsetsRow,
    pub blocks: Vec<BlockRow>,
    pub working_zoom: f64,
    pub fit: CameraRow,
    pub floor: f64,
    pub focus: Vec<FocusRow>,
    pub passes: Vec<PassRow>,
}

#[derive(Deserialize)]
pub struct ViewportRow {
    pub width: f64,
    pub height: f64,
}

#[derive(Deserialize)]
pub struct InsetsRow {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

#[derive(Deserialize)]
pub struct BlockRow {
    pub left: Option<f64>,
    pub right: Option<f64>,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct CameraRow {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct FocusRow {
    pub step: String,
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassRow {
    pub now: u64,
    pub camera: CameraRow,
    pub selected: Option<String>,
    pub hovered: Option<String>,
    pub rank_limit: u8,
    pub captions: Vec<CaptionRow>,
    pub next_deadline: Option<u64>,
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct CaptionRow {
    pub id: String,
    pub anchor: u8,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub lines: Vec<String>,
    pub shown: bool,
}

impl Fixture {
    pub const NAMES: [&str; 13] = [
        "archipelago",
        "braided",
        "ceiling",
        "deep",
        "empty",
        "fallback",
        "fallback-roots",
        "handbook",
        "ids",
        "islands",
        "learn-to-sail",
        "scripts",
        "wide",
    ];

    pub fn directory() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../api-contract/roadmap/layout")
    }

    pub fn read<T: DeserializeOwned>(name: &str) -> T {
        let text = fs::read_to_string(Fixture::directory().join(format!("{name}.json"))).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    pub fn all() -> impl Iterator<Item = Fixture> {
        Fixture::NAMES.into_iter().map(Fixture::read)
    }

    // The fixture's roadmap as the crate draws it. The two files the web seats by its fallback name the fallback.
    pub fn picture(&self) -> Picture {
        let layout = match self.engine.as_str() {
            "bubble" => LayoutName::Bubble,
            "radial" => LayoutName::Radial,
            engine => panic!("no layout is named {engine}"),
        };
        let steps = self.roadmap.steps.iter().map(StepRow::step).collect();
        let done: HashSet<StepId> = self.roadmap.done.iter().map(|id| StepId::new(id)).collect();

        let picture = Picture::new(Roadmap::new(steps).unwrap(), layout).unwrap().with_done(&done);
        assert_eq!(picture.layout(), layout, "{}", self.name);

        picture
    }
}

impl StepRow {
    fn step(&self) -> Step {
        let mut born = self.born.splitn(3, ':');
        let ms = born.next().unwrap().parse().unwrap();
        let counter = born.next().unwrap().parse().unwrap();
        let born = Stamp::new(ms, counter, born.next().unwrap());

        let follows = self.follows.iter().map(|id| StepId::new(id)).collect();
        Step::new(
            StepId::new(&self.id),
            &self.label,
            &self.ord,
            born,
            &self.color,
            follows,
        )
    }
}

impl CanvasRow {
    pub fn canvas(&self) -> Canvas {
        let blocks = self.blocks.iter().map(|block| {
            let across = match (block.left, block.right) {
                (Some(left), None) => Across::Left(left),
                (None, Some(right)) => Across::Right(right),
                _ => panic!("a block keeps its distance from one side"),
            };
            let down = match (block.top, block.bottom) {
                (Some(top), None) => Down::Top(top),
                (None, Some(bottom)) => Down::Bottom(bottom),
                _ => panic!("a block keeps its distance from the top or the bottom"),
            };
            Block::new(across, down, block.width, block.height)
        });
        let insets = &self.insets;

        Canvas::new(
            Viewport::new(self.viewport.width, self.viewport.height),
            Insets::new(insets.top, insets.right, insets.bottom, insets.left),
            blocks.collect(),
            self.working_zoom,
        )
    }
}

impl CameraRow {
    pub fn new(camera: &Camera) -> CameraRow {
        CameraRow {
            x: camera.centre().x(),
            y: camera.centre().y(),
            zoom: camera.zoom(),
        }
    }

    pub fn camera(&self) -> Camera {
        Camera::new(Point::new(self.x, self.y), self.zoom)
    }
}
