use crate::arithmetic::{max, min};
use crate::geometry::{Point, Rect, Vector};
use crate::picture::Picture;
use crate::steps::StepId;
use crate::theme::NODE_SIZE;

// The lowest zoom is this share of the one that fits the whole roadmap: a pinch can back off, never lose it.
const FLOOR_BELOW_FIT: f64 = 0.5;
const FIT_PADDING: f64 = 0.9;
// A pinch goes in until a step is this many times the size it reads well at.
const CEILING_OVER_WORKING: f64 = 2.5;

// The air a focused step's family keeps inside the frame.
const FAMILY_PAD: f64 = NODE_SIZE * 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    width: f64,
    height: f64,
}

impl Viewport {
    pub fn new(width: f64, height: f64) -> Viewport {
        Viewport { width, height }
    }
}

// What the chrome covers along each side of the viewport, in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Insets {
    top: f64,
    right: f64,
    bottom: f64,
    left: f64,
}

impl Insets {
    pub fn new(top: f64, right: f64, bottom: f64, left: f64) -> Insets {
        Insets {
            top,
            right,
            bottom,
            left,
        }
    }
}

// The side a block keeps its distance from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Across {
    Left(f64),
    Right(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Down {
    Top(f64),
    Bottom(f64),
}

// A box of the chrome in a corner of the viewport, in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    across: Across,
    down: Down,
    width: f64,
    height: f64,
}

impl Block {
    pub fn new(across: Across, down: Down, width: f64, height: f64) -> Block {
        Block {
            across,
            down,
            width,
            height,
        }
    }

    fn bounds(&self, viewport: Viewport) -> Rect {
        let left = match self.across {
            Across::Left(inset) => inset,
            Across::Right(inset) => viewport.width - inset - self.width,
        };
        let top = match self.down {
            Down::Top(inset) => inset,
            Down::Bottom(inset) => viewport.height - inset - self.height,
        };

        Rect::new(
            Point::new(left, top),
            Point::new(left + self.width, top + self.height),
        )
    }
}

// The world point at the middle of the viewport, and the px a world unit takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    centre: Point,
    zoom: f64,
}

impl Camera {
    pub fn new(centre: Point, zoom: f64) -> Camera {
        Camera { centre, zoom }
    }

    pub fn centre(&self) -> Point {
        self.centre
    }

    pub fn zoom(&self) -> f64 {
        self.zoom
    }
}

// What a roadmap is drawn on: the viewport, the chrome over it, and the zoom at which a step reads well there.
#[derive(Clone, Debug)]
pub struct Canvas {
    viewport: Viewport,
    insets: Insets,
    blocks: Vec<Block>,
    working_zoom: f64,
}

impl Canvas {
    pub fn new(
        viewport: Viewport,
        insets: Insets,
        blocks: Vec<Block>,
        working_zoom: f64,
    ) -> Canvas {
        Canvas {
            viewport,
            insets,
            blocks,
            working_zoom,
        }
    }

    // The camera that shows the whole roadmap. A small one stops at the working zoom and leaves the canvas room.
    pub fn fit(&self, picture: &Picture) -> Camera {
        self.camera_over(picture.bounds().centre(), self.fitting_zoom(picture))
    }

    // The lowest zoom a hand can reach.
    pub fn floor(&self, picture: &Picture) -> f64 {
        self.fitting_zoom(picture) * FLOOR_BELOW_FIT
    }

    pub fn working_zoom(&self) -> f64 {
        self.working_zoom
    }

    pub fn ceiling(&self) -> f64 {
        self.working_zoom * CEILING_OVER_WORKING
    }

    // The camera that lands on a step, or on its whole family where the canvas holds it.
    pub fn focus(&self, picture: &Picture, step: &StepId) -> Option<Camera> {
        let step = picture.roadmap().place(step)?;
        let trunk = picture.roadmap().trunk();
        let seat = picture.seat(step);

        let relatives = trunk.parent(step).into_iter().chain(trunk.children(step).iter().copied());
        let family = relatives.fold(Rect::new(seat, seat), |family, relative| {
            family.with(picture.seat(relative))
        });

        let visible = self.visible();
        let fits = family.width() + FAMILY_PAD * 2.0 <= visible.dx() / self.working_zoom
            && family.height() + FAMILY_PAD * 2.0 <= visible.dy() / self.working_zoom;
        let target = if fits { family.centre() } else { seat };

        Some(self.camera_over(target, self.working_zoom))
    }

