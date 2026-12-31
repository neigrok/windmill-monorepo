use std::collections::BTreeSet;
use std::sync::Arc;

use device_account::phone_file::PhoneFile;
use device_graph::layout::engine::LayoutName;
use device_graph::picture::Picture;
use device_kit::acts::{Acted, Held};
use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::watch::{Observed, Watch};
use device_roadmap::activity::ActivityDay;
use device_roadmap::acts::act::RoadmapAct;
use device_roadmap::acts::change_folder::ChangeFolder;
use device_roadmap::acts::clear_landing::ClearLanding;
use device_roadmap::acts::create_folder::CreateFolder;
use device_roadmap::acts::create_roadmap::CreateRoadmap;
use device_roadmap::acts::create_step::CreateStep;
use device_roadmap::acts::delete_folder::DeleteFolder;
use device_roadmap::acts::delete_roadmap::DeleteRoadmap;
use device_roadmap::acts::delete_steps::DeleteSteps;
use device_roadmap::acts::discard_set_aside::DiscardSetAside;
use device_roadmap::acts::file_roadmap::FileRoadmap;
use device_roadmap::acts::import_steps::ImportSteps;
use device_roadmap::acts::keep_draft::KeepDraft;
use device_roadmap::acts::mark_step::{MarkStep, StepMark};
use device_roadmap::acts::mint_id::{MintRoadmapId, MintStepId};
use device_roadmap::acts::move_step::MoveStep;
use device_roadmap::acts::recolor_steps::RecolorSteps;
use device_roadmap::acts::rename_roadmap::RenameRoadmap;
use device_roadmap::acts::set_visibility::SetVisibility;
use device_roadmap::acts::settle_folders::SettleFolders;
use device_roadmap::acts::write_folder_guide::WriteFolderGuide;
use device_roadmap::coach::proposals::readings::OpenProposal;
use device_roadmap::coach::proposals::review_graph::ReviewGraph;
use device_roadmap::errors::{Refusal, Unreadable, WordsError};
use device_roadmap::graph::{RoadmapGraph, Unseated};
use device_roadmap::landing::LandingNote;
use device_roadmap::list::RoadmapList;
use device_roadmap::losses::{FolderLosses, RoadmapLosses, StepLosses};
use device_roadmap::open::{Asked, OpenRoadmap};
use device_roadmap::openable::OpenableRoadmaps;
use device_roadmap::owners_progress::OwnersProgress;
use device_roadmap::read_plan::{PastedSteps, ReadPlan};
use device_roadmap::roadmaps::Roadmaps;
use device_roadmap::step::draft::Typed;
use device_roadmap::step::new_step::NewStep;
use device_roadmap::step::page::StepPage;
use device_roadmap::words::StepWords;
use product_roadmap::addresses::{AppOrigin, RoadmapAddress};
use product_roadmap::errors::TextError;
use product_roadmap::folders::SentFolderName;
use product_roadmap::ids::{FolderId, StepId, TreeId};
use product_roadmap::records::{Hue, Visibility};
use product_roadmap::values::{GuideText, TreeTitle};
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::function::WritePlan;

use crate::device::Device;
use crate::door::{Opened, Performs, Product, Synced};
use crate::report::{CallName, Cause, Report};
use crate::turn::{Answer, End, Lane, Turn};

impl Opened for Roadmaps {
    const OPENING: CallName = CallName::new("roadmap.open");
    const SETTING_ASIDE: CallName = CallName::new("roadmap.set_aside");
    const FILES: &'static str = "roadmap";

    fn open(place: &DataPlace, presence: Presence) -> Result<Roadmaps, StoreError> {
        Roadmaps::new(place, presence)
    }
}

impl Product for Roadmaps {
    type Unreadable = Unreadable;

    const LANE: Lane = Lane::Roadmap;
    const UNREADABLE: &'static str = "roadmap.unreadable";

    fn has_forgotten(&self) -> bool {
        self.store().has_forgotten()
    }
}

impl Synced for Roadmaps {
    const SYNCING: CallName = CallName::new("roadmap.sync");

    fn store(&self) -> &ProductStore {
        self.store()
    }
}

impl<A: RoadmapAct> Performs<A> for Roadmaps
where
    A::Made: Clone,
{
    type Made = A::Made;
    type Refused = Refusal;

    fn perform(
        &self,
        plan: WritePlan,
        act: A,
    ) -> Result<Acted<Refusal, Unreadable, A::Made>, StoreError> {
        self.act(plan, act)
    }
}

// A step as a person left its form.
#[derive(Clone, Debug)]
pub struct TypedStep {
    step: NewStep,
    name: String,
    description: String,
}

