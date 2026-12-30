use crate::arithmetic::{max, min};
use crate::geometry::{Circle, Point, Rect, Vector};
use crate::theme::{
    BODY_WU, CAPTION_CHAR_PX, CAPTION_GAP_PX, CAPTION_LINE_PX, CAPTION_MAX_LINES,
    CAPTION_MAX_WIDTH_PX, CAPTION_PAD_PX, CAPTION_TEXT_PX, ROOT_BODY_SCALE, WORKING_ZOOM,
};

// The box a step reserves about its disc's centre, its caption below, from the length of its label alone.
#[derive(Clone, Debug)]
pub(crate) struct Footprint {
    bounds: Rect,
    disc_radius: f64,
}

impl Footprint {
    pub(crate) fn new(label: &str, root: bool) -> Footprint {
        let scale = if root { ROOT_BODY_SCALE } else { 1.0 };
        let body_px = BODY_WU * scale * WORKING_ZOOM;

        let text_px = CAPTION_CHAR_PX * label.chars().count() as f64;
        let caption_px = min(CAPTION_MAX_WIDTH_PX, CAPTION_PAD_PX * 2.0 + text_px);
        let lines = if text_px <= CAPTION_TEXT_PX {
            1.0
        } else {
            CAPTION_MAX_LINES
        };

        let width = max(body_px, caption_px) / WORKING_ZOOM;
        let height = (body_px + CAPTION_GAP_PX + lines * CAPTION_LINE_PX) / WORKING_ZOOM;
        let disc_radius = body_px / WORKING_ZOOM / 2.0;
        let bounds = Rect::new(
            Point::new(-(width / 2.0), -disc_radius),
            Point::new(width / 2.0, -disc_radius + height),
        );

        Footprint {
            bounds,
            disc_radius,
        }
    }

    pub(crate) fn bounds_at(&self, seat: Point) -> Rect {
        self.bounds.moved(Vector::new(seat.x(), seat.y()))
    }

    pub(crate) fn disc_at(&self, seat: Point) -> Circle {
        Circle::new(seat, self.disc_radius)
    }

    // The radius of the circle about the disc's centre that holds the whole box.
    pub(crate) fn reach(&self) -> f64 {
        let across = max(-self.bounds.left(), self.bounds.right());
        let down = max(-self.bounds.top(), self.bounds.bottom());
        Vector::new(across, down).length()
    }
}
