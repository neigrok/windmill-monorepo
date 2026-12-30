use std::collections::BTreeMap;

use product_roadmap::account::Account;
use product_roadmap::ids::TreeId;
use sync_replica::model::replica_meta::Binding;

use crate::drawn::DrawnRecord;

// What the roadmaps and what stands in them were called when the phone last read them. A deleted one leaves nothing behind, and what could not be written to it is named by this.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KnownNames {
    // Whose they are.
    binding: Option<Binding>,
    roadmaps: BTreeMap<TreeId, String>,
    records: BTreeMap<(TreeId, &'static str, String), String>,
}

impl KnownNames {
    pub fn new(binding: Option<Binding>, account: &Account) -> KnownNames {
        let titles = account.roadmaps().into_iter().filter_map(|roadmap| {
            let title = account.title(roadmap.tree())?;
            Some((roadmap.tree(), title.to_owned()))
        });
        let records = account.roadmaps().into_iter().flat_map(|roadmap| {
            let tree = roadmap.tree();
            let steps = roadmap.steps().iter().map(move |step| {
                let name = (tree, DrawnRecord::STEP, step.id().as_str().to_owned());
                (name, step.label().to_owned())
            });
            let kinds = roadmap.kinds().iter().map(move |kind| {
                let name = (tree, DrawnRecord::KIND, kind.id().as_str().to_owned());
                (name, kind.label().to_owned())
            });
            steps.chain(kinds)
        });

        KnownNames {
            binding,
            roadmaps: titles.collect(),
            records: records.collect(),
        }
    }

    // With those of a later reading, which go before. Nothing of another account's stays.
    pub fn followed_by(self, later: KnownNames) -> KnownNames {
        if self.binding != later.binding {
            return later;
        }

        let mut known = self;
        known.roadmaps.extend(later.roadmaps);
        known.records.extend(later.records);
        known
    }

    pub fn roadmap(&self, tree: TreeId) -> Option<&str> {
        self.roadmaps.get(&tree).map(String::as_str)
    }

    // None of a record that had none.
    pub fn record(&self, tree: TreeId, type_name: &'static str, id: &str) -> Option<&str> {
        let name = self.records.get(&(tree, type_name, id.to_owned()));

        name.map(|name| name.trim()).filter(|name| !name.is_empty())
    }
}