impl TypedStep {
    pub fn new(step: NewStep, name: String, description: String) -> TypedStep {
        TypedStep {
            step,
            name,
            description,
        }
    }

    fn creation(self, tree: TreeId) -> Result<CreateStep, Refusal> {
        let refused = |error| Refusal::Step { place: 0, error };
        let name = self.name.trim();
        if name.is_empty() {
            return Err(refused(WordsError::Label(TextError::Blank)));
        }

        let step = self.step;
        let links = step.links().to_vec();
        let words =
            StepWords::default().with_color(step.hue()).with_label(name).map_err(refused)?;
        let words = words.with_description(&self.description).map_err(refused)?;
        let words = words.with_links(links).map_err(refused)?;
        Ok(CreateStep::new(tree, words, step.requires().to_vec())
            .with_followers(step.opens().to_vec())
            .opening(step.roadmap())
            .with_id(step.id().clone()))
    }

    pub(crate) fn keeping(self, tree: TreeId) -> KeepDraft {
        let draft = self.step.draft(&self.name, &self.description);

        KeepDraft::new(tree, self.step.id().clone(), draft)
    }
}

// Each act is done on the roadmaps it was asked from, and goes to nobody else's. What an act leaves to write is written before a next reading, which so finds all of it.
impl Device {
    // The person's roadmaps, or none where they could not be read.
    pub fn roadmaps(&self) -> (Option<Observed<Held<RoadmapList>>>, Turn) {
        let finished = self.finish_roadmaps();
        let call = CallName::new("roadmap.list");
        let (list, turn) = self.roadmap.read(call, |roadmaps| {
            let list = roadmaps.list(&self.app_version)?.ok();
            let shown = list.as_ref().map(|list| list.answer().shown());
            let is_met = shown.is_some_and(|list| roadmaps.first_met_unexpected(list));
            Ok(list.map(|list| (list, is_met)))
        });
        let Some((list, is_met)) = list else {
            return (None, finished.followed_by(turn));
        };

        let turn = match is_met {
            true => turn.with_report(Report::new(call, Cause::word("roadmap.unexpected_refusal"))),
            false => turn,
        };
        (Some(list), finished.followed_by(turn))
    }

    // The one of them that is shown before a person chooses. Where the phone cannot say which was open last, it is the last changed.
    pub fn first_roadmap(&self, list: &Held<RoadmapList>) -> (Option<TreeId>, Turn) {
        let (kept, turn) =
            self.phone.ask(CallName::new("phone.last_roadmap"), PhoneFile::last_roadmap);
        let last_open = kept.flatten().and_then(|id| TreeId::new(&id).ok());

        (list.shown().first(last_open), turn)
    }

    pub fn keep_last_roadmap(&self, tree: TreeId) -> Turn {
        let call = CallName::new("phone.keep_last_roadmap");
        self.phone.ask(call, |phone| phone.keep_last_roadmap(&tree.text())).1
    }

    // Those that were left on their Graph, where each opens again. Where the phone cannot say, all of them open on their Board.
    pub fn roadmaps_on_graph(&self) -> (Vec<TreeId>, Turn) {
        let call = CallName::new("phone.roadmaps_on_graph");
        let (kept, turn) = self.phone.ask(call, PhoneFile::roadmaps_on_graph);
        let trees = kept.unwrap_or_default().iter().filter_map(|id| TreeId::new(id).ok()).collect();

        (trees, turn)
    }

    pub fn keep_roadmap_on_graph(&self, tree: TreeId, is_on_graph: bool) -> Turn {
        let call = CallName::new("phone.keep_roadmap_on_graph");
        let id = tree.text();
        self.phone.ask(call, |phone| phone.keep_roadmap_on_graph(&id, is_on_graph)).1
    }

    pub fn open_roadmap(&self, tree: TreeId) -> (Option<Observed<Asked>>, Turn) {
        let finished = self.finish_roadmaps();
        let (asked, turn) = self.roadmap.read(CallName::new("roadmap.board"), |roadmaps| {
            Ok(roadmaps.open(tree, &self.app_version)?.ok())
        });

        (asked, finished.followed_by(turn))
    }

    // Whether what was read of the roadmaps may be another by now. Where the store does not answer, it may.
    pub fn is_roadmap_outdated(&self, watch: &Watch) -> (bool, Turn) {
        let call = CallName::new("roadmap.is_outdated");
        let (is_outdated, turn) =
            self.roadmap.ask(call, |roadmaps| Ok(roadmaps.store().outdates(watch)));

        (is_outdated.unwrap_or(true), turn)
    }

