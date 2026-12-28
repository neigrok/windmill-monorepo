use std::collections::BTreeMap;

use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::errors::Capacity;
use product_roadmap::ids::{FracKey, KindId, StepId, TreeId};
use product_roadmap::records::{EdgeKey, Hue, Kind, Life, Mark, MarkStatus, Step};
use product_roadmap::roadmap::Roadmap;
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::acts::scope_parts::ScopeParts;
use crate::coach::proposals::fold::Recolor;
use crate::coach::standing_roadmap::StandingRoadmap;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::landing::LandingNote;

// The hues as a proposal's recolours of the roadmap's own kinds leave them, with what each writes. They are written before the rest, which is told apart from them.
struct Recolored<'r> {
    kinds: BTreeMap<&'r KindId, Hue>,
    steps: BTreeMap<&'r StepId, Hue>,
    writes: Vec<Vec<RecordWrite>>,
}

impl<'r> Recolored<'r> {
    // This writes each step that wears the hue, as `RecolorKind` does until the library takes `roadmap.recolourKind`.
    fn new(before: &'r Roadmap, recolors: &'r [Recolor]) -> Recolored<'r> {
        let mut recolored = Recolored {
            kinds: before.kinds().iter().map(|kind| (kind.id(), kind.hue())).collect(),
            steps: BTreeMap::new(),
            writes: Vec::new(),
        };
        if recolors.is_empty() {
            return recolored;
        }

        recolored.steps = before.steps().iter().map(|step| (step.id(), step.color())).collect();
        for recolor in recolors {
            let hue = Json::String(recolor.hue().name().into());
            let worn = recolored.kinds.insert(recolor.kind(), recolor.hue());
            let kind = RecordId::named(recolor.kind().as_str());
            let kind = RecordWrite::update(DrawnRecord::KIND, kind).with_value("hue", hue.clone());

            let mut writes = vec![kind];
            for (step, color) in &mut recolored.steps {
                if Some(*color) == worn {
                    *color = recolor.hue();
                    let step = RecordWrite::update(DrawnRecord::STEP, DrawnRecord::step_id(step));
                    writes.push(step.with_value("color", hue.clone()));
                }
            }
            recolored.writes.push(writes);
        }
        recolored
    }

    fn hue(&self, kind: &Kind) -> Hue {
        self.kinds.get(kind.id()).copied().unwrap_or(kind.hue())
    }

    fn color(&self, step: &Step) -> Hue {
        self.steps.get(step.id()).copied().unwrap_or(step.color())
    }
}

// What a proposal's changes come to: every record they leave otherwise than it stands, written once and only where it differs. Changes that take each other back leave nothing.
pub struct ReducedProposal {
    tree: TreeId,
    recolors: Vec<Vec<RecordWrite>>,
    records: Vec<RecordWrite>,
    // Each with whether it is there in the end.
    links: Vec<(EdgeKey, bool)>,
    removed: Vec<StepId>,
    marks: Vec<RecordWrite>,
    made: Vec<StepId>,
    names: Vec<(StepId, String)>,
}

impl ReducedProposal {
    pub fn new(before: &Roadmap, after: &Roadmap, recolors: &[Recolor]) -> ReducedProposal {
        let recolored = Recolored::new(before, recolors);

        let mut kinds: Vec<&Kind> = after.kinds().iter().collect();
        kinds.sort_by(|one, other| one.id().cmp(other.id()));
        let mut steps: Vec<&Step> = after.steps().iter().collect();
        steps.sort_by(|one, other| one.id().cmp(other.id()));

        let kinds = kinds.into_iter();
        let mut records: Vec<RecordWrite> = kinds
            .filter_map(|kind| ReducedProposal::kind(kind, before.kind(kind.id()), &recolored))
            .collect();
        let mut removed = Vec::new();
        let mut made = Vec::new();
        for step in steps {
            let held = before.step(step.id());
            if held.is_none() && step.present() {
                made.push(step.id().clone());
            }
            if !step.present() && held.is_none_or(Step::present) {
                removed.push(step.id().clone());
            }
            // One that goes is deleted as it stands.
            if step.present() || !held.is_some_and(Step::present) {
                records.extend(ReducedProposal::step(step, held, &recolored));
            }
        }

        let links = after.edges().iter().filter(|link| {
            let was_there = before.edge(link.from(), link.to()).is_some_and(Life::present);
            link.present() != was_there
        });
        let mut links: Vec<(EdgeKey, bool)> =
            links.map(|link| (link.key(), link.present())).collect();
        links.sort();

        let marks = after.marks().into_iter();
        let marks = marks.filter(|mark| match before.mark(mark.step()) {
            Some(held) => {
                held.status() != mark.status() || held.out_of_order() != mark.out_of_order()
            }
            None => mark.status() != MarkStatus::Unmarked || mark.out_of_order(),
        });
        let marks = marks.map(|mark: &Mark| {
            DrawnRecord::marking(mark.step(), mark.status(), mark.out_of_order())
        });

        let mut names: Vec<(StepId, String)> = Vec::new();
        for (link, _) in links.iter().filter(|(_, is_there)| *is_there) {
            let is_named = names.last().is_some_and(|(step, _)| step == link.from());
            let from = after.step(link.from()).filter(|_| !is_named);
            names.extend(from.map(|step| (step.id().clone(), step.label().to_owned())));
        }

        ReducedProposal {
            tree: after.tree(),
            recolors: recolored.writes,
            marks: marks.collect(),
            records,
            links,
            removed,
            made,
            names,
        }
    }

