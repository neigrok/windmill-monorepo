use domain::blocks::{Block, BlockEntry, BlockPage};
use serde::Serialize;

// One page of the caller's blocks, newest first, and the count of them all: whose the roadmaps are is told nowhere.
#[derive(Serialize)]
pub struct BlocksOut {
    blocks: Vec<BlockOut>,
    count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockOut {
    tree_id: String,
    blocked_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
}

// Whether the caller pressed block on this very roadmap.
#[derive(Serialize)]
pub struct TreeBlockOut {
    blocked: bool,
}

impl From<BlockPage> for BlocksOut {
    fn from(page: BlockPage) -> Self {
        Self {
            blocks: page.entries().into_iter().map(BlockOut::from).collect(),
            count: page.count(),
        }
    }
}

impl From<BlockEntry<'_>> for BlockOut {
    fn from(entry: BlockEntry<'_>) -> Self {
        let block = entry.block();

        Self {
            tree_id: block.tree().text(),
            blocked_at: block.at().millis(),
            title: entry.title().map(str::to_owned),
        }
    }
}

impl From<Option<&Block>> for TreeBlockOut {
    fn from(pressed: Option<&Block>) -> Self {
        Self {
            blocked: pressed.is_some(),
        }
    }
}