    // The Graph of an open roadmap, or none where its steps cannot be seated. That is told, and so is a layout that had to be fallen back from, once for each seating.
    pub fn roadmap_graph(
        &self,
        open: &Held<OpenRoadmap>,
        earlier: Option<&RoadmapGraph>,
    ) -> (Option<RoadmapGraph>, Turn) {
        let call = CallName::new("roadmap.graph");
        let graph = match self.seated(call, || open.shown().graph(earlier)) {
            Ok(graph) => graph,
            Err(turn) => return (None, turn),
        };

        let keeps_seats =
            earlier.is_some_and(|earlier| graph.picture().is_seated_as(earlier.picture()));
        let turn = if keeps_seats {
            Turn::default()
        } else {
            Device::told_layout(call, graph.picture())
        };
        (Some(graph), turn)
    }

    // The Graph of what a proposal would do, or has done. None where its roadmap is not here, or where the steps cannot be seated.
    pub fn roadmap_review_graph(&self, open: &Held<OpenProposal>) -> (Option<ReviewGraph>, Turn) {
        let steps = open.shown().steps();
        if steps.is_empty() {
            return (None, Turn::default());
        }

        let call = CallName::new("roadmap.review_graph");
        match self.seated(call, || ReviewGraph::new(steps)) {
            Ok(graph) => {
                let turn = Device::told_layout(call, graph.picture());
                (Some(graph), turn)
            }
            Err(turn) => (None, turn),
        }
    }

    fn seated<G>(
        &self,
        call: CallName,
        seat: impl FnOnce() -> Result<G, Unseated>,
    ) -> Result<G, Turn> {
        let failed = |word| Turn::default().with_report(Report::new(call, Cause::word(word)));

        match self.entry.run(call, seat) {
            Ok(Ok(graph)) => Ok(graph),
            Ok(Err(Unseated::Circle)) => Err(failed("graph.circle")),
            Ok(Err(Unseated::Unfit)) => Err(failed("graph.unfit")),
            Err(report) => Err(Turn::default().with_report(report)),
        }
    }

    fn told_layout(call: CallName, picture: &Picture) -> Turn {
        match picture.layout() {
            LayoutName::Bubble => Turn::default(),
            LayoutName::Radial => {
                Turn::default().with_report(Report::new(call, Cause::word("graph.fallback")))
            }
        }
    }

    // What goes with some steps, to be told before their delete is asked.
    pub fn step_losses(
        &self,
        open: &Held<OpenRoadmap>,
        steps: Vec<StepId>,
    ) -> (Option<StepLosses>, Turn) {
        let tree = open.shown().tree();

        self.roadmap.read(CallName::new("roadmap.step_losses"), |roadmaps| {
            Ok(roadmaps.step_losses(tree, steps)?.into_parts().0.ok())
        })
    }

    // A step that is still to be made, as its page will show it. A roadmap that went meanwhile stays in sight as it was opened.
    pub fn new_step_page(
        &self,
        open: &Held<OpenRoadmap>,
        step: &NewStep,
    ) -> (Option<StepPage>, Turn) {
        let tree = open.shown().tree();

        self.roadmap.read(CallName::new("roadmap.new_step_page"), |roadmaps| {
            let asked = roadmaps.open_with(tree, step.roadmap(), &self.app_version)?;
            Ok(asked.into_parts().0.ok().map(|asked| match asked {
                Asked::Open(read) => read.shown().new_page(step),
                Asked::Missing | Asked::OnItsWay(_) => open.shown().new_page(step),
            }))
        })
    }

    // The roadmaps that a step of this one may open, and why it may not open the others.
    pub fn openable_roadmaps(&self, open: &Held<OpenRoadmap>) -> (Option<OpenableRoadmaps>, Turn) {
        let tree = open.shown().tree();

        self.roadmap.read(CallName::new("roadmap.openable"), |roadmaps| {
            Ok(roadmaps.openable(tree)?.into_parts().0.ok())
        })
    }

    // The roadmap that a pasted address leads to, and the step of it where it names one. None of any other page.
    pub fn roadmap_address(text: &str) -> Option<RoadmapAddress> {
        RoadmapAddress::new(text.trim(), &AppOrigin::new(Device::APP_ORIGIN))
    }

    // A roadmap that somebody else shows is asked for from now on, until whoever opened it lets go of it.
    pub fn follow_roadmap(&self, tree: TreeId) -> Turn {
        let followed = self.roadmap.ask(CallName::new("roadmap.follow"), |roadmaps| {
            roadmaps.follow(tree)
        });

        followed.1.with_more(Lane::Roadmap)
    }

    pub fn let_go_of_roadmap(&self, tree: TreeId) -> Turn {
        let let_go = self.roadmap.ask(CallName::new("roadmap.let_go"), |roadmaps| {
            roadmaps.let_go_of(tree)
        });

        let_go.1.with_more(Lane::Roadmap)
    }

