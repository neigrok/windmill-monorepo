use std::cmp::Ordering;

use crate::text::utf16_order;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StepId(String);

impl StepId {
    pub fn new(id: &str) -> StepId {
        StepId(id.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn order(&self, other: &StepId) -> Ordering {
        utf16_order(&self.0, &other.0)
    }
}

// When a step was made; one made at no known time carries zeros and no actor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    ms: u64,
    counter: u64,
    actor: String,
}

impl Stamp {
    pub fn new(ms: u64, counter: u64, actor: &str) -> Stamp {
        Stamp {
            ms,
            counter,
            actor: actor.to_owned(),
        }
    }

    fn order(&self, other: &Stamp) -> Ordering {
        self.ms
            .cmp(&other.ms)
            .then(self.counter.cmp(&other.counter))
            .then_with(|| utf16_order(&self.actor, &other.actor))
    }
}

// What the picture reads of a step. Whether it is done moves no seat, so the picture is told that apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    id: StepId,
    label: String,
    ord: String,
    born: Stamp,
    color: String,
    follows: Vec<StepId>,
}

impl Step {
    pub fn new(
        id: StepId,
        label: &str,
        ord: &str,
        born: Stamp,
        color: &str,
        follows: Vec<StepId>,
    ) -> Step {
        Step {
            id,
            label: label.to_owned(),
            ord: ord.to_owned(),
            born,
            color: color.to_owned(),
            follows,
        }
    }

    pub fn id(&self) -> &StepId {
        &self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn color(&self) -> &str {
        &self.color
    }

    pub fn follows(&self) -> &[StepId] {
        &self.follows
    }

    pub(crate) fn sibling_order(&self, other: &Step) -> Ordering {
        utf16_order(&self.ord, &other.ord)
            .then_with(|| self.born.order(&other.born))
            .then_with(|| self.id.order(&other.id))
    }
}

// A step's place in its roadmap's list. No public function takes one, so none is ever read against another roadmap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Place(usize);

impl Place {
    pub fn index(self) -> usize {
        self.0
    }
}

// One value for each step of a roadmap, in the steps' order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PerStep<T>(Vec<T>);

impl<T> PerStep<T> {
    pub(crate) fn new(values: Vec<T>) -> PerStep<T> {
        PerStep(values)
    }

    pub(crate) fn values(&self) -> &[T] {
        &self.0
    }

    pub(crate) fn places(&self) -> impl DoubleEndedIterator<Item = Place> + use<T> {
        (0..self.0.len()).map(Place)
    }

    pub(crate) fn at(&self, place: Place) -> &T {
        match self.0.get(place.0) {
            Some(value) => value,
            None => unreachable!("a column holds a value for each step of its roadmap"),
        }
    }

    pub(crate) fn at_mut(&mut self, place: Place) -> &mut T {
        match self.0.get_mut(place.0) {
            Some(value) => value,
            None => unreachable!("a column holds a value for each step of its roadmap"),
        }
    }
}