    // Where a point of the world lies on the canvas under a camera.
    pub(crate) fn screen(&self, camera: &Camera, point: Point) -> Point {
        let way = camera.centre.to(point);
        Point::new(
            way.dx() * camera.zoom + self.viewport.width / 2.0,
            way.dy() * camera.zoom + self.viewport.height / 2.0,
        )
    }

    // The world the viewport holds under a camera, chrome and all, and some px more on every side.
    pub(crate) fn world(&self, camera: &Camera, px_beyond: f64) -> Rect {
        let beyond = px_beyond / camera.zoom;
        let half_width = self.viewport.width / 2.0 / camera.zoom;
        let half_height = self.viewport.height / 2.0 / camera.zoom;
        let Camera { centre, .. } = camera;
        Rect::new(
            Point::new(
                centre.x() - half_width - beyond,
                centre.y() - half_height - beyond,
            ),
            Point::new(
                centre.x() + half_width + beyond,
                centre.y() + half_height + beyond,
            ),
        )
    }

    // What the insets leave of the viewport, in px.
    pub(crate) fn clear_area(&self) -> Rect {
        Rect::new(
            Point::new(self.insets.left, self.insets.top),
            Point::new(
                self.viewport.width - self.insets.right,
                self.viewport.height - self.insets.bottom,
            ),
        )
    }

    pub(crate) fn blocks(&self) -> impl Iterator<Item = Rect> + '_ {
        self.blocks.iter().map(|block| block.bounds(self.viewport))
    }

    fn visible(&self) -> Vector {
        Vector::new(
            max(
                1.0,
                self.viewport.width - self.insets.left - self.insets.right,
            ),
            max(
                1.0,
                self.viewport.height - self.insets.top - self.insets.bottom,
            ),
        )
    }

    // The zoom that shows the whole roadmap with some air, and no more than the working zoom.
    fn fitting_zoom(&self, picture: &Picture) -> f64 {
        let visible = self.visible();
        let across = visible.dx() / max(picture.bounds().width(), 1.0);
        let down = visible.dy() / max(picture.bounds().height(), 1.0);
        min(min(across, down) * FIT_PADDING, self.working_zoom)
    }

    // Where the camera stands so that a point of the world lies in the middle of what the insets leave.
    fn camera_over(&self, point: Point, zoom: f64) -> Camera {
        let across = (self.insets.right - self.insets.left) / (2.0 * zoom);
        let down = (self.insets.bottom - self.insets.top) / (2.0 * zoom);
        Camera {
            centre: Point::new(point.x() + across, point.y() + down),
            zoom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::engine::LayoutName;
    use crate::roadmap::Roadmap;
    use crate::steps::{Stamp, Step};

    #[test]
    fn chrome_wider_on_one_side_moves_the_middle_and_a_block_stands_off_its_own_corner() {
        let born = Stamp::new(0, 0, "");
        let step = Step::new(StepId::new("a"), "Big task", "a0", born, "sky", Vec::new());
        let roadmap = Roadmap::new(vec![step]).unwrap();
        let picture = Picture::new(roadmap, LayoutName::Bubble).unwrap();

        let canvas = Canvas::new(
            Viewport::new(1000.0, 800.0),
            Insets::new(100.0, 200.0, 50.0, 40.0),
            vec![
                Block::new(Across::Right(10.0), Down::Top(20.0), 300.0, 60.0),
                Block::new(Across::Left(10.0), Down::Bottom(20.0), 300.0, 60.0),
            ],
            1.0,
        );
        let camera = canvas.fit(&picture);
        let middle = canvas.screen(&camera, picture.bounds().centre());
        let blocks: Vec<Rect> = canvas.blocks().collect();

        assert_eq!(middle, Point::new(420.0, 425.0));
        assert_eq!(
            blocks,
            [
                Rect::new(Point::new(690.0, 20.0), Point::new(990.0, 80.0)),
                Rect::new(Point::new(10.0, 720.0), Point::new(310.0, 780.0)),
            ]
        );
    }
}
