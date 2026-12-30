use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use crate::errors::AskError;
use crate::ids::{AccountId, TreeId};
use crate::reads::heading::Heading;
use crate::time::EpochMillis;
use crate::values::PageLimit;

// A roadmap's owner blocked by one of its readers, who named the roadmap they pressed it on and is never told whose it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    reader: AccountId,
    owner: AccountId,
    tree: TreeId,
    at: EpochMillis,
}

impl Block {
    pub fn new(reader: AccountId, owner: AccountId, tree: TreeId, at: EpochMillis) -> Block {
        Block {
            reader,
            owner,
            tree,
            at,
        }
    }

    pub fn reader(&self) -> &AccountId {
        &self.reader
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }
}

// Every block one reader holds, one for each owner.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blocks {
    by_owner: BTreeMap<AccountId, Block>,
}

impl Blocks {
    // Every read of the reader's loads them all, so they hold no more; presses that race may pass it by their number.
    pub const MOST: usize = 1_000;

    pub fn new(blocks: Vec<Block>) -> Blocks {
        Blocks {
            by_owner: blocks.into_iter().map(|block| (block.owner.clone(), block)).collect(),
        }
    }

    pub fn count(&self) -> usize {
        self.by_owner.len()
    }

    pub fn hides(&self, owner: &AccountId) -> bool {
        self.by_owner.contains_key(owner)
    }

    pub fn owners(&self) -> Vec<&AccountId> {
        self.by_owner.keys().collect()
    }

    // The block pressed on this very roadmap; one pressed on another of the same owner's is not told of here.
    pub fn pressed_on(&self, tree: TreeId) -> Option<&Block> {
        self.by_owner.values().find(|block| block.tree == tree)
    }

    pub fn page(self, asked: BlocksAsk) -> BlockPage {
        let count = self.count();

        let mut newest_first: Vec<Block> = self.by_owner.into_values().collect();
        newest_first.sort_by_key(|block| (Reverse(block.at), block.tree));
        let page = newest_first.into_iter().skip(asked.offset).take(asked.limit.count()).collect();

        BlockPage {
            page,
            count,
            headings: BTreeMap::new(),
        }
    }
}

// What a page of one's blocks asks: how many, past how many; an empty value asks nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlocksAsk {
    offset: usize,
    limit: PageLimit,
}

impl BlocksAsk {
    pub const DEFAULT: usize = 50;
    pub const MOST: usize = 100;

    pub fn new(offset: Option<&str>, limit: Option<&str>) -> Result<BlocksAsk, AskError> {
        let limit = PageLimit::new(limit, BlocksAsk::DEFAULT, BlocksAsk::MOST)?;
        let Some(asked) = offset.filter(|asked| !asked.is_empty()) else {
            return Ok(BlocksAsk { offset: 0, limit });
        };

        let offset = asked.parse().map_err(|_| AskError::Offset {
            got: asked.to_owned(),
        })?;

        Ok(BlocksAsk { offset, limit })
    }
}

// One page of a reader's blocks, newest first, with the count of them all and what its roadmaps are called.
pub struct BlockPage {
    page: Vec<Block>,
    count: usize,
    headings: BTreeMap<TreeId, Heading>,
}

impl BlockPage {
    pub fn trees(&self) -> BTreeSet<TreeId> {
        self.page.iter().map(Block::tree).collect()
    }

    pub fn with_headings(self, headings: Vec<Heading>) -> BlockPage {
        BlockPage {
            headings: headings.into_iter().map(|heading| (heading.tree(), heading)).collect(),
            ..self
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn entries(&self) -> Vec<BlockEntry<'_>> {
        self.page
            .iter()
            .map(|block| {
                let heading = self.headings.get(&block.tree);
                BlockEntry::new(block, heading.and_then(Heading::public_title))
            })
            .collect()
    }
}

// A block as its reader is shown it, its roadmap named while anybody may read that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockEntry<'a> {
    block: &'a Block,
    title: Option<&'a str>,
}

impl<'a> BlockEntry<'a> {
    pub fn new(block: &'a Block, title: Option<&'a str>) -> BlockEntry<'a> {
        BlockEntry { block, title }
    }

    pub fn block(self) -> &'a Block {
        self.block
    }

    pub fn title(self) -> Option<&'a str> {
        self.title
    }
}

#[cfg(test)]
mod tests {
    use crate::records::{Meta, Parent, Step, Tree, Visibility};
    use crate::time::RecordStamp;

    use super::*;

    fn id(number: u64) -> TreeId {
        TreeId::derived(number)
    }

    fn block(owner: &str, tree: u64, at: u64) -> Block {
        Block::new(
            AccountId::new("Jane Doe"),
            AccountId::new(owner),
            id(tree),
            EpochMillis::new(at),
        )
    }

    #[test]
    fn a_page_is_the_newest_blocks_past_its_offset_each_naming_a_roadmap_only_while_anybody_may_read_it()
     {
        let public = |title: &str| Meta::new(title.to_owned()).with_reach(Visibility::Public);
        let step = crate::ids::StepId::new("big-task").unwrap();
        let holder =
            Step::new(step.clone(), RecordStamp::Unstamped).with_label("Big task".to_owned());
        let under_a_step = Tree::new(id(3), Some(Parent::new(id(9), step)));
        let owner = || AccountId::new("John Doe");
        let headings = || {
            vec![
                Heading::new(owner(), Tree::new(id(1), None), public("Big plan")),
                Heading::new(
                    owner(),
                    Tree::new(id(2), None),
                    Meta::new("Secret plan".to_owned()),
                ),
                Heading::new(owner(), under_a_step.clone(), public("")).with_holder(holder.clone()),
            ]
        };
        let blocks = Blocks::new(vec![
            block("John Doe", 1, 1_000),
            block("Bob Roe", 2, 3_000),
            block("Ann Poe", 3, 2_000),
            block("Tim Low", 4, 4_000),
        ]);
        let told = |offset: Option<&str>, limit: Option<&str>| {
            let asked = BlocksAsk::new(offset, limit).unwrap();
            let page = blocks.clone().page(asked).with_headings(headings());
            let entries: Vec<(TreeId, Option<String>)> = page
                .entries()
                .into_iter()
                .map(|entry| (entry.block().tree(), entry.title().map(str::to_owned)))
                .collect();
            (entries, page.count())
        };

        let whole = told(None, None);
        let second = told(Some("1"), Some("2"));
        let past = told(Some("4"), None);

        let task = (id(3), Some("Big task".to_owned()));
        let plan = (id(1), Some("Big plan".to_owned()));
        assert_eq!(
            whole,
            (vec![(id(4), None), (id(2), None), task.clone(), plan], 4)
        );
        assert_eq!(second, (vec![(id(2), None), task], 4));
        assert_eq!(past, (vec![], 4));
    }

    #[test]
    fn a_page_asked_for_outside_its_range_is_refused_naming_what_it_takes() {
        let refused =
            [("-1", "50"), ("ten", "50"), ("0", "0"), ("0", "101")].map(|(offset, limit)| {
                BlocksAsk::new(Some(offset), Some(limit)).map_err(|error| error.to_string())
            });

        assert_eq!(
            refused,
            [
                Err("offset must be how many blocks to skip, 0 or more; got -1".to_owned()),
                Err("offset must be how many blocks to skip, 0 or more; got ten".to_owned()),
                Err("limit must be a number between 1 and 100; got 0".to_owned()),
                Err("limit must be a number between 1 and 100; got 101".to_owned()),
            ]
        );
    }
}