    // Whether all that is new has its place while what goes still has its own, for one is written before the other is let go of.
    pub fn fits(&self, before: &Roadmap, leaving: usize) -> bool {
        let is_new = |step: &&StepId| before.step(step).is_none();
        let steps = self.made.len() + self.removed.iter().filter(is_new).count();
        let links = self.links.iter().filter(|(_, is_there)| *is_there).count();

        let steps = before.present_steps() + leaving + steps;
        let links = before.present_edges() + links;
        before.refuse_growth(Capacity::Steps, steps).is_ok()
            && before.refuse_growth(Capacity::Edges, links).is_ok()
    }

    // None where it makes no step and no link, which is all that lands.
    pub fn noted(&self, landing: LandingNote) -> Option<LandingNote> {
        let links = self.links.iter().filter(|(_, is_there)| *is_there);
        let links: Vec<EdgeKey> = links.map(|(link, _)| link.clone()).collect();
        if self.made.is_empty() && links.is_empty() {
            return None;
        }

        Some(landing.with_made(self.made.clone(), links, self.names.clone()))
    }

    // In the order they are to be written: a kind's old hue is free before another takes it, a step stands before a link leads to it, and what goes is held for its Undo.
    pub fn into_parts(self) -> Result<Vec<(RoadmapScope, Draft)>, ActError> {
        let tree = RoadmapScope::Tree(self.tree);
        let begun = |scope| ScopeParts::new(scope, Draft::new(), 0);
        let one_by_one = |parts: ScopeParts, writes: Vec<RecordWrite>| {
            writes.into_iter().fold(parts, |parts, write| parts.with(vec![write], Vec::new()))
        };

        let mut parts = Vec::new();
        for writes in self.recolors {
            parts.extend(one_by_one(begun(tree), writes).into_parts());
        }

        let mut structure = one_by_one(begun(tree), self.records);
        for (link, is_there) in &self.links {
            let id = DrawnRecord::edge_id(link)?;
            structure = match is_there {
                true => structure.with(Vec::new(), vec![id]),
                false => structure.with(
                    vec![RecordWrite::put(DrawnRecord::EDGE, id, false)],
                    Vec::new(),
                ),
            };
        }
        parts.extend(structure.into_parts());

        let removed = self.removed.iter();
        let removed = removed
            .map(|step| RecordWrite::delete(DrawnRecord::STEP, DrawnRecord::step_id(step)))
            .collect();
        let removed = one_by_one(begun(tree), removed).into_parts().into_iter();
        parts.extend(removed.map(|(scope, draft)| (scope, draft.held())));

        parts.extend(one_by_one(begun(RoadmapScope::Overlay(self.tree)), self.marks).into_parts());
        parts.retain(|(_, draft)| !draft.is_empty());
        Ok(parts)
    }

