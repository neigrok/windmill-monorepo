use std::collections::VecDeque;

use device_kit::draft::Draft;
use product_roadmap::ids::TreeId;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::errors::FrameFault;

use crate::drawn::RoadmapScope;
use crate::errors::Unreadable;

// What this phone notes of a roadmap it made, or has not finished writing. The store takes one scope's records at a time, and only so many: what an act leaves is kept here with its first part, so an app that dies between them loses none.
#[derive(Debug)]
pub struct MadeNote {
    tree: TreeId,
    is_made_here: bool,
    left: VecDeque<(RoadmapScope, Draft)>,
}

impl MadeNote {
    // The kind of row the registry declares it under.
    pub const KIND: &'static str = "made";
    const STEPS: &'static str = "steps";
    const OVERLAY: &'static str = "overlay";

    pub fn key(tree: TreeId) -> String {
        format!("{}:{}", MadeNote::KIND, tree.text())
    }

    pub fn new(tree: TreeId) -> MadeNote {
        MadeNote {
            tree,
            is_made_here: false,
            left: VecDeque::new(),
        }
    }

    pub fn made_here(self) -> MadeNote {
        MadeNote {
            is_made_here: true,
            ..self
        }
    }

    // A row that says nothing says that the roadmap was made here.
    pub fn from_row(key: &str, row: &Json) -> Result<MadeNote, Unreadable> {
        let broken = |field| Unreadable::Field {
            type_name: MadeNote::KIND,
            field,
        };
        let tree = key.strip_prefix(MadeNote::KIND).and_then(|key| key.strip_prefix(':'));
        let tree = tree.and_then(|tree| TreeId::new(tree).ok()).ok_or(broken("key"))?;

        let left = row.get("left").and_then(Json::as_array).unwrap_or_default().iter();
        let left = left.map(|part| {
            let scope = match part.get("scope").and_then(Json::as_str) {
                Some(MadeNote::STEPS) => RoadmapScope::Tree(tree),
                Some(MadeNote::OVERLAY) => RoadmapScope::Overlay(tree),
                Some(_) | None => return None,
            };
            Some((scope, Draft::from_row(part)?))
        });
        Ok(MadeNote {
            tree,
            is_made_here: row.get("made").and_then(Json::as_bool).unwrap_or(true),
            left: left.collect::<Option<_>>().ok_or(broken("left"))?,
        })
    }

    pub fn with_left(mut self, parts: Vec<(RoadmapScope, Draft)>) -> MadeNote {
        self.left.extend(parts);
        self
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn is_made_here(&self) -> bool {
        self.is_made_here
    }

    pub fn is_finished(&self) -> bool {
        self.left.is_empty()
    }

    // Takes out what is to be written next.
    pub fn next_part(&mut self) -> Option<(RoadmapScope, Draft)> {
        self.left.pop_front()
    }

    // None where there is nothing to note.
    pub fn into_row(self) -> Result<Option<Json>, FrameFault> {
        if self.left.is_empty() {
            return Ok(self.is_made_here.then(|| ObjectBuilder::new().object()));
        }

        let mut left = Vec::new();
        for (scope, draft) in self.left {
            let scope = match scope {
                RoadmapScope::Tree(_) => MadeNote::STEPS,
                RoadmapScope::Overlay(_) => MadeNote::OVERLAY,
                RoadmapScope::Account => {
                    return Err(FrameFault::shape("later", "of the roadmap that is noted"));
                }
            };
            let part = draft.into_row()?;
            let part = part.as_object().into_iter().flat_map(|part| part.members());
            let part = part.fold(ObjectBuilder::new(), |kept, (name, value)| {
                kept.json(name, value.clone())
            });
            left.push(part.str("scope", scope).object());
        }
        let row = ObjectBuilder::new().bool("made", self.is_made_here);
        Ok(Some(row.json("left", Json::Array(left.into())).object()))
    }
}
