use std::cmp::Reverse;

use crate::account::Account;
use crate::ids::TreeId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guide<'a> {
    tree: TreeId,
    title: &'a str,
    text: &'a str,
    own: bool,
}

impl<'a> Guide<'a> {
    pub fn new(tree: TreeId, title: &'a str, text: &'a str, own: bool) -> Guide<'a> {
        Guide {
            tree,
            title,
            text,
            own,
        }
    }

    pub fn tree(self) -> TreeId {
        self.tree
    }

    pub fn title(self) -> &'a str {
        self.title
    }

    pub fn text(self) -> &'a str {
        self.text
    }

    pub fn own(self) -> bool {
        self.own
    }
}

pub struct Guides<'a> {
    nearest: Vec<Guide<'a>>,
}

impl<'a> Guides<'a> {
    pub const READ: usize = 8;

    pub fn new(account: &'a Account, tree: TreeId) -> Guides<'a> {
        let mut nearest: Vec<(usize, Guide<'a>)> = account
            .ways_back(tree)
            .into_iter()
            .filter_map(|(above, way)| {
                let meta = account.roadmap(above)?.meta()?;
                if meta.guide().is_empty() {
                    return None;
                }

                let title = account.title(above).unwrap_or("");
                let guide = Guide::new(above, title, meta.guide(), !meta.guide_inherited());
                Some((way.distance(), guide))
            })
            .collect();
        nearest.sort_by_key(|&(distance, guide)| (distance, guide.tree()));
        nearest.truncate(Self::READ);
        nearest.sort_by_key(|&(distance, guide)| (Reverse(distance), guide.tree()));

        Guides {
            nearest: nearest.into_iter().map(|(_, guide)| guide).collect(),
        }
    }

    pub fn nearest(&self) -> &[Guide<'a>] {
        &self.nearest
    }
}
