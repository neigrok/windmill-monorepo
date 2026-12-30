use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use crate::ids::StepId;
use crate::records::EdgeKey;
use crate::written_plan::plan::PlanStep;

// A step of a plan with those of the plan it follows, as they are linked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedStep<'p> {
    place: usize,
    step: &'p PlanStep,
    follows: Vec<&'p PlanStep>,
}

impl<'p> PlacedStep<'p> {
    // Where the plan has it.
    pub fn place(&self) -> usize {
        self.place
    }

    pub fn step(&self) -> &'p PlanStep {
        self.step
    }

    pub fn follows(&self) -> &[&'p PlanStep] {
        &self.follows
    }
}

// The first link, by its place among them, that closes a loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopedLink(pub usize);

// The steps of a plan in the order they are written: each once all that it follows are, and else as the plan has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement<'p>(Vec<PlacedStep<'p>>);

impl<'p> Placement<'p> {
    // A link names two of the steps.
    pub fn new(steps: &'p [PlanStep], links: &[EdgeKey]) -> Result<Placement<'p>, LoopedLink> {
        let places: BTreeMap<&StepId, usize> =
            steps.iter().enumerate().map(|(place, step)| (step.key(), place)).collect();
        let mut leading = vec![Vec::new(); steps.len()];
        let mut led = vec![Vec::new(); steps.len()];
        let mut seen = BTreeSet::new();
        for link in links.iter().filter(|link| seen.insert(*link)) {
            leading[places[link.to()]].push(places[link.from()]);
            led[places[link.from()]].push(places[link.to()]);
        }

        let mut waiting: Vec<usize> = leading.iter().map(Vec::len).collect();
        let free = (0..steps.len()).filter(|&place| waiting[place] == 0);
        let mut ready: BinaryHeap<Reverse<usize>> = free.map(Reverse).collect();
        let mut placed = Vec::with_capacity(steps.len());
        while let Some(Reverse(place)) = ready.pop() {
            placed.push(PlacedStep {
                place,
                step: &steps[place],
                follows: leading[place].iter().map(|&from| &steps[from]).collect(),
            });

            for &next in &led[place] {
                waiting[next] -= 1;
                if waiting[next] == 0 {
                    ready.push(Reverse(next));
                }
            }
        }

        // One in a loop, or behind one, waits for ever.
        if placed.len() == steps.len() {
            return Ok(Placement(placed));
        }
        let closes =
            |link: &EdgeKey| Placement::leads(&led, places[link.to()], places[link.from()]);
        Err(LoopedLink(
            links.iter().position(closes).unwrap_or_default(),
        ))
    }

    fn leads(led: &[Vec<usize>], from: usize, to: usize) -> bool {
        let mut reached = BTreeSet::new();
        let mut waiting = vec![from];
        while let Some(place) = waiting.pop() {
            if reached.insert(place) {
                waiting.extend(&led[place]);
            }
        }

        reached.contains(&to)
    }

    pub fn steps(&self) -> &[PlacedStep<'p>] {
        &self.0
    }
}
