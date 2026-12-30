use std::collections::HashMap;
use std::error::Error;
use std::fmt;

use crate::steps::{PerStep, Place, Step, StepId};
use crate::trunk::Trunk;

// Why a list of steps is no roadmap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Malformed {
    DuplicateStep(StepId),
    UnknownStep { followed: StepId, by: StepId },
    Cycle,
}

impl fmt::Display for Malformed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Malformed::DuplicateStep(id) => {
                write!(formatter, "two steps have the id {}", id.as_str())
            }
            Malformed::UnknownStep { followed, by } => {
                let (followed, by) = (followed.as_str(), by.as_str());
                write!(formatter, "{by} follows {followed}, which is no step here")
            }
            Malformed::Cycle => write!(formatter, "some steps follow each other in a circle"),
        }
    }
}

impl Error for Malformed {}

// Steps in the order their room hands them, what each of them follows, and the trunk they are seated along.
#[derive(Clone, Debug)]
pub struct Roadmap {
    steps: PerStep<Step>,
    places: HashMap<StepId, Place>,
    follows: Follows,
    trunk: Trunk,
}

impl Roadmap {
    pub fn new(steps: Vec<Step>) -> Result<Roadmap, Malformed> {
        let steps = PerStep::new(steps);

        let mut places = HashMap::new();
        for place in steps.places() {
            let id = steps.at(place).id();
            if places.insert(id.clone(), place).is_some() {
                return Err(Malformed::DuplicateStep(id.clone()));
            }
        }

        let follows = Follows::new(&steps, &places)?;
        let order = follows.topological_order()?;
        let trunk = Trunk::new(&steps, &follows.0, order);

        Ok(Roadmap {
            steps,
            places,
            follows,
            trunk,
        })
    }

    pub fn steps(&self) -> &[Step] {
        self.steps.values()
    }

    pub fn place(&self, id: &StepId) -> Option<Place> {
        self.places.get(id).copied()
    }

    pub(crate) fn places(&self) -> impl DoubleEndedIterator<Item = Place> + use<> {
        self.steps.places()
    }

    pub(crate) fn per_step<T>(&self, value: impl FnMut(Place) -> T) -> PerStep<T> {
        PerStep::new(self.places().map(value).collect())
    }

    pub(crate) fn step(&self, place: Place) -> &Step {
        self.steps.at(place)
    }

    pub(crate) fn followed(&self, place: Place) -> &[Place] {
        self.follows.0.at(place)
    }

    pub(crate) fn trunk(&self) -> &Trunk {
        &self.trunk
    }
}

// The places of the steps each step follows, in the order it names them.
#[derive(Clone, Debug)]
struct Follows(PerStep<Vec<Place>>);

impl Follows {
    fn new(steps: &PerStep<Step>, places: &HashMap<StepId, Place>) -> Result<Follows, Malformed> {
        let mut follows = Vec::new();
        for step in steps.values() {
            let mut followed = Vec::new();
            for id in step.follows() {
                let Some(place) = places.get(id) else {
                    return Err(Malformed::UnknownStep {
                        followed: id.clone(),
                        by: step.id().clone(),
                    });
                };
                followed.push(*place);
            }
            follows.push(followed);
        }

        Ok(Follows(PerStep::new(follows)))
    }

    // A queue: the steps that follow nothing, then each other step once all it follows has left the front.
    fn topological_order(&self) -> Result<Vec<Place>, Malformed> {
        let mut followers = PerStep::new(vec![Vec::new(); self.0.values().len()]);
        for step in self.0.places() {
            for followed in self.0.at(step) {
                followers.at_mut(*followed).push(step);
            }
        }

        let mut unmet = PerStep::new(self.0.values().iter().map(Vec::len).collect());
        let mut order: Vec<Place> =
            self.0.places().filter(|step| self.0.at(*step).is_empty()).collect();
        let mut front = 0;
        while let Some(leaving) = order.get(front).copied() {
            for follower in followers.at(leaving) {
                let unmet = unmet.at_mut(*follower);
                *unmet -= 1;
                if *unmet == 0 {
                    order.push(*follower);
                }
            }
            front += 1;
        }

        if order.len() != self.0.values().len() {
            return Err(Malformed::Cycle);
        }

        Ok(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::Stamp;

    fn step(id: &str, follows: &[&str]) -> Step {
        let follows = follows.iter().map(|id| StepId::new(id)).collect();
        Step::new(
            StepId::new(id),
            "John Doe's step",
            "a0",
            Stamp::new(0, 0, ""),
            "sky",
            follows,
        )
    }

    #[test]
    fn steps_that_make_no_graph_are_refused_by_their_ids_and_never_by_their_words() {
        let refused = [
            vec![step("a", &[]), step("a", &[])],
            vec![step("a", &["b"])],
            vec![step("a", &["b"]), step("b", &["a"]), step("c", &[])],
        ]
        .map(|steps| Roadmap::new(steps).unwrap_err().to_string());

        assert_eq!(
            refused,
            [
                "two steps have the id a",
                "a follows b, which is no step here",
                "some steps follow each other in a circle",
            ]
        );
    }

    #[test]
    fn two_spellings_of_one_letter_are_two_steps_and_order_by_code_unit() {
        let ids = ["\u{E9}", "e\u{301}", "\u{FF21}", "\u{1F600}"];
        let mut steps = vec![step("root", &[])];
        steps.extend(ids.map(|id| step(id, &["root"])));

        let roadmap = Roadmap::new(steps).unwrap();
        let root = roadmap.place(&StepId::new("root")).unwrap();
        let children: Vec<&str> = roadmap
            .trunk()
            .children(root)
            .iter()
            .map(|child| roadmap.step(*child).id().as_str())
            .collect();

        assert_eq!(children, ["e\u{301}", "\u{E9}", "\u{1F600}", "\u{FF21}"]);
    }
}
