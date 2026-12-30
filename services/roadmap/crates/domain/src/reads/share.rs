use crate::account::{Account, Counts};
use crate::ids::TreeId;
use crate::reads::heading::Heading;
use crate::reads::reader::Reader;
use crate::records::Meta;

// Where a shared roadmap came from: its owner's own, or a fork, its source named only while that is a public root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lineage {
    Original,
    Forked { source_title: Option<String> },
}

// What a roadmap's share page tells anyone with its link: its title, its steps, its forks and its lineage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedRoadmap {
    tree: TreeId,
    title: String,
    steps: usize,
    forks: usize,
    lineage: Lineage,
}

impl SharedRoadmap {
    // None where anyone with its link may not read it, or it does not stand: it is shared as one nobody holds.
    pub fn new(
        account: &Account,
        tree: TreeId,
        forks: usize,
        sources: &[Heading],
    ) -> Option<SharedRoadmap> {
        let roadmap = Reader::Anonymous.readable_roadmap(account, tree).ok()?;
        let title = account.title(tree)?.to_owned();
        let steps = account.counts(tree).map(Counts::total)?;

        let lineage = match roadmap.meta().and_then(Meta::forked_from) {
            None => Lineage::Original,
            Some(source) => {
                let named = sources.iter().find(|stored| stored.tree() == source);
                let source_title = named
                    .and_then(|named| named.source_title(&Reader::Anonymous))
                    .map(str::to_owned);
                Lineage::Forked { source_title }
            }
        };

        Some(SharedRoadmap {
            tree,
            title,
            steps,
            forks,
            lineage,
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn steps(&self) -> usize {
        self.steps
    }

    pub fn forks(&self) -> usize {
        self.forks
    }

    pub fn lineage(&self) -> &Lineage {
        &self.lineage
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, FracKey, StepId};
    use crate::records::{Parent, Step, Tree, Visibility};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;

    use super::*;

    fn id(number: u64) -> TreeId {
        TreeId::new(&format!("t_{number:016x}")).unwrap()
    }

    // A roadmap of the steps named, each present unless its name says gone.
    fn roadmap(tree: TreeId, meta: Meta, steps: &[&str]) -> Roadmap {
        let steps = steps
            .iter()
            .map(|label| {
                Step::new(StepId::new(label).unwrap(), RecordStamp::Unstamped)
                    .with_ord(FracKey::new(label))
                    .with_label((*label).to_owned())
                    .with_present(!label.starts_with("Gone"))
            })
            .collect();

        Roadmap::new(tree, Some(meta), steps, vec![], vec![], vec![], vec![]).unwrap()
    }

    fn public(title: &str) -> Meta {
        Meta::new(title.to_owned())
            .with_visibility(Visibility::Public)
            .with_reach(Visibility::Public)
    }

    #[test]
    fn a_roadmap_is_shared_with_its_title_present_steps_forks_and_a_source_named_while_it_is_a_public_root()
     {
        let original = public("Big plan");
        let fork_of_public = public("Copied plan").with_forked_from(Some(id(7)));
        let fork_of_private = public("Copied plan").with_forked_from(Some(id(8)));
        let fork_of_gone = public("Copied plan").with_forked_from(Some(id(9)));
        let subtree =
            public("").with_parent(Some(Parent::new(id(1), StepId::new("Alpha").unwrap())));
        let trees = vec![
            Tree::new(id(1), None),
            Tree::new(id(2), None),
            Tree::new(id(3), None),
            Tree::new(id(4), None),
            Tree::new(
                id(5),
                Some(Parent::new(id(1), StepId::new("Alpha").unwrap())),
            ),
        ];
        let roadmaps = vec![
            roadmap(id(1), original, &["Alpha", "Bravo", "Gone step"]),
            roadmap(id(2), fork_of_public, &["Alpha"]),
            roadmap(id(3), fork_of_private, &["Alpha"]),
            roadmap(id(4), fork_of_gone, &["Alpha"]),
            roadmap(id(5), subtree, &["Small task", "Tiny task"]),
        ];
        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();

        let jane = || AccountId::new("Jane Doe");
        let sources = vec![
            Heading::new(jane(), Tree::new(id(7), None), public("Source plan")),
            Heading::new(
                jane(),
                Tree::new(id(8), None),
                Meta::new("Secret plan".to_owned()),
            ),
        ];

        let shared: Vec<Option<(String, usize, usize, Lineage)>> =
            [(1, 2), (2, 0), (3, 0), (4, 0), (5, 0)]
                .map(|(tree, forks)| {
                    let shared = SharedRoadmap::new(&account, id(tree), forks, &sources)?;
                    Some((
                        shared.title().to_owned(),
                        shared.steps(),
                        shared.forks(),
                        shared.lineage().clone(),
                    ))
                })
                .into_iter()
                .collect();

        let forked = |source_title: Option<&str>| Lineage::Forked {
            source_title: source_title.map(str::to_owned),
        };
        assert_eq!(
            shared,
            [
                Some(("Big plan".to_owned(), 2, 2, Lineage::Original)),
                Some(("Copied plan".to_owned(), 1, 0, forked(Some("Source plan")))),
                Some(("Copied plan".to_owned(), 1, 0, forked(None))),
                Some(("Copied plan".to_owned(), 1, 0, forked(None))),
                Some(("Alpha".to_owned(), 2, 0, Lineage::Original)),
            ]
        );
    }

    #[test]
    fn a_roadmap_anyone_with_its_link_may_not_read_is_shared_as_one_nobody_holds() {
        let private = Meta::new("Secret plan".to_owned());
        let trees = vec![
            Tree::new(id(1), None),
            Tree::new(id(2), None).with_present(false),
            Tree::new(id(3), None),
        ];
        let roadmaps = vec![
            roadmap(id(1), private, &["Alpha"]),
            roadmap(id(2), public("Gone plan"), &["Alpha"]),
            roadmap(id(3), public("Big plan"), &["Alpha"]),
        ];
        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();

        let shared =
            [1, 2, 3, 4].map(|tree| SharedRoadmap::new(&account, id(tree), 0, &[]).is_some());

        assert_eq!(shared, [false, false, true, false]);
    }
}