    fn kind(kind: &Kind, held: Option<&Kind>, recolored: &Recolored<'_>) -> Option<RecordWrite> {
        let text = |text: &str| Json::String(text.into());
        let ord = |kind: &Kind| kind.ord().map(FracKey::as_str).unwrap_or_default().to_owned();
        let fields = [
            (
                "hue",
                text(kind.hue().name()),
                held.map(|held| recolored.hue(held) == kind.hue()),
            ),
            (
                "label",
                text(kind.label()),
                held.map(|held| held.label() == kind.label()),
            ),
            (
                "description",
                text(kind.description()),
                held.map(|held| held.description() == kind.description()),
            ),
            (
                "ord",
                text(&ord(kind)),
                held.map(|held| ord(held) == ord(kind)),
            ),
        ];

        let id = RecordId::named(kind.id().as_str());
        let write = match held {
            None => RecordWrite::create(DrawnRecord::KIND, id),
            Some(_) => RecordWrite::revive(DrawnRecord::KIND, id),
        };
        ReducedProposal::written(write, fields)
    }

    fn step(step: &Step, held: Option<&Step>, recolored: &Recolored<'_>) -> Option<RecordWrite> {
        let text = |text: &str| Json::String(text.into());
        let ord = |step: &Step| step.ord().map(FracKey::as_str).unwrap_or_default().to_owned();
        let fields = [
            (
                "label",
                text(step.label()),
                held.map(|held| held.label() == step.label()),
            ),
            (
                "icon",
                text(step.icon()),
                held.map(|held| held.icon() == step.icon()),
            ),
            (
                "color",
                text(step.color().name()),
                held.map(|held| recolored.color(held) == step.color()),
            ),
            (
                "description",
                text(step.description()),
                held.map(|held| held.description() == step.description()),
            ),
            (
                "links",
                StandingRoadmap::links(step),
                held.map(|held| held.links() == step.links()),
            ),
            (
                "ord",
                text(&ord(step)),
                held.map(|held| ord(held) == ord(step)),
            ),
        ];

        let id = DrawnRecord::step_id(step.id());
        let write = match held {
            None => RecordWrite::create(DrawnRecord::STEP, id),
            Some(held) if held.present() => RecordWrite::revive(DrawnRecord::STEP, id),
            // A step that is gone wears a kind's new hue too, and stays gone.
            Some(_) => RecordWrite::update(DrawnRecord::STEP, id),
        };
        ReducedProposal::written(write, fields)
    }

    // Every field of a new record, and of one that stands those alone that are not as they stand.
    fn written<const N: usize>(
        write: RecordWrite,
        fields: [(&str, Json, Option<bool>); N],
    ) -> Option<RecordWrite> {
        let differing = fields.into_iter().filter(|(_, _, stands)| *stands != Some(true));
        let mut differing = differing.peekable();
        differing.peek()?;

        Some(differing.fold(write, |write, (field, value, _)| {
            write.with_value(field, value)
        }))
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::time::RecordStamp;
    use sync_core::jcs::Canonical;

    use super::*;

    fn step(id: &str) -> Step {
        Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped)
            .with_label("Big task".to_owned())
    }

    fn roadmap(steps: Vec<Step>) -> Roadmap {
        let none = (vec![], vec![], vec![], vec![]);

        Roadmap::new(
            TreeId::derived(1),
            None,
            steps,
            none.0,
            none.1,
            none.2,
            none.3,
        )
        .unwrap()
    }

    #[test]
    fn a_step_that_is_gone_takes_a_hue_and_stays_gone() {
        let gone = step("first").with_present(false);
        let before = roadmap(vec![gone.clone()]);
        let after = roadmap(vec![gone.with_color(Hue::Sky)]);

        let parts = ReducedProposal::new(&before, &after, &[]).into_parts().unwrap();

        let rows = parts.into_iter().map(|(_, draft)| draft.into_row().unwrap());
        let rows: Vec<String> = rows.map(|row| Canonical::new(&row).as_str().to_owned()).collect();
        assert_eq!(
            rows,
            [
                r#"{"changes":[{"f":{"color":"sky"},"id":"first","op":"update","t":"node"}],"retire":[]}"#
            ]
        );
    }

    #[test]
    fn what_is_new_needs_a_place_beside_what_goes() {
        let full = (1..Roadmap::MAX_STEPS).map(|place| step(&format!("step{place}")));
        let before = roadmap(full.clone().collect());
        let after = roadmap(full.chain([step("last")]).collect());

        let reduced = ReducedProposal::new(&before, &after, &[]);

        assert_eq!(
            [0, 1].map(|leaving| reduced.fits(&before, leaving)),
            [true, false]
        );
    }
}
