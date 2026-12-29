use crate::steps::{PerStep, Place, Step};

// The one tree the picture is seated along: each step hangs from one of the steps it follows, and a root from none.
#[derive(Clone, Debug)]
pub(crate) struct Trunk {
    order: Vec<Place>,
    centre: Option<Place>,
    limbs: PerStep<Limb>,
}

// A step as the trunk holds it. Leaves and steps count all that hangs from it, itself included.
#[derive(Clone, Debug)]
struct Limb {
    parent: Option<Place>,
    children: Vec<Place>,
    depth: usize,
    branch: Place,
    leaves: usize,
    steps: usize,
}

impl Trunk {
    pub(crate) fn new(
        steps: &PerStep<Step>,
        follows: &PerStep<Vec<Place>>,
        order: Vec<Place>,
    ) -> Trunk {
        let mut roots = steps.places().filter(|step| follows.at(*step).is_empty());
        let centre = match (roots.next(), roots.next()) {
            (Some(root), None) => Some(root),
            (Some(_), Some(_)) | (None, _) => None,
        };

        let limbs = steps.places().map(|step| Limb {
            parent: None,
            children: Vec::new(),
            depth: 0,
            branch: step,
            leaves: 1,
            steps: 1,
        });
        let mut trunk = Trunk {
            order,
            centre,
            limbs: PerStep::new(limbs.collect()),
        };

        for step in trunk.order.clone() {
            trunk.hang(step, follows.at(step), steps);
        }
        for step in steps.places() {
            let children = &mut trunk.limbs.at_mut(step).children;
            order::sort_by(children, |a, b| steps.at(*a).sibling_order(steps.at(*b)));
        }
        for step in trunk.order.clone().into_iter().rev() {
            trunk.count(step);
        }

        trunk
    }

    // Of the steps it follows that share its color, or of all where none does: the least deep, then the least id.
    fn hang(&mut self, step: Place, followed: &[Place], steps: &PerStep<Step>) {
        let color = steps.at(step).color();
        let shares_color = |followed: &&Place| steps.at(**followed).color() == color;
        let nearest = |a: &&Place, b: &&Place| {
            self.depth(**a)
                .cmp(&self.depth(**b))
                .then_with(|| steps.at(**a).id().order(steps.at(**b).id()))
        };
        let same_color = followed.iter().filter(shares_color).min_by(nearest);
        let Some(parent) = same_color.or_else(|| followed.iter().min_by(nearest)).copied() else {
            return;
        };

        let heads_branch = Some(parent) == self.centre || steps.at(parent).color() != color;
        let depth = self.depth(parent) + 1;
        let branch = if heads_branch {
            step
        } else {
            self.branch(parent)
        };

        self.limbs.at_mut(parent).children.push(step);
        let limb = self.limbs.at_mut(step);
        limb.parent = Some(parent);
        limb.depth = depth;
        limb.branch = branch;
    }

    fn count(&mut self, step: Place) {
        let children = self.children(step);
        if children.is_empty() {
            return;
        }

        let leaves = children.iter().map(|child| self.leaves(*child)).sum();
        let steps = children.iter().map(|child| self.steps(*child)).sum::<usize>() + 1;

        let limb = self.limbs.at_mut(step);
        limb.leaves = leaves;
        limb.steps = steps;
    }

    // Every step after all it follows, so a parent always comes before its children.
    pub(crate) fn order(&self) -> &[Place] {
        &self.order
    }

    // The one step that follows nothing, where there is exactly one.
    pub(crate) fn centre(&self) -> Option<Place> {
        self.centre
    }

    pub(crate) fn parent(&self, step: Place) -> Option<Place> {
        self.limbs.at(step).parent
    }

    pub(crate) fn children(&self, step: Place) -> &[Place] {
        &self.limbs.at(step).children
    }

    pub(crate) fn depth(&self, step: Place) -> usize {
        self.limbs.at(step).depth
    }

    pub(crate) fn branch(&self, step: Place) -> Place {
        self.limbs.at(step).branch
    }

    pub(crate) fn leaves(&self, step: Place) -> usize {
        self.limbs.at(step).leaves
    }

    pub(crate) fn steps(&self, step: Place) -> usize {
        self.limbs.at(step).steps
    }

    // The step and all that hangs from it, each after its own children and siblings in their order.
    pub(crate) fn post_order(&self, step: Place) -> Vec<Place> {
        let mut order = Vec::with_capacity(self.steps(step));
        let mut stack = vec![step];
        while let Some(next) = stack.pop() {
            order.push(next);
            stack.extend(self.children(next));
        }
        order.reverse();

        order
    }

    pub(crate) fn roots(&self) -> impl Iterator<Item = Place> + '_ {
        self.limbs.places().filter(|step| self.parent(*step).is_none())
    }
}
