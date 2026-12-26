use crate::arithmetic::AngleTooLarge;
use crate::geometry::Point;
use crate::layout::bubble::bubbles::Bubbles;
use crate::layout::bubble::forest::Forest;
use crate::layout::bubble::islands::Islands;
use crate::layout::engine::{LayoutEngine, LayoutName};
use crate::roadmap::Roadmap;
use crate::steps::PerStep;

// Each step's children fan out from it, away from its own link. Then what can slides inwards, and the trees settle.
pub(crate) struct BubbleLayout;

impl LayoutEngine for BubbleLayout {
    fn name(&self) -> LayoutName {
        LayoutName::Bubble
    }

    fn seats(&self, roadmap: &Roadmap) -> Result<PerStep<Point>, AngleTooLarge> {
        let forest = Forest::new(roadmap);
        let grown = Bubbles::new(&forest)?.seats()?;
        let islands = Islands::tucked(&forest, grown);

        Ok(islands.settled())
    }
}
