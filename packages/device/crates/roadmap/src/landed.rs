use std::collections::BTreeSet;

use product_roadmap::ids::StepId;
use product_roadmap::reads::graph::{Bridged, FollowGraph};
use product_roadmap::records::{EdgeKey, Life, Step};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::EpochMillis;

use crate::landing::LandingNote;

// How a step of this phone's stands otherwise than its person left it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Meeting {
    // Steps it was linked from were deleted before the links came to the server, so it follows what stood before those.
    Follows {
        linked_from: Vec<StepId>,
        removed: Vec<String>,
        followed: Vec<String>,
        // When it was made, where this phone made it.
        made_at: Option<EpochMillis>,
    },
    // It was deleted elsewhere, and a change made here brought it back.
    CameBack,
}

// A step of this phone's that met what another device did, which its person is told once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landed {
    step: StepId,
    name: String,
    meeting: Meeting,
}

impl Landed {
    // What a note says of the roadmap as it stands, by those of its links that met a delete. What has no words for it stays untold: a step that follows nothing now, one it was linked from whose name nobody kept, and one that came back and whose name has yet to come.
    pub fn all(note: &LandingNote, roadmap: &Roadmap, met: &BTreeSet<EdgeKey>) -> Vec<Landed> {
        let graph = FollowGraph::new(roadmap, &[]);
        let bridged = graph.bridged(met);
        let follows =
            bridged.iter().filter_map(|bridged| Landed::following(note, roadmap, bridged));

        let revived = note.revived().iter().filter_map(|step| roadmap.step(step));
        let came_back = revived.filter(|step| step.present() && !step.label().is_empty());
        let came_back = came_back.map(|step| Landed {
            step: step.id().clone(),
            name: step.label().to_owned(),
            meeting: Meeting::CameBack,
        });

        follows.chain(came_back).collect()
    }

    fn following(note: &LandingNote, roadmap: &Roadmap, bridged: &Bridged<'_>) -> Option<Landed> {
        let step = bridged.step();
        let followed = bridged.followed().iter().map(|followed| followed.step().label().to_owned());
        let followed: Vec<String> = followed.collect();
        if followed.is_empty() {
            return None;
        }

        // A deleted step may be here still, and its name is newer than the one that was noted.
        let linked_from = bridged.linked_from().iter().copied();
        let removed = linked_from.clone().map(|from| {
            let held = roadmap.step(from).map(Step::label);
            held.or_else(|| note.name(from)).map(str::to_owned)
        });
        let removed: Option<Vec<String>> = removed.collect();
        Some(Landed {
            step: step.id().clone(),
            name: step.label().to_owned(),
            meeting: Meeting::Follows {
                linked_from: linked_from.cloned().collect(),
                removed: removed?,
                followed,
                made_at: note.has_made(step.id()).then(|| step.created_at()).flatten(),
            },
        })
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn meeting(&self) -> &Meeting {
        &self.meeting
    }
}