    // As its readers see it, with how far its owner is once the service has said so.
    pub fn shared_roadmap(
        &self,
        tree: TreeId,
        progress: Option<Arc<OwnersProgress>>,
    ) -> (Option<Observed<Asked>>, Turn) {
        self.roadmap.read(CallName::new("roadmap.shared"), |roadmaps| {
            Ok(roadmaps.shared(tree, progress, &self.app_version)?.ok())
        })
    }

    // What happened in a roadmap, or to one step of it, by the calendar of the zone the phone is in. None where nobody can say what day it is.
    pub fn roadmap_activity(
        &self,
        open: &Held<OpenRoadmap>,
        step: Option<&StepId>,
        zone: &str,
    ) -> (Option<Vec<ActivityDay>>, Turn) {
        let (today, turn) = self.today(zone);
        let Some(today) = today else {
            return (None, turn);
        };

        let activity = open.shown().activity(step);
        self.in_zone(CallName::new("roadmap.activity"), zone, |zone| {
            activity.days(today, &zone)
        })
    }

    // What goes with a roadmap beside its own steps.
    pub fn roadmap_losses(&self, tree: TreeId) -> (Option<RoadmapLosses>, Turn) {
        self.roadmap.read(CallName::new("roadmap.losses"), |roadmaps| {
            Ok(roadmaps.roadmap_losses(vec![tree])?.into_parts().0.ok())
        })
    }

    // What goes with a folder, as the person saw it. None of one that was not listed.
    pub fn folder_losses(
        &self,
        list: &Held<RoadmapList>,
        folder: FolderId,
    ) -> (Option<FolderLosses>, Turn) {
        self.roadmap.read(CallName::new("roadmap.folder_losses"), |roadmaps| {
            let mut listed = list.shown().folders().iter();
            let Some(listed) = listed.find(|listed| listed.id() == folder) else {
                return Ok(None);
            };

            let losses = roadmaps.roadmap_losses(listed.roadmaps().to_vec())?.into_parts().0;
            Ok(losses.ok().map(|losses| FolderLosses::new(listed, losses)))
        })
    }

    // Ids for what a person begins to make. An act that is asked for once more under one finds it taken, and makes nothing twice.
    pub fn mint_roadmap_id(&self, list: &Held<RoadmapList>) -> Answer<Refusal, TreeId> {
        self.roadmap.act(
            CallName::new("roadmap.mint_roadmap_id"),
            self.roadmap_plan(list),
            || Ok(MintRoadmapId),
        )
    }

    pub fn mint_step_id(&self, open: &Held<OpenRoadmap>) -> Answer<Refusal, StepId> {
        self.roadmap.act(
            CallName::new("roadmap.mint_step_id"),
            self.roadmap_plan(open),
            || Ok(MintStepId::new(open.shown().tree())),
        )
    }

    // Of a plan that was read, or under a name alone, in a folder or in none.
    pub fn create_roadmap(
        &self,
        list: &Held<RoadmapList>,
        id: TreeId,
        plan: &ReadPlan,
        typed_name: &str,
        folder: Option<FolderId>,
    ) -> Answer<Refusal, TreeId> {
        self.roadmap.act(
            CallName::new("roadmap.create"),
            self.roadmap_plan(list),
            || {
                let planting = plan.planting(typed_name);
                let planting = planting.ok_or(Refusal::Title(TextError::Blank))?;
                Ok(CreateRoadmap::new(planting).with_id(id).in_folder(folder))
            },
        )
    }

