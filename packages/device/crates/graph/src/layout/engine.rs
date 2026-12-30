use crate::arithmetic::AngleTooLarge;
use crate::geometry::Point;
use crate::roadmap::Roadmap;
use crate::steps::PerStep;

// Bubble is the normal layout and radial its fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutName {
    Bubble,
    Radial,
}

// Seats every step of a roadmap in world units, or refuses the roadmap.
pub(crate) trait LayoutEngine {
    fn name(&self) -> LayoutName;

    fn seats(&self, roadmap: &Roadmap) -> Result<PerStep<Point>, AngleTooLarge>;
}
