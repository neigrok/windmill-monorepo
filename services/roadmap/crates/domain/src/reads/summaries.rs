use std::cmp::Reverse;
use std::collections::BTreeMap;

use crate::account::{Account, Counts, Standing};
use crate::folders::{Folder, Folders};
use crate::ids::{FolderId, TreeId};
use crate::reads::graph::FollowGraph;
use crate::reads::legend::Legend;
use crate::records::Hue;
use crate::time::EpochMillis;

// When the store first and last wrote a roadmap's records, by its own clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeDates {
    created_at: EpochMillis,
    edited_at: EpochMillis,
}

impl TreeDates {
    pub fn new(created_at: EpochMillis, edited_at: EpochMillis) -> TreeDates {
        TreeDates {
            created_at,
            edited_at,
        }
    }

    // The later of the two edits, as a roadmap's records live in more than one scope.
    pub fn with_edit(self, edited_at: EpochMillis) -> TreeDates {
        TreeDates {
            edited_at: self.edited_at.max(edited_at),
            ..self
        }
    }

    pub fn created_at(self) -> EpochMillis {
        self.created_at
    }

    pub fn edited_at(self) -> EpochMillis {
        self.edited_at
    }
}

// One standing top-level roadmap of its owner's, as `list_trees` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeSummary {
    tree: TreeId,
    title: String,
    counts: Counts,
    dominant_kind: Option<Hue>,
    created_at: EpochMillis,
    updated_at: EpochMillis,
    folder: Option<Folder>,
}

impl TreeSummary {
    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    pub fn dominant_kind(&self) -> Option<Hue> {
        self.dominant_kind
    }

    pub fn created_at(&self) -> EpochMillis {
        self.created_at
    }

    pub fn updated_at(&self) -> EpochMillis {
        self.updated_at
    }

    pub fn folder(&self) -> Option<&Folder> {
        self.folder.as_ref()
    }
}

// The owner's top-level roadmaps, most recently written first, a mark set or cleared among the writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeSummaries {
    summaries: Vec<TreeSummary>,
    folders: Folders,
}

impl TreeSummaries {
    // Each tree is listed from its dates, which the store reads with its record, so no tree goes undated.
    pub fn new(account: &Account, dates: &BTreeMap<TreeId, TreeDates>) -> TreeSummaries {
        let mut summaries = Vec::new();
        for (&tree, &dates) in dates {
            let Standing::Stands { depth: 0, .. } = account.standing(tree) else {
                continue;
            };
            let Some(roadmap) = account.roadmap(tree) else {
                continue;
            };
            let Some(counts) = account.counts(tree) else {
                continue;
            };

            let completed = account.completed_steps(tree);
            let graph = FollowGraph::new(roadmap, &completed);

            summaries.push(TreeSummary {
                tree,
                title: account.title(tree).unwrap_or_default().to_owned(),
                counts,
                dominant_kind: Legend::new(roadmap).dominant_hue(&graph),
                created_at: dates.created_at(),
                updated_at: dates.edited_at(),
                folder: account.folder(tree).cloned(),
            });
        }
        summaries.sort_by_key(|summary| Reverse(summary.updated_at));

        TreeSummaries {
            summaries,
            folders: account.folders().clone(),
        }
    }

    pub fn summaries(&self) -> &[TreeSummary] {
        &self.summaries
    }

    // The roadmaps filed in a folder, its twins read as one; none where the owner holds no such folder.
    pub fn in_folder(&self, folder: FolderId) -> Option<Vec<&TreeSummary>> {
        let read_as = self.folders.read_as(folder)?.id();
        let filed = self
            .summaries
            .iter()
            .filter(|summary| summary.folder().is_some_and(|folder| folder.id() == read_as))
            .collect();

        Some(filed)
    }
}
