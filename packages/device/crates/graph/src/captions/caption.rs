use std::collections::HashMap;

use crate::arithmetic::max;
use crate::captions::wrapping::CaptionText;
use crate::geometry::{Circle, Point, Rect};
use crate::steps::{Place, StepId};
use crate::theme::{BODY_WU, CAPTION_GAP_PX, CAPTION_PAD_PX, MIN_BODY_PX};

// The px a body is drawn in from which the available steps are named beside the landmarks, and then every step.
const FRONTIER_BODY_PX: f64 = 12.0;
const WORKING_BODY_PX: f64 = 18.0;

// How long a caption is placed before it shows, and how long a shown one stays once it has lost its place.
const SHOW_AFTER_MS: u64 = 200;
const HIDE_AFTER_MS: u64 = 200;

// A step's claim to a caption, the strongest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    Selected,
    Hovered,
    // What the selected step is seated by, and what is seated by it.
    Family,
    // A crowned root, or the head of a large branch.
    Landmark,
    // An available step.
    Frontier,
    Rest,
}

impl Rank {
    // The last rank named at a zoom, by the width a body is drawn in, which has a floor.
    pub fn last_named(zoom: f64) -> Rank {
        let body_px = max(BODY_WU * zoom, MIN_BODY_PX);
        if body_px < FRONTIER_BODY_PX {
            return Rank::Landmark;
        }
        if body_px < WORKING_BODY_PX {
            return Rank::Frontier;
        }

        Rank::Rest
    }
}

// The side of its disc that a caption sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Below,
    Above,
    Right,
    Left,
}

impl Anchor {
    // In the order they are tried: the last one held first, so that a caption stays put across small moves.
    pub(super) fn tried_after(held: Option<Anchor>) -> impl Iterator<Item = Anchor> {
        let all = [Anchor::Below, Anchor::Above, Anchor::Right, Anchor::Left];
        let others = all.into_iter().filter(move |anchor| Some(*anchor) != held);
        held.into_iter().chain(others)
    }

    pub(super) fn bounds(self, disc: &Circle, width: f64, height: f64) -> Rect {
        let x = disc.centre().x();
        let y = disc.centre().y();
        let rim = disc.radius();
        let (left, top, right, bottom) = match self {
            Anchor::Below => {
                let top = y + rim + CAPTION_GAP_PX;
                (x - width / 2.0, top, x + width / 2.0, top + height)
            }
            Anchor::Above => {
                let bottom = y - rim - CAPTION_GAP_PX;
                (x - width / 2.0, bottom - height, x + width / 2.0, bottom)
            }
            Anchor::Right => {
                let left = x + rim + CAPTION_GAP_PX;
                (left, y - height / 2.0, left + width, y + height / 2.0)
            }
            Anchor::Left => {
                let right = x - rim - CAPTION_GAP_PX;
                (right - width, y - height / 2.0, right, y + height / 2.0)
            }
        };

        Rect::new(Point::new(left, top), Point::new(right, bottom))
    }
}

// What a caption holds beside its name: room before the first line, and a line of its own size under the last.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Addition {
    before_px: f64,
    under_width: f64,
    under_height: f64,
}

impl Addition {
    pub fn new(before_px: f64, under_width: f64, under_height: f64) -> Addition {
        Addition {
            before_px,
            under_width,
            under_height,
        }
    }

    // How wide and how high the caption is with its padding.
    pub(super) fn around(&self, text: &CaptionText) -> (f64, f64) {
        let width = max(text.width() + self.before_px, self.under_width);

        (
            width + CAPTION_PAD_PX * 2.0,
            text.height() + self.under_height,
        )
    }
}

// A name placed on the canvas, in px. One that is not shown yet holds its place and is not drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caption<'a> {
    step: Place,
    text: &'a CaptionText,
    anchor: Anchor,
    corner: Point,
    width: f64,
    height: f64,
    shown: bool,
}

impl<'a> Caption<'a> {
    pub(super) fn new(
        step: Place,
        text: &'a CaptionText,
        record: &Record,
        corner: Point,
        size: (f64, f64),
    ) -> Caption<'a> {
        let (width, height) = size;

        Caption {
            step,
            text,
            anchor: record.anchor,
            corner,
            width,
            height,
            shown: record.on_screen(),
        }
    }

    pub fn step(&self) -> Place {
        self.step
    }

    pub fn lines(&self) -> &'a [String] {
        self.text.lines()
    }

    pub fn anchor(&self) -> Anchor {
        self.anchor
    }

    pub fn left(&self) -> f64 {
        self.corner.x()
    }

    pub fn top(&self) -> f64 {
        self.corner.y()
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn height(&self) -> f64 {
        self.height
    }

    pub fn shown(&self) -> bool {
        self.shown
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Pending,
    Shown,
    // It has lost its place, and is drawn there until its time is up.
    Leaving,
}

// What one pass leaves the next about a caption: how far along it is, since when, and where it sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Record {
    phase: Phase,
    since: u64,
    anchor: Anchor,
}

impl Record {
    // A caption that has a place: a forced one shows at once, any other once it has been placed long enough.
    pub(super) fn placed(held: Option<&Record>, anchor: Anchor, forced: bool, now: u64) -> Record {
        let phase = match held {
            _ if forced => Phase::Shown,
            None => Phase::Pending,
            Some(record) => match record.phase {
                Phase::Pending if now.saturating_sub(record.since) < SHOW_AFTER_MS => {
                    Phase::Pending
                }
                Phase::Pending | Phase::Shown | Phase::Leaving => Phase::Shown,
            },
        };
        let since = held.filter(|record| record.phase == phase).map_or(now, |record| record.since);

        Record {
            phase,
            since,
            anchor,
        }
    }

    // A caption that has lost its place: none where it was never shown, or where its time is up.
    pub(super) fn leaving(&self, now: u64) -> Option<Record> {
        let since = match self.phase {
            Phase::Pending => return None,
            Phase::Shown => now,
            Phase::Leaving => self.since,
        };

        (now.saturating_sub(since) < HIDE_AFTER_MS).then_some(Record {
            phase: Phase::Leaving,
            since,
            anchor: self.anchor,
        })
    }

    pub(super) fn anchor(&self) -> Anchor {
        self.anchor
    }

    pub(super) fn on_screen(&self) -> bool {
        match self.phase {
            Phase::Pending => false,
            Phase::Shown | Phase::Leaving => true,
        }
    }

    // When it changes by itself, if nothing else does.
    fn due(&self) -> Option<u64> {
        match self.phase {
            Phase::Pending => Some(self.since.saturating_add(SHOW_AFTER_MS)),
            Phase::Shown => None,
            Phase::Leaving => Some(self.since.saturating_add(HIDE_AFTER_MS)),
        }
    }
}

// The captions a pass placed, by step: the next pass starts from them, on this picture or on a later one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptionRecords(HashMap<StepId, Record>);

impl CaptionRecords {
    pub fn empty() -> CaptionRecords {
        CaptionRecords(HashMap::new())
    }

    // The clock at which the next caption changes; none while each stays as it is.
    pub fn next_deadline(&self) -> Option<u64> {
        self.0.values().filter_map(Record::due).min()
    }

    pub(super) fn insert(&mut self, step: &StepId, record: Record) {
        self.0.insert(step.clone(), record);
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&StepId, &Record)> {
        self.0.iter()
    }
}
