use product_gym::ids::MovementId;
use product_gym::movement::Loading;
use product_gym::plan::{PlanEntry, SetTarget, Targets};
use product_gym::proposal::{Diff, DiffLine, LineChange};
use product_gym::values::{HeldLoad, Name, RestSeconds, TargetReps};

use crate::catalogue::Catalogue;
use crate::errors::{Refused, TargetPlace};

// What stands on the two sides of a change: what is new had nothing before, and what is gone has nothing after.
#[derive(Clone, Debug, PartialEq)]
pub enum Sides<T> {
    Changed { from: T, to: T },
    Same(T),
    New(T),
    Gone(T),
}

impl<T: PartialEq> Sides<T> {
    // None where there is nothing on either.
    pub fn new(before: Option<T>, after: Option<T>) -> Option<Sides<T>> {
        match (before, after) {
            (Some(from), Some(to)) if from == to => Some(Sides::Same(to)),
            (Some(from), Some(to)) => Some(Sides::Changed { from, to }),
            (None, Some(after)) => Some(Sides::New(after)),
            (Some(before), None) => Some(Sides::Gone(before)),
            (None, None) => None,
        }
    }

    pub fn before(&self) -> Option<&T> {
        match self {
            Sides::Changed { from, .. } => Some(from),
            Sides::Same(value) | Sides::Gone(value) => Some(value),
            Sides::New(_) => None,
        }
    }

    pub fn after(&self) -> Option<&T> {
        match self {
            Sides::Changed { to, .. } => Some(to),
            Sides::Same(value) | Sides::New(value) => Some(value),
            Sides::Gone(_) => None,
        }
    }

    // Read another way and compared as they then read.
    pub fn map<R: PartialEq>(&self, read: fn(&T) -> R) -> Sides<R> {
        match self {
            Sides::Changed { from, to } => match (read(from), read(to)) {
                (from, to) if from == to => Sides::Same(to),
                (from, to) => Sides::Changed { from, to },
            },
            Sides::Same(value) => Sides::Same(read(value)),
            Sides::New(value) => Sides::New(read(value)),
            Sides::Gone(value) => Sides::Gone(read(value)),
        }
    }
}

// One line of a change as its card reads it. Reps that are none are as many as go, a load that is none is last time's, and a rest that is none is the phone's own.
#[derive(Clone, Debug, PartialEq)]
pub enum ChangedValue {
    Name(Sides<Name>),
    // Counted from none.
    Place(Sides<usize>),
    SetCount(Sides<usize>),
    Reps(Sides<Option<TargetReps>>),
    Load(Sides<Option<HeldLoad>>),
    // Where one side asks for nothing: no sets at all.
    Target(Sides<Vec<SetTarget>>),
    // Counted from none.
    Set {
        number: usize,
        target: Sides<SetTarget>,
    },
    Rest(Sides<Option<RestSeconds>>),
}

impl ChangedValue {
    // What differs in the targets of one movement. While every set of a side is alike they read as one, and set by set once they differ.
    pub fn targets(line: &DiffLine) -> Vec<ChangedValue> {
        let Some(targets) = Sides::new(line.before().cloned(), line.after().cloned()) else {
            return Vec::new();
        };
        let sets = targets.map(|targets| targets.sets().unwrap_or_default().to_vec());
        let sides: Vec<&[SetTarget]> =
            [sets.before(), sets.after()].into_iter().flatten().map(Vec::as_slice).collect();

        let mut values = if sides.iter().any(|sets| sets.is_empty()) {
            match sets {
                Sides::Same(_) => Vec::new(),
                Sides::Changed { .. } | Sides::New(_) | Sides::Gone(_) => {
                    vec![ChangedValue::Target(sets)]
                }
            }
        } else if sides.iter().all(|sets| sets.windows(2).all(|pair| pair.first() == pair.last())) {
            ChangedValue::alike(&sets)
        } else {
            ChangedValue::set_by_set(&sets)
        };

        let rest = targets.map(Targets::rest);
        if matches!(rest, Sides::Changed { .. }) {
            values.push(ChangedValue::Rest(rest));
        }
        values
    }

    fn alike(sets: &Sides<Vec<SetTarget>>) -> Vec<ChangedValue> {
        let load = sets.map(|sets| sets.first().and_then(SetTarget::load));
        let has_load = [load.before(), load.after()].into_iter().flatten().any(Option::is_some);

        let mut values = vec![
            ChangedValue::SetCount(sets.map(Vec::len)),
            ChangedValue::Reps(sets.map(|sets| sets.first().and_then(SetTarget::reps))),
        ];
        if has_load {
            values.push(ChangedValue::Load(load));
        }
        values
    }

