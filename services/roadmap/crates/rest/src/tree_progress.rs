use product_roadmap::reads::progress::{ShownProgress, SubtreeCounts};
use product_roadmap::records::Mark;
use serde::Serialize;

// A roadmap's marks and its loaded subtrees' counts, as the web's ProgressLattice and the iPhone's sharing read them.
#[derive(Serialize)]
pub struct ProgressOut {
    marks: Vec<MarkOut>,
    subtrees: Vec<SubtreeOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkOut {
    node: String,
    status: &'static str,
    at: String,
    marked_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    out_of_order: Option<bool>,
}

#[derive(Serialize)]
pub struct SubtreeOut {
    node: String,
    tree: String,
    done: usize,
    total: usize,
}

impl From<ShownProgress> for ProgressOut {
    fn from(shown: ShownProgress) -> Self {
        Self {
            marks: shown.marks().iter().map(MarkOut::from).collect(),
            subtrees: shown.subtrees().iter().map(SubtreeOut::from).collect(),
        }
    }
}

impl From<&Mark> for MarkOut {
    fn from(mark: &Mark) -> Self {
        Self {
            node: mark.step().as_str().to_owned(),
            status: mark.status().name(),
            at: mark.stamp().text(),
            marked_at: mark.recorded_at().map_or(0, |at| at.millis()),
            out_of_order: mark.out_of_order().then_some(true),
        }
    }
}

impl From<&SubtreeCounts> for SubtreeOut {
    fn from(subtree: &SubtreeCounts) -> Self {
        Self {
            node: subtree.step().as_str().to_owned(),
            tree: subtree.tree().text(),
            done: subtree.counts().done(),
            total: subtree.counts().total(),
        }
    }
}
