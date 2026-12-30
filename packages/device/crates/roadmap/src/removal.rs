use std::collections::BTreeSet;

use device_coach::picture::PictureRow;
use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::branches::Branches;
use product_roadmap::coach::CoachMessage;
use product_roadmap::ids::{ProposalId, ThreadId, TreeId};
use product_roadmap::records::Tree;
use sync_core::id::RecordId;
use sync_replica::views::view::ViewKind;

use crate::coach::proposals::replaced_words::ReplacedWords;
use crate::coach::records::chat_drafts::{Chat, ChatDrafts};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::picture::MessagePictures;
use crate::drawn::DrawnRecord;
use crate::errors::ReadingError;
use crate::landing::LandingNote;
use crate::made_note::MadeNote;
use crate::reading::RoadmapReading;
use crate::step::draft::StepDrafts;

// What goes with some roadmaps and every subtree under them, beside the roadmaps themselves: the phone's own rows, and what Coach keeps about any of them.
#[derive(Default)]
pub struct RoadmapRemoval {
    trees: Vec<TreeId>,
    threads: BTreeSet<ThreadId>,
    proposals: BTreeSet<ProposalId>,
    rows: BTreeSet<Box<str>>,
}

impl RoadmapRemoval {
    pub fn new(roots: &[TreeId], listed: &[Tree]) -> RoadmapRemoval {
        let branches = Branches::new(listed.iter().collect());
        let ended = roots.iter().flat_map(|&root| [root].into_iter().chain(branches.under(root)));
        let trees: Vec<TreeId> = ended.collect();

        let rows = trees.iter().flat_map(|&tree| {
            [
                LandingNote::key(tree),
                MadeNote::key(tree),
                StepDrafts::key(tree),
                Chat::new(Some(tree), None).row_key(),
            ]
        });
        RoadmapRemoval {
            rows: rows.map(Into::into).collect(),
            trees,
            ..RoadmapRemoval::default()
        }
    }

    // The roadmaps that go, those under the ones named among them.
    pub fn trees(&self) -> &[TreeId] {
        &self.trees
    }

    // What was typed to Coach about them holds pictures.
    pub fn with_typed(mut self, typed: &[ChatDrafts]) -> RoadmapRemoval {
        let pictures = typed.iter().flat_map(ChatDrafts::pictures);

        self.rows.extend(pictures.map(|picture| PictureRow::key(&picture).into()));
        self
    }

    // The messages of a conversation follow it on the server, and their pictures are on this phone alone. A proposal goes with its roadmap, whichever conversation made it.
    pub fn with_talks(
        mut self,
        threads: Vec<ThreadId>,
        messages: &[CoachMessage],
        proposals: Vec<ProposalId>,
    ) -> RoadmapRemoval {
        let pictures = MessagePictures::new(&messages.iter().collect::<Vec<_>>()).kept_rows();
        let replaced = proposals.iter().map(ReplacedWords::key);

        self.rows.extend(pictures.into_iter().chain(replaced).map(Into::into));
        self.threads.extend(threads);
        self.proposals.extend(proposals);
        self
    }

    // Those of its rows that the phone holds, for no other is there to go.
    pub fn holding(self, held: &BTreeSet<Box<str>>) -> RoadmapRemoval {
        RoadmapRemoval {
            rows: self.rows.intersection(held).cloned().collect(),
            ..self
        }
    }

    // Beside what else the delete writes. The phone's own rows go at once, and the rest once it can be undone no more.
    pub fn written(&self, draft: Draft) -> Draft {
        let delete = |type_name, id: &str| RecordWrite::delete(type_name, RecordId::named(id));
        let threads = self.threads.iter();
        let threads = threads.map(|thread| delete(DrawnRecord::THREAD, thread.as_str()));
        let proposals = self.proposals.iter();
        let proposals = proposals.map(|proposal| delete(DrawnRecord::PROPOSAL, proposal.as_str()));

        let draft = threads.chain(proposals).fold(draft, Draft::with);
        self.rows.iter().fold(draft, |draft, row| draft.with_device_row(row, None))
    }

    // With the conversations and the proposals about them. A record this build cannot read is the server's to take.
    pub fn read_talks(
        self,
        reading: &mut RoadmapReading<'_, '_, '_>,
    ) -> Result<RoadmapRemoval, ReadingError> {
        let mut coach = CoachReading::new(reading);
        let mut threads = Vec::new();
        let mut proposals = Vec::new();
        for &tree in &self.trees {
            threads.extend(coach.threads_about(tree)?);
            proposals.extend(coach.proposal_ids_about(tree)?);
        }

        let mut messages = Vec::new();
        for thread in &threads {
            messages.extend(coach.messages(thread, ViewKind::Stored)?);
        }
        Ok(self.with_talks(threads, &messages, proposals))
    }

    // With what was typed about them, and no row but those that are there.
    pub fn read_rows(
        self,
        reading: &mut RoadmapReading<'_, '_, '_>,
    ) -> Result<RoadmapRemoval, ReadingError> {
        let mut typed = Vec::new();
        for &tree in &self.trees {
            typed.push(CoachReading::new(reading).drafts(&Chat::new(Some(tree), None))?);
        }

        let removal = self.with_typed(&typed);
        let held = reading.held_rows(removal.rows.clone())?;
        Ok(removal.holding(&held))
    }
}