    fn set_by_set(sets: &Sides<Vec<SetTarget>>) -> Vec<ChangedValue> {
        let side = |sets: Option<&Vec<SetTarget>>| sets.cloned().unwrap_or_default();
        let before = side(sets.before());
        let after = side(sets.after());

        let numbers = 0..before.len().max(after.len());
        let targets = numbers.filter_map(|number| {
            let target = Sides::new(before.get(number).copied(), after.get(number).copied())?;
            Some(ChangedValue::Set { number, target })
        });
        targets.collect()
    }
}

// What a change does, in the order its card lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChangeKind {
    Renamed,
    Moved,
    Retargeted,
    Removed,
    Added,
}

// One change of a proposal's: a new name, which is of no movement, or what becomes of one.
#[derive(Clone, Debug, PartialEq)]
pub struct ChangeBlock {
    kind: ChangeKind,
    movement: Option<MovementId>,
    values: Vec<ChangedValue>,
}

impl ChangeBlock {
    pub fn new(
        kind: ChangeKind,
        movement: Option<MovementId>,
        values: Vec<ChangedValue>,
    ) -> ChangeBlock {
        ChangeBlock {
            kind,
            movement,
            values,
        }
    }

    pub fn kind(&self) -> ChangeKind {
        self.kind
    }

    pub fn movement(&self) -> Option<&MovementId> {
        self.movement.as_ref()
    }

    pub fn values(&self) -> &[ChangedValue] {
        &self.values
    }
}

// A proposal's lines: each beside what stood there before.
pub struct ProposedLines<'p>(&'p Diff);

impl<'p> ProposedLines<'p> {
    pub fn new(changes: &'p Diff) -> ProposedLines<'p> {
        ProposedLines(changes)
    }

    // A line that asks for the sets it asked for before keeps its loads, whatever the bounds say of them today.
    pub fn refuse_loads(&self, catalogue: &Catalogue) -> Result<(), Refused> {
        let sets = |targets: Option<&Targets>| {
            targets.and_then(Targets::sets).unwrap_or_default().to_vec()
        };
        let lines = self.0.lines().iter().enumerate();
        let entered = lines.filter(|(_, line)| sets(line.before()) != sets(line.after()));
        let entered: Vec<(usize, &DiffLine)> = entered.collect();

        for (place, line) in &entered {
            let past = sets(line.after())
                .iter()
                .position(|set| set.load().is_some_and(HeldLoad::is_past_bound));
            if let Some(set) = past {
                return Err(Refused::LoadBound(TargetPlace { line: *place, set }));
            }
        }

        for (place, line) in entered {
            let loading = catalogue.find(line.movement()).map(|movement| movement.loading());
            if loading.is_none_or(Loading::takes_assistance) {
                continue;
            }
            let below = sets(line.after())
                .iter()
                .position(|set| set.load().is_some_and(|load| load.kg() < 0.0));
            if let Some(set) = below {
                return Err(Refused::LoadFloor(TargetPlace { line: place, set }));
            }
        }

        Ok(())
    }

    // As a card lists them, and how many movements stay as they were. Moves are told over the lines it would change, and once it was decided nobody has those.
    pub fn blocks(
        &self,
        base: Option<&[PlanEntry]>,
        names: Option<Sides<Name>>,
    ) -> (Vec<ChangeBlock>, usize) {
        let moves = base.map(|base| self.0.moves(base)).unwrap_or_default();
        let mut blocks = Vec::new();
        let mut unchanged = 0;

        if let Some(Sides::Changed { from, to }) = names
            && !from.reads_as(&to)
        {
            let values = vec![ChangedValue::Name(Sides::Changed { from, to })];
            blocks.push(ChangeBlock::new(ChangeKind::Renamed, None, values));
        }

        for (to, line) in self.0.lines().iter().enumerate() {
            let place = moves.get(&to).and_then(|from| Sides::new(Some(*from), Some(to)));
            let kind = match line.change() {
                LineChange::Kept if place.is_none() => {
                    unchanged += 1;
                    continue;
                }
                LineChange::Kept => ChangeKind::Moved,
                LineChange::Retargeted => ChangeKind::Retargeted,
                LineChange::Removed => ChangeKind::Removed,
                LineChange::Added => ChangeKind::Added,
            };

            let targets = match kind {
                ChangeKind::Moved => Vec::new(),
                ChangeKind::Renamed
                | ChangeKind::Retargeted
                | ChangeKind::Removed
                | ChangeKind::Added => ChangedValue::targets(line),
            };
            let values = place.map(ChangedValue::Place).into_iter().chain(targets);
            blocks.push(ChangeBlock::new(
                kind,
                Some(line.movement().clone()),
                values.collect(),
            ));
        }

        order::sort_by_key(&mut blocks, ChangeBlock::kind);
        (blocks, unchanged)
    }
}
