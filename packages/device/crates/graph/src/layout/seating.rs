use crate::arithmetic::AngleTooLarge;
use crate::geometry::Point;
use crate::layout::bubble::engine::BubbleLayout;
use crate::layout::engine::{LayoutEngine, LayoutName};
use crate::layout::proposed_seats::ProposedSeats;
use crate::layout::radial_fallback::RadialLayout;
use crate::roadmap::Roadmap;
use crate::steps::{PerStep, Place};

// A roadmap's seats and the layout that gave them.
#[derive(Clone, Debug)]
pub(crate) struct Seating {
    layout: LayoutName,
    seats: PerStep<Point>,
}

impl Seating {
    pub(crate) fn new(roadmap: &Roadmap, layout: LayoutName) -> Result<Seating, AngleTooLarge> {
        match layout {
            LayoutName::Bubble => Seating::with_fallback(&BubbleLayout, roadmap),
            LayoutName::Radial => Seating::by(&RadialLayout, roadmap),
        }
    }

    // The fallback seats what a layout refuses: its own angles lie within one turn, and none that small is refused.
    fn with_fallback(
        layout: &impl LayoutEngine,
        roadmap: &Roadmap,
    ) -> Result<Seating, AngleTooLarge> {
        Seating::by(layout, roadmap).or_else(|_| Seating::by(&RadialLayout, roadmap))
    }

    fn by(layout: &impl LayoutEngine, roadmap: &Roadmap) -> Result<Seating, AngleTooLarge> {
        Ok(Seating {
            layout: layout.name(),
            seats: layout.seats(roadmap)?,
        })
    }

    // The same with these steps near what they are linked to.
    pub(crate) fn with_proposed(
        self,
        roadmap: &Roadmap,
        proposed: Vec<Place>,
    ) -> Result<Seating, AngleTooLarge> {
        Ok(Seating {
            layout: self.layout,
            seats: ProposedSeats::new(roadmap, proposed).moved(self.seats)?,
        })
    }

    pub(crate) fn layout(&self) -> LayoutName {
        self.layout
    }

    pub(crate) fn seats(&self) -> &PerStep<Point> {
        &self.seats
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arithmetic::{REDUCIBLE_BELOW, cos};
    use crate::steps::{Stamp, Step, StepId};

    #[test]
    fn a_roadmap_the_layout_refuses_is_seated_by_the_fallback() {
        struct Refusing;
        impl LayoutEngine for Refusing {
            fn name(&self) -> LayoutName {
                LayoutName::Bubble
            }

            fn seats(&self, roadmap: &Roadmap) -> Result<PerStep<Point>, AngleTooLarge> {
                let x = cos(REDUCIBLE_BELOW)?;
                Ok(roadmap.per_step(|_| Point::new(x, 0.0)))
            }
        }
        let step = |id: &str, follows: &[&str]| {
            let follows = follows.iter().map(|id| StepId::new(id)).collect();
            let born = Stamp::new(0, 0, "");
            Step::new(StepId::new(id), "Big task", "a0", born, "sky", follows)
        };
        let steps = vec![
            step("a", &[]),
            step("b", &["a"]),
            step("c", &["a"]),
            step("d", &["c"]),
        ];
        let roadmap = Roadmap::new(steps).unwrap();

        let refused = Refusing.seats(&roadmap).unwrap_err();
        let seating = Seating::with_fallback(&Refusing, &roadmap).unwrap();
        let radial = Seating::new(&roadmap, LayoutName::Radial).unwrap();

        assert_eq!(
            refused.to_string(),
            "an angle of 1647100 is not below 1647100"
        );
        assert_eq!(seating.layout(), LayoutName::Radial);
        assert_eq!(seating.seats(), radial.seats());
    }
}