    pub fn delete_roadmap(&self, list: &Held<RoadmapList>, tree: TreeId) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.delete"),
            self.roadmap_plan(list),
            || Ok(DeleteRoadmap::new(tree)),
        )
    }

    // With the roadmap that is to stand in it, where the folder is made for one.
    pub fn create_folder(
        &self,
        list: &Held<RoadmapList>,
        typed_name: &str,
        roadmap: Option<TreeId>,
    ) -> Answer<Refusal, FolderId> {
        self.roadmap.act(
            CallName::new("roadmap.create_folder"),
            self.roadmap_plan(list),
            || {
                let name = SentFolderName::new(typed_name).map_err(Refusal::FolderName)?;
                Ok(CreateFolder::new(name, GuideText::default(), roadmap))
            },
        )
    }

    pub fn rename_folder(
        &self,
        list: &Held<RoadmapList>,
        folder: FolderId,
        typed_name: &str,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.rename_folder"),
            self.roadmap_plan(list),
            || {
                let name = SentFolderName::new(typed_name).map_err(Refusal::FolderName)?;
                Ok(ChangeFolder::new(folder, Some(name), None))
            },
        )
    }

    pub fn write_folder_guide(
        &self,
        list: &Held<RoadmapList>,
        folder: FolderId,
        typed: Typed,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.write_folder_guide"),
            self.roadmap_plan(list),
            || Ok(WriteFolderGuide::new(folder, typed)),
        )
    }

    // Into a folder, or out of every one, as the person saw it: in the list, or as the roadmap that is open.
    pub fn file_roadmap<T>(
        &self,
        seen: &Held<T>,
        tree: TreeId,
        folder: Option<FolderId>,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.file"),
            self.roadmap_plan(seen),
            || Ok(FileRoadmap::new(tree, folder)),
        )
    }

    // With those of its roadmaps that the person was asked about. One that came since stays, and is in no folder.
    pub fn delete_folder(
        &self,
        list: &Held<RoadmapList>,
        folder: FolderId,
        roadmaps: BTreeSet<TreeId>,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.delete_folder"),
            self.roadmap_plan(list),
            || Ok(DeleteFolder::new(folder, roadmaps)),
        )
    }

    // Makes one of the folders that two phones made under one name, and writes nothing where there are none.
    pub fn settle_folders(&self, list: &Held<RoadmapList>) -> Answer<Refusal> {
        let settle = || {
            let call = CallName::new("roadmap.settle_folders");
            self.roadmap.act(call, self.roadmap_plan(list), || Ok(SettleFolders))
        };
        let filed = settle();

        let settled = match filed.end() {
            End::Done(true) => {
                let ended = settle();
                let turn = filed.turn().clone().followed_by(ended.turn().clone());
                Answer::new(ended.end().clone(), turn)
            }
            End::Done(false) | End::Refused(_) | End::NotWritten | End::NotKnown => filed,
        };
        settled.without_made()
    }

    pub fn rename_roadmap(&self, open: &Held<OpenRoadmap>, typed_name: &str) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.rename"),
            self.roadmap_plan(open),
            || {
                let title = TreeTitle::new(typed_name.trim()).map_err(Refusal::Title)?;
                if title.is_blank() {
                    return Err(Refusal::Title(TextError::Blank));
                }

                Ok(RenameRoadmap::new(open.shown().tree(), title))
            },
        )
    }

    // Whether everybody who has its link can see it, or its owner alone.
    pub fn set_visibility(
        &self,
        open: &Held<OpenRoadmap>,
        visibility: Visibility,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.set_visibility"),
            self.roadmap_plan(open),
            || Ok(SetVisibility::new(open.shown().tree(), visibility)),
        )
    }

    pub fn create_step(
        &self,
        open: &Held<OpenRoadmap>,
        typed: TypedStep,
    ) -> Answer<Refusal, StepId> {
        self.roadmap.act(
            CallName::new("roadmap.create_step"),
            self.roadmap_plan(open),
            || typed.creation(open.shown().tree()),
        )
    }

    // The steps pasted, as they were read into this roadmap.
    pub fn paste_steps(
        &self,
        open: &Held<OpenRoadmap>,
        pasted: &PastedSteps,
    ) -> Answer<Refusal, Vec<StepId>> {
        self.roadmap.act(
            CallName::new("roadmap.paste_steps"),
            self.roadmap_plan(open),
            || Ok(ImportSteps::new(pasted.tree(), pasted.graft().clone())),
        )
    }

    pub fn mark_step(
        &self,
        open: &Held<OpenRoadmap>,
        step: StepId,
        mark: StepMark,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.mark_step"),
            self.roadmap_plan(open),
            || Ok(MarkStep::new(open.shown().tree(), step, mark)),
        )
    }

    // Below another of the steps drawn beside it, or above them all.
    pub fn move_step(
        &self,
        open: &Held<OpenRoadmap>,
        step: StepId,
        below: Option<StepId>,
        siblings: Vec<StepId>,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.move_step"),
            self.roadmap_plan(open),
            || Ok(MoveStep::new(open.shown().tree(), step, below, siblings)),
        )
    }

    pub fn recolor_steps(
        &self,
        open: &Held<OpenRoadmap>,
        steps: Vec<StepId>,
        hue: Hue,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.recolor_steps"),
            self.roadmap_plan(open),
            || Ok(RecolorSteps::new(open.shown().tree(), steps, hue)),
        )
    }

    pub fn delete_steps(&self, open: &Held<OpenRoadmap>, steps: Vec<StepId>) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.delete_steps"),
            self.roadmap_plan(open),
            || Ok(DeleteSteps::new(open.shown().tree(), steps)),
        )
    }

    // Somebody was told what became of a step of theirs, so it is told no more: that it follows others, by its links from steps that are gone, or that it came back, where there are none.
    pub fn clear_landed(
        &self,
        open: &Held<OpenRoadmap>,
        step: StepId,
        linked_from: Vec<StepId>,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.clear_landed"),
            self.roadmap_plan(open),
            || {
                Ok(ClearLanding::new(
                    open.shown().tree(),
                    LandingNote::told(step, linked_from),
                ))
            },
        )
    }

    // Lets go of the changes named among those the list shows, and of nothing that came to them since.
    pub fn discard_set_aside(
        &self,
        list: &Held<RoadmapList>,
        changes: &[String],
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.discard_set_aside"),
            self.roadmap_plan(list),
            || {
                Ok(DiscardSetAside::new(
                    list.shown().set_aside().sources(changes),
                ))
            },
        )
    }

    pub(crate) fn finish_roadmaps(&self) -> Turn {
        let finished = self.roadmap.finish(CallName::new("roadmap.finish"), |roadmaps| {
            roadmaps.finish(&self.clock.now())
        });

        finished.followed_by(self.roadmap.follow_up())
    }

    pub(crate) fn roadmap_plan<T>(&self, held: &Held<T>) -> WritePlan {
        WritePlan::new(held.binding().cloned(), self.clock.now())
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_roadmap::activity::MomentKind;
    use device_roadmap::board::BoardQuery;
    use device_roadmap::step::draft::{DraftLine, LineTarget, Saving, StepDraft, Typed};
    use product_roadmap::reads::graph::StepState;

    use super::*;
    use crate::device::DeviceStart;
    use crate::turn::End;

    struct Phone {
        root: PathBuf,
        device: Device,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_roadmap_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();

            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", tables);
            let device = Device::new(&DataPlace::new(&root, &root), &start);
            Phone { root, device }
        }

        fn list(&self) -> Held<RoadmapList> {
            let (list, turn) = self.device.roadmaps();
            assert_eq!(turn.reports(), []);
            list.unwrap().into_parts().0
        }

        fn open(&self, tree: TreeId) -> Box<Held<OpenRoadmap>> {
            let (asked, turn) = self.device.open_roadmap(tree);
            assert_eq!(turn.reports(), []);
            match asked.unwrap().into_parts().0 {
                Asked::Open(open) => open,
                Asked::Missing | Asked::OnItsWay(_) => panic!("{} is not open", tree.text()),
            }
        }

        fn plant(&self, name: &str, text: &str) -> TreeId {
            let plan = ReadPlan::new(text);
            let list = self.list();
            let id = made(self.device.mint_roadmap_id(&list));
            made(self.device.create_roadmap(&list, id, &plan, name, None))
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn made<M: Clone>(answer: Answer<Refusal, M>) -> M {
        match answer.end() {
            End::Done(made) => made.clone(),
            End::Refused(_) | End::NotWritten | End::NotKnown => panic!("nothing was made"),
        }
    }

    fn labels(open: &OpenRoadmap, state: StepState) -> Vec<String> {
        let board = open.board(&BoardQuery::default());
        let rows = board.column(state).window(0, 10).iter();
        rows.map(|row| row.label().to_owned()).collect()
    }

    fn written() -> Answer<Refusal> {
        Answer::new(End::Done(()), Turn::written(Lane::Roadmap))
    }

    fn refused<M>(refusal: Refusal) -> Answer<Refusal, M> {
        Answer::new(End::Refused(refusal), Turn::default())
    }

    #[test]
    fn a_name_alone_makes_a_roadmap_of_one_step_that_has_it() {
        let phone = Phone::new("named");
        let id = made(phone.device.mint_roadmap_id(&phone.list()));
        let blank = phone.device.create_roadmap(&phone.list(), id, &ReadPlan::new(""), "  ", None);
        assert_eq!(blank, refused(Refusal::Title(TextError::Blank)));

        let tree = phone.plant("  Original roadmap ", "");

        let open = phone.open(tree);
        assert_eq!(open.shown().title(), "Original roadmap");
        assert_eq!(
            labels(open.shown(), StepState::Available),
            ["Original roadmap"]
        );
        assert_eq!(open.shown().kinds().len(), 6);
    }

    #[test]
    fn a_roadmap_is_renamed_worked_on_and_deleted() {
        let phone = Phone::new("worked");
        let tree = phone.plant("", "# Original roadmap\n\n- Big task\n- Small task\n");
        let open = phone.open(tree);
        let board = open.shown().board(&BoardQuery::default());
        let first = board.column(StepState::Available).window(0, 1)[0].step().clone();

        let blank = phone.device.rename_roadmap(&open, " ");
        assert_eq!(blank, refused(Refusal::Title(TextError::Blank)));
        assert_eq!(phone.device.rename_roadmap(&open, " Renamed "), written());

        let id = made(phone.device.mint_step_id(&open));
        let step = |name: &str| {
            let step = NewStep::new(id.clone()).with_requires(vec![first.clone()]);
            TypedStep::new(step, name.to_owned(), "Its words".to_owned())
        };
        let nameless = phone.device.create_step(&open, step(" "));
        let error = WordsError::Label(TextError::Blank);
        assert_eq!(nameless, refused(Refusal::Step { place: 0, error }));
        assert_eq!(
            made(phone.device.create_step(&open, step(" New task "))),
            id
        );
        let again = phone.device.create_step(&open, step("Another task"));
        assert_eq!(again, refused(Refusal::Taken(id.clone())));

        let complete = StepMark::Complete {
            out_of_order: false,
        };
        let marked = phone.device.mark_step(&open, first.clone(), complete);
        assert_eq!(marked, written());
        let steps = vec![first.clone(), id.clone()];
        let recolored = phone.device.recolor_steps(&open, steps, Hue::Plum);
        assert_eq!(recolored, written());
        assert_eq!(
            phone.device.delete_steps(&open, vec![first.clone()]),
            refused(Refusal::KeepsStart)
        );

        let (losses, turn) = phone.device.step_losses(&open, vec![first]);
        assert_eq!(turn.reports(), []);
        assert!(losses.unwrap().keeps_start());

        let after = phone.open(tree);
        assert_eq!(after.shown().title(), "Renamed");
        assert_eq!(
            labels(after.shown(), StepState::Complete),
            ["Original roadmap"]
        );
        let mut available = labels(after.shown(), StepState::Available);
        available.sort();
        assert_eq!(available, ["Big task", "New task", "Small task"]);
        assert_eq!(after.shown().row(&id).map(|row| row.hue()), Some(Hue::Plum));

        let link = |step: Option<&StepId>| {
            let open = phone.open(tree);
            open.shown().link(step, &AppOrigin::new(Device::APP_ORIGIN))
        };
        assert_eq!(link(None), None);
        assert_eq!(
            phone.device.set_visibility(&after, Visibility::Public),
            written()
        );
        let address = format!("https://windmill.works/t/{}", tree.text());
        assert_eq!(link(None), Some(address.clone()));
        assert_eq!(
            link(Some(&id)),
            Some(format!("{address}#?step={}", id.as_str()))
        );

        let again =
            phone.device.create_roadmap(&phone.list(), tree, &ReadPlan::new(""), "Another", None);
        assert_eq!(again, refused(Refusal::TakenRoadmap(tree)));
        assert_eq!(phone.device.delete_roadmap(&phone.list(), tree), written());
        let deleted =
            phone.device.create_roadmap(&phone.list(), tree, &ReadPlan::new(""), "Another", None);
        assert_eq!(deleted, refused(Refusal::TakenRoadmap(tree)));
        let gone = phone.device.open_roadmap(tree).0.unwrap();
        assert!(matches!(gone.answer(), Asked::Missing));
        assert!(phone.list().shown().listings().is_empty());
    }

    #[test]
    fn a_roadmap_and_a_step_tell_what_happened_to_them_by_a_zone_that_is_known() {
        let phone = Phone::new("activity");
        let tree = phone.plant(
            "",
            "# Original roadmap\n\n- Big task\n- Small task\n- Last task\n",
        );
        let open = phone.open(tree);
        let mut rows = open.shown().rows().iter();
        let first = rows.find(|row| row.label() == "Original roadmap").unwrap().step().clone();
        let complete = StepMark::Complete {
            out_of_order: false,
        };
        assert_eq!(
            phone.device.mark_step(&open, first.clone(), complete),
            written()
        );
        let open = phone.open(tree);

        // Which of the steps of one paste is told first goes by their ids, and those are random.
        let told = |step: Option<&StepId>| -> Vec<Vec<(MomentKind, String)>> {
            let (days, turn) = phone.device.roadmap_activity(&open, step, "Europe/Berlin");
            assert_eq!(turn.reports(), []);
            let days = days.unwrap();
            let rows = days.iter().flat_map(ActivityDay::rows).map(|moments| {
                let moments = moments.iter();
                let mut said: Vec<(MomentKind, String)> = moments
                    .map(|moment| (moment.kind(), moment.row().label().to_owned()))
                    .collect();
                said.sort();
                said
            });
            rows.collect()
        };
        let completed = (MomentKind::Completed, "Original roadmap".to_owned());
        let added = |name: &str| (MomentKind::Added, name.to_owned());
        assert_eq!(
            told(None),
            [
                vec![completed.clone()],
                vec![
                    added("Big task"),
                    added("Last task"),
                    added("Original roadmap"),
                    added("Small task"),
                ],
            ]
        );
        assert_eq!(
            told(Some(&first)),
            [vec![completed], vec![added("Original roadmap")]]
        );

        let (days, turn) = phone.device.roadmap_activity(&open, None, "Nowhere/Town");
        assert_eq!(days, None);
        assert_eq!(turn.reports().len(), 1);
    }

    #[test]
    fn a_page_is_saved_as_far_as_its_words_are_taken_and_the_rest_stays_unsaved() {
        let phone = Phone::new("page");
        let tree = phone.plant("Original roadmap", "- Big task\n- Small task\n");
        let open = phone.open(tree);
        let first = open.shown().rows()[1].step().clone();
        let typed = |text: &str, over: &str| Typed::new(text.to_owned(), over.to_owned());
        let line = |text: &str| DraftLine::new(LineTarget::NewLink, typed(text, ""));
        let label = open.shown().rows()[1].label().to_owned();
        let draft = StepDraft::default()
            .with_name(Some(typed("Renamed task", &label)))
            .with_line(Some(line("no address")));

        let refusal = Refusal::Words(WordsError::NotAnAddress);
        let saved = phone.device.save_step(
            &open,
            first.clone(),
            Saving::new(draft, StepDraft::default()),
        );
        let turn = Turn::written(Lane::Roadmap);
        assert_eq!(saved, Answer::new(End::Refused(refusal), turn));
        let page = phone.open(tree).shown().page(&first).unwrap();
        assert_eq!(page.row().label(), "Renamed task");
        let left = StepDraft::default().with_line(Some(line("no address")));
        assert_eq!(page.draft(), &left);

        let whole = Saving::new(
            left.with_line(Some(line("example.org"))),
            StepDraft::default(),
        );
        assert_eq!(
            phone.device.save_step(&open, first.clone(), whole),
            written()
        );
        assert_eq!(
            phone.device.rename_step(&open, first.clone(), " "),
            refused(Refusal::Words(WordsError::Label(TextError::Blank)))
        );
        let page = phone.open(tree).shown().page(&first).unwrap();
        assert_eq!(page.workspace().links()[0].url(), "https://example.org");
        assert_eq!(page.draft(), &StepDraft::default());
    }

    #[test]
    fn copied_steps_are_read_into_an_open_roadmap_and_then_added() {
        let phone = Phone::new("pasted");
        let tree = phone.plant("Original roadmap", "");
        let open = phone.open(tree);
        assert!(open.shown().pasted(" \n").is_none());

        let pasted = open.shown().pasted("- [x] Big task\n- Small task\n").unwrap();
        let added = phone.device.paste_steps(&open, &pasted);
        assert!(matches!(added.end(), End::Done(steps) if steps.len() == 2));

        // The marks are the second part of what it writes.
        let after = phone.open(tree);
        let since: Vec<StepId> =
            after.shown().steps_since(open.shown()).into_iter().cloned().collect();
        assert_eq!(*added.end(), End::Done(since));
        assert_eq!(labels(after.shown(), StepState::Complete), ["Big task"]);
        assert_eq!(labels(after.shown(), StepState::Locked), ["Small task"]);
    }

    #[test]
    fn the_roadmap_that_was_open_last_is_shown_first_and_each_as_it_was_left() {
        let phone = Phone::new("last_open");
        assert_eq!(
            phone.device.first_roadmap(&phone.list()),
            (None, Turn::default())
        );

        let trees = ["Original roadmap", "Second roadmap"].map(|name| phone.plant(name, ""));
        for tree in trees {
            assert_eq!(phone.device.keep_last_roadmap(tree), Turn::default());
            assert_eq!(phone.device.first_roadmap(&phone.list()).0, Some(tree));
        }

        for tree in trees {
            assert_eq!(
                phone.device.keep_roadmap_on_graph(tree, true),
                Turn::default()
            );
        }
        phone.device.keep_roadmap_on_graph(trees[0], false);
        assert_eq!(
            phone.device.roadmaps_on_graph(),
            (vec![trees[1]], Turn::default())
        );
    }

    #[test]
    fn a_store_that_does_not_open_is_told_once_though_it_is_asked_twice() {
        let phone = Phone::new("damaged");
        let place = DataPlace::new(&phone.root, &phone.root);
        fs::write(place.made_store("roadmap").unwrap(), "no store, and more of it than a header holds, so that SQLite reads it, which takes a hundred bytes").unwrap();

        let (list, turn) = phone.device.roadmaps();
        assert!(list.is_none());
        assert_eq!(turn.reports().len(), 1);
    }
}
