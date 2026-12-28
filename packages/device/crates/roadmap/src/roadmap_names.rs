use std::collections::BTreeSet;

use product_roadmap::account::Account;

// The titles that more than one of the person's roadmaps goes by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoadmapNames {
    shared: BTreeSet<String>,
}

impl RoadmapNames {
    // Of every roadmap that stands, whether it has a title of its own or that of the step it was made under.
    pub fn new(account: &Account) -> RoadmapNames {
        let mut seen = BTreeSet::new();
        let titles = account.trees().into_iter().filter_map(|tree| account.title(tree.id()));
        let shared = titles.filter(|title| !seen.insert(*title)).map(str::to_owned);

        RoadmapNames {
            shared: shared.collect(),
        }
    }

    pub fn is_shared(&self, title: &str) -> bool {
        self.shared.contains(title)
    }
}
