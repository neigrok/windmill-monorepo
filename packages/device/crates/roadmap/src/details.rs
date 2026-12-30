use std::cmp::Reverse;

use product_roadmap::account::Account;
use product_roadmap::errors::Capacity;
use product_roadmap::ids::TreeId;
use product_roadmap::reads::guides::{Guide, GuideSource, Guides};
use product_roadmap::reads::legend::Legend;
use product_roadmap::records::{Hue, Meta};

use crate::open::LegendRow;

// A guide that a roadmap above this one has, which holds here too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuideAbove {
    title: String,
    text: String,
}

impl GuideAbove {
    pub fn new(guide: Guide<'_>) -> GuideAbove {
        GuideAbove {
            title: guide.title().to_owned(),
            text: guide.text().to_owned(),
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

// What a roadmap says of itself beside its steps: its guide, and its kinds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadmapDetails {
    is_owned_by_step: bool,
    guide: String,
    guides_above: Vec<GuideAbove>,
    kinds: Vec<LegendRow>,
    next_hue: Option<Hue>,
}

impl RoadmapDetails {
    // None of a roadmap that was not read.
    pub fn new(account: &Account, tree: TreeId) -> Option<RoadmapDetails> {
        let roadmap = account.roadmap(tree)?;
        let guides = Guides::new(account, tree);
        let above = guides.farthest_first().iter().enumerate();
        let above = above.filter(|(_, guide)| guide.source() != GuideSource::Roadmap(tree));
        let mut above: Vec<(usize, &Guide<'_>)> = above.collect();
        order::sort_by_key(&mut above, |&(place, _)| Reverse(place));

        let legend = Legend::new(roadmap);
        let kinds = legend.shown().into_iter();
        let kinds = kinds.map(|entry| LegendRow::new(entry, legend.owner(entry.hue())));
        let after = roadmap.present_kinds().len() + 1;
        let takes_kind = roadmap.refuse_growth(Capacity::Kinds, after).is_ok();

        Some(RoadmapDetails {
            is_owned_by_step: account.tree(tree)?.parent().is_some(),
            guide: roadmap.meta().map_or("", Meta::guide).to_owned(),
            guides_above: above.into_iter().map(|(_, &guide)| GuideAbove::new(guide)).collect(),
            kinds: kinds.collect(),
            next_hue: legend.free_hue().filter(|_| takes_kind),
        })
    }

    // Such a roadmap is named as its step is, and goes with it.
    pub fn is_owned_by_step(&self) -> bool {
        self.is_owned_by_step
    }

    pub fn guide(&self) -> &str {
        &self.guide
    }

    // The nearest first.
    pub fn guides_above(&self) -> &[GuideAbove] {
        &self.guides_above
    }

    // In the legend's order, and after them the hues that steps wear and no kind has claimed.
    pub fn kinds(&self) -> &[LegendRow] {
        &self.kinds
    }

    // What one more kind would wear, or none where there is no room for it.
    pub fn next_hue(&self) -> Option<Hue> {
        self.next_hue
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::ids::{AccountId, FracKey, KindId, StepId};
    use product_roadmap::records::{Branch, Kind, Parent, Step, Tree};
    use product_roadmap::roadmap::Roadmap;
    use product_roadmap::time::RecordStamp;

    use super::*;

    fn tree(id: usize) -> TreeId {
        TreeId::new(&format!("t_000000000000000{id}")).unwrap()
    }

    fn details(account_of: Vec<Roadmap>) -> Vec<RoadmapDetails> {
        let step = StepId::new("Big task").unwrap();
        let trees = (0..account_of.len()).map(|id| {
            let parent = id.checked_sub(1).map(|above| Parent::new(tree(above), step.clone()));
            Tree::new(tree(id), parent)
        });
        let trees: Vec<Tree> = trees.collect();
        let ids: Vec<TreeId> = trees.iter().map(Tree::id).collect();
        let account = Account::new(AccountId::new("John Doe"), trees, account_of).unwrap();

        ids.into_iter().map(|id| RoadmapDetails::new(&account, id).unwrap()).collect()
    }

    fn guided(id: usize, title: &str, guide: &str, owns: Option<usize>) -> Roadmap {
        let branch = owns.map(|owned| Branch::new(tree(owned), RecordStamp::Unstamped));
        let step = Step::new(StepId::new("Big task").unwrap(), RecordStamp::Unstamped)
            .with_label(format!("Step of {title}"))
            .with_ord(FracKey::new("a0"))
            .with_branch(branch);
        let meta = Meta::new(title.to_owned()).with_guide(guide.to_owned());

        Roadmap::new(
            tree(id),
            Some(meta),
            vec![step],
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .unwrap()
    }

    #[test]
    fn the_guides_above_a_roadmap_are_told_the_nearest_first_and_its_own_apart() {
        let details = details(vec![
            guided(0, "Original roadmap", "The farthest.", Some(1)),
            guided(1, "Second roadmap", "The nearest.", Some(2)),
            guided(2, "Third roadmap", "Its own.", None),
        ]);

        let [first, _, third] = &details[..] else {
            panic!("three roadmaps have details");
        };
        assert!(!first.is_owned_by_step());
        assert_eq!(first.guides_above(), []);
        assert!(third.is_owned_by_step());
        assert_eq!(third.guide(), "Its own.");
        let above = third.guides_above().iter().map(|guide| (guide.title(), guide.text()));
        assert_eq!(
            above.collect::<Vec<_>>(),
            [
                ("Step of Original roadmap", "The nearest."),
                ("Original roadmap", "The farthest."),
            ]
        );
    }

    #[test]
    fn a_kind_goes_while_no_step_wears_it_and_a_full_roadmap_offers_no_other() {
        let kinds = |hues: &[Hue]| {
            let kinds = hues.iter().enumerate().map(|(place, &hue)| {
                let id = KindId::new(&format!("kind-{place}")).unwrap();
                Kind::new(id, RecordStamp::Unstamped)
                    .with_hue(hue)
                    .with_ord(FracKey::new(&format!("a{place}")))
            });
            let step = Step::new(StepId::new("Big task").unwrap(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_color(Hue::Olive);
            let made = Roadmap::new(
                tree(0),
                None,
                vec![step],
                vec![],
                kinds.collect(),
                vec![],
                vec![],
            );
            details(vec![made.unwrap()]).remove(0)
        };

        let some = kinds(&[Hue::Sky, Hue::Olive]);
        let shown = some.kinds().iter().map(|kind| (kind.hue(), kind.is_removable()));
        assert_eq!(
            shown.collect::<Vec<_>>(),
            [(Hue::Sky, true), (Hue::Olive, false)]
        );
        assert_eq!(some.next_hue(), Some(Hue::Terracotta));

        let twice = [
            Hue::Sky,
            Hue::Sky,
            Hue::Olive,
            Hue::Gold,
            Hue::Plum,
            Hue::Brick,
        ];
        assert_eq!(kinds(&twice).next_hue(), None);
        let bare = kinds(&[Hue::Sky]);
        assert!(!bare.kinds()[1].is_removable());
    }
}
