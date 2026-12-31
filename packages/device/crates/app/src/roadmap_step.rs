use device_kit::acts::Held;
use device_roadmap::acts::change_beside::{BesideChange, ChangeBeside};
use device_roadmap::acts::change_links::{ChangeLinks, LinkChange};
use device_roadmap::acts::change_step::ChangeStep;
use device_roadmap::acts::keep_draft::KeepDraft;
use device_roadmap::acts::link_steps::LinkSteps;
use device_roadmap::acts::point_step::PointStep;
use device_roadmap::acts::save_beside::SaveBeside;
use device_roadmap::acts::save_step::SaveStep;
use device_roadmap::errors::{Refusal, WordsError};
use device_roadmap::open::OpenRoadmap;
use device_roadmap::step::draft::{Saving, StepDraft};
use device_roadmap::step::typed_step::TypedStep;
use device_roadmap::words::StepWords;
use product_roadmap::errors::TextError;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::EdgeKey;

use crate::device::Device;
use crate::report::CallName;
use crate::turn::{Answer, End};

// What a person does on one step's page.
impl Device {
    // Words that are typed and not saved, kept until they are. Nothing that is shown of the roadmap changes with them.
    pub fn keep_draft(
        &self,
        open: &Held<OpenRoadmap>,
        step: StepId,
        draft: StepDraft,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.keep_draft"),
            self.roadmap_plan(open),
            || Ok(KeepDraft::new(open.shown().tree(), step, draft)),
        )
    }

    // What was typed of a step that is still to be made.
    pub fn keep_new_step(&self, open: &Held<OpenRoadmap>, typed: TypedStep) -> Answer<Refusal> {
        let step = typed.step().id().clone();

        self.roadmap.act(
            CallName::new("roadmap.keep_new_step"),
            self.roadmap_plan(open),
            || {
                Ok(KeepDraft::new(
                    open.shown().tree(),
                    step.clone(),
                    typed.draft(),
                ))
            },
        )
    }

    // The step first, and then what stands beside it. Where one of them is not written, its words stay unsaved and the ones before them do not.
    pub fn save_step(
        &self,
        open: &Held<OpenRoadmap>,
        step: StepId,
        saving: Saving,
    ) -> Answer<Refusal> {
        let tree = open.shown().tree();
        let call = CallName::new("roadmap.save_step");

        let saved = self.roadmap.act(call, self.roadmap_plan(open), || {
            Ok(SaveStep::new(tree, step.clone(), saving.clone()))
        });
        match saved.end() {
            End::Done(()) => {}
            End::Refused(_) | End::NotWritten | End::NotKnown => return saved,
        }

        let beside = self.roadmap.act(call, self.roadmap_plan(open), || {
            Ok(SaveBeside::new(tree, step, saving))
        });
        let turn = saved.turn().clone().followed_by(beside.turn().clone());
        Answer::new(beside.end().clone(), turn)
    }

    pub fn rename_step(
        &self,
        open: &Held<OpenRoadmap>,
        step: StepId,
        typed_name: &str,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.rename_step"),
            self.roadmap_plan(open),
            || {
                let name = typed_name.trim();
                if name.is_empty() {
                    return Err(WordsError::Label(TextError::Blank).into());
                }

                let words = StepWords::default().with_label(name)?;
                Ok(ChangeStep::new(open.shown().tree(), step, words))
            },
        )
    }

    pub fn change_beside(
        &self,
        open: &Held<OpenRoadmap>,
        step: StepId,
        change: Result<BesideChange, WordsError>,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.change_beside"),
            self.roadmap_plan(open),
            || Ok(ChangeBeside::new(open.shown().tree(), step, vec![change?])),
        )
    }

    pub fn change_links(
        &self,
        open: &Held<OpenRoadmap>,
        step: StepId,
        change: LinkChange,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.change_links"),
            self.roadmap_plan(open),
            || Ok(ChangeLinks::new(open.shown().tree(), step, change)),
        )
    }

    pub fn link_steps(
        &self,
        open: &Held<OpenRoadmap>,
        link: EdgeKey,
        is_linked: bool,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.link_steps"),
            self.roadmap_plan(open),
            || Ok(LinkSteps::new(open.shown().tree(), link, is_linked)),
        )
    }

    // Lets the step open another roadmap, by which it is done from then on, or none and be an ordinary step again.
    pub fn point_step(
        &self,
        open: &Held<OpenRoadmap>,
        step: StepId,
        opens: Option<TreeId>,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.point_step"),
            self.roadmap_plan(open),
            || Ok(PointStep::new(open.shown().tree(), step, opens)),
        )
    }
}
