use std::sync::Arc;

use device_account::event_queue::Event;
use device_ai::passes::PassSeat;
use device_coach::asked::ChatField;
use device_coach::product::{ProductFailure, Ran};
use device_coach::told::{SeatKind, Told};
use device_gym::coach::link_call::LinkCall;
use device_kit::acts::Held;
use device_kit::service_call::CallFault;
use device_roadmap::coach::ability::RoadmapAbility;
use device_roadmap::coach::profile::{CoachScope, CoachWordsFault, RoadmapCoach};
use device_roadmap::coach::readings::ReadListed;
use device_roadmap::coach::records::chat_drafts::Chat;
use device_roadmap::coach::roadmap_turn::{RoadmapTurn, TurnSubject};
use device_roadmap::coach::turn_store::TurnFault;
use device_roadmap::roadmaps::Roadmaps;
use product_roadmap::ids::{ThreadId, TreeId};
use sync_core::json::Json;
use sync_replica::model::replica_meta::Binding;

use crate::coach_figures::CoachFigures;
use crate::coach_turn::{CoachAsk, CoachProduct, CoachTurn};
use crate::device::Device;
use crate::door::Product;
use crate::report::{CallName, Cause, Report};
use crate::turn::{Lane, Turn};

impl CoachFigures for RoadmapTurn {
    const TURN: &'static str = "roadmap_coach_turn";
    const ABILITY: &'static str = "roadmap_coach_ability";

    fn ability_label(name: &str) -> Option<&'static str> {
        RoadmapAbility::named(name).map(RoadmapAbility::name)
    }

    fn refusal_label(code: &str) -> &'static str {
        RoadmapCoach::refusal_label(code)
    }
}

impl CoachProduct for RoadmapTurn {
    fn lane(&self) -> Lane {
        Lane::Roadmap
    }

    fn is_kicked(&self) -> bool {
        self.roadmaps().store().is_kicked()
    }

    fn conversation(&self) -> Option<&str> {
        self.thread().map(ThreadId::as_str)
    }

    fn take_change(&mut self) -> bool {
        self.take_store_change()
    }

    fn text_writes(&self) -> u32 {
        RoadmapTurn::text_writes(self)
    }

    fn hear_told(&mut self, told: &Told) -> Option<Event> {
        RoadmapTurn::event(told)
    }

    fn take_reports(&mut self) -> Vec<Report> {
        let causes = self.take_faults().into_iter().filter_map(|fault| match fault {
            TurnFault::Store(error) => error.is_reported().then(|| Cause::from(&error)),
            TurnFault::Unreadable(_) => Some(Cause::word(Roadmaps::UNREADABLE)),
            TurnFault::NotTaken(refusal) => Some(Cause::word(refusal.code())),
            TurnFault::Words(_) => Some(Cause::word("roadmap.coach_words")),
            TurnFault::Record(word) => Some(Cause::word(word)),
            TurnFault::MissingPicture => Some(Cause::word("roadmap.coach_picture")),
        });

        causes.map(|cause| Report::new(CallName::new("roadmap.coach_turn"), cause)).collect()
    }

    fn sweep_pictures(&mut self) {
        self.sweep();
    }

    // No ability of a roadmap's asks a service.
    fn link_call(&self) -> Option<&LinkCall> {
        None
    }

    fn hear_link(&mut self, _: Result<Json, CallFault>) -> Result<Ran, ProductFailure> {
        Err(ProductFailure::Fault)
    }
}

// Coach's turns in the roadmaps.
impl Device {
    // Sends what stands in a field that was opened, for the person it was opened as. None where nothing is sent, which `ask_coach` says when.
    pub fn ask_roadmap_coach(
        &self,
        field: &Held<ChatField<Chat>>,
        thread: Option<ThreadId>,
        seat: PassSeat,
    ) -> (Option<Arc<CoachTurn>>, Turn) {
        let chat = field.shown().chat().clone();
        let (scope, asked) = self.coach_scope(chat.tree());
        let Some(scope) = scope else {
            return (None, asked);
        };

        let subject = TurnSubject::Draft { chat, thread };
        let (ask, begun) = self.roadmap_coach(field.binding().cloned(), seat, scope, subject);
        let begun = asked.followed_by(begun);
        (ask.and_then(|ask| self.ask_coach(ask)), begun)
    }

    // Ends what an earlier process left running in the roadmaps. It asks the model for nothing more, so what it may reach is all one.
    pub fn take_up_roadmap_coach(&self, seat: PassSeat) -> (Option<Arc<CoachTurn>>, Turn) {
        let call = CallName::new("roadmap.take_up_coach");
        let (binding, turn) = self.roadmap.ask(call, |roadmaps| roadmaps.store().binding());
        let Some(binding) = binding else {
            return (None, turn);
        };

        let scope = CoachScope::EveryRoadmap;
        let (ask, begun) = self.roadmap_coach(binding, seat, scope, TurnSubject::Left);
        let taken_up = ask.and_then(|ask| self.take_up_coach(ask));
        (taken_up, turn.followed_by(begun))
    }

    // What a question about a roadmap, or about all of them, lets Coach reach. One that is not on the person's own list is only read.
    fn coach_scope(&self, about: Option<TreeId>) -> (Option<CoachScope>, Turn) {
        let Some(tree) = about else {
            return (Some(CoachScope::EveryRoadmap), Turn::default());
        };

        let (is_own, turn) = self.roadmap.read(CallName::new("roadmap.coach_scope"), |roadmaps| {
            Ok(roadmaps.store().read(ReadListed::new(tree))?.into_parts().0.ok())
        });
        (is_own.map(|is_own| CoachScope::Roadmap { is_own }), turn)
    }

    fn roadmap_coach(
        &self,
        binding: Option<Binding>,
        seat: PassSeat,
        scope: CoachScope,
        subject: TurnSubject,
    ) -> (Option<CoachAsk>, Turn) {
        let roadmaps = match self.roadmap.held_open() {
            Ok(roadmaps) => roadmaps,
            Err(turn) => return (None, turn),
        };

        let call = CallName::new("roadmap.coach");
        let made = self.entry.run(call, || {
            let coach = RoadmapCoach::new()?;
            let profile = coach.profile(SeatKind::from(&seat), scope)?;
            Ok::<_, CoachWordsFault>((coach, profile))
        });
        let (coach, profile) = match made {
            Ok(Ok(made)) => made,
            Ok(Err(_)) => {
                let report = Report::new(call, Cause::word("roadmap.coach_words"));
                return (None, Turn::default().with_report(report));
            }
            Err(report) => return (None, Turn::default().with_report(report)),
        };

        let clock = Box::new(self.clock.clone());
        let product = RoadmapTurn::new(roadmaps, Arc::new(coach), clock, binding, subject);
        let ask = CoachAsk::new(Box::new(product), Arc::new(profile), seat);
        (Some(ask), Turn::default())
    }
}
