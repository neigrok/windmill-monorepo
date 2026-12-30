use std::sync::Arc;

use device_account::event_queue::{Event, EventValue};
use device_ai::passes::PassSeat;
use device_coach::asked::ChatField;
use device_coach::end::EndCode;
use device_coach::told::{SeatKind, Told};
use device_gym::coach::ability::GymAbility;
use device_gym::coach::gym_turn::{GymTurn, TurnSubject};
use device_gym::coach::profile::{CoachWordsFault, GymCoach};
use device_gym::coach::records::chat::Chat;
use device_gym::coach::turn_store::{TurnFault, TurnStore};
use device_gym::gym::Gym;
use device_kit::acts::Held;
use product_gym::addresses::AppOrigin;
use product_gym::ids::ThreadId;
use sync_replica::model::replica_meta::Binding;

use crate::coach_turn::{CoachAsk, CoachProduct, CoachTurn};
use crate::device::Device;
use crate::door::Product;
use crate::report::{CallName, Cause, Report};
use crate::turn::{Lane, Turn};

impl CoachProduct for GymTurn {
    fn lane(&self) -> Lane {
        Lane::Gym
    }

    fn is_kicked(&self) -> bool {
        self.gym().store().is_kicked()
    }

    fn conversation(&self) -> Option<&str> {
        self.thread().map(ThreadId::as_str)
    }

    fn take_change(&mut self) -> bool {
        self.take_store_change()
    }

    fn text_writes(&self) -> u32 {
        GymTurn::text_writes(self)
    }

    fn hear_told(&mut self, told: &Told) -> Option<Event> {
        match told {
            Told::Ability { name, refused } => {
                let mut offered = GymAbility::all().into_iter().map(GymAbility::name);
                let name = offered.find(|offered| Some(*offered) == name.as_deref());
                let outcome = refused.as_deref().map_or("ok", GymCoach::refusal_label);

                Some(Event::new(
                    "coach_ability",
                    vec![
                        ("name", EventValue::Label(name.unwrap_or("unoffered"))),
                        ("outcome", EventValue::Label(outcome)),
                    ],
                ))
            }
            Told::Turn(told) => {
                let label =
                    |name: &'static str, value: &'static str| (name, EventValue::Label(value));
                let count = |name: &'static str, value: u64| {
                    let value = u32::try_from(value).unwrap_or(u32::MAX);
                    (name, EventValue::Number(value))
                };

                let mut properties = vec![
                    label("state", told.state().name()),
                    label("seat", told.seat().name()),
                    count("rounds", told.rounds()),
                    count("ability_calls", told.runs()),
                    count("refusals", told.refusals()),
                    count("answer_bytes", told.answer_bytes() as u64),
                    count("duration_ms", told.duration_ms()),
                ];
                let code = told.code().map(|code| match code {
                    EndCode::Product(refusal) => GymCoach::refusal_label(refusal),
                    EndCode::Pass(_)
                    | EndCode::Call(_)
                    | EndCode::Answer(_)
                    | EndCode::InvalidAnswer
                    | EndCode::AnswerTimeout
                    | EndCode::ModelCallLimit
                    | EndCode::HostFault => code.label(),
                });
                properties.extend(code.map(|code| label("code", code)));
                Some(Event::new("coach_turn", properties))
            }
            // It is reported, and is no figure.
            Told::Fault(_) => None,
        }
    }

    fn take_reports(&mut self) -> Vec<Report> {
        let causes = self.take_faults().into_iter().filter_map(|fault| match fault {
            TurnFault::Store(error) => error.is_reported().then(|| Cause::from(&error)),
            TurnFault::Unreadable(_) => Some(Cause::word(Gym::UNREADABLE)),
            TurnFault::NotTaken(refusal) => Some(Cause::word(refusal.code())),
            TurnFault::Words(_) => Some(Cause::word("gym.coach_words")),
            TurnFault::Record(word) => Some(Cause::word(word)),
            TurnFault::MissingPicture => Some(Cause::word("gym.coach_picture")),
        });

        causes.map(|cause| Report::new(CallName::new("gym.coach_turn"), cause)).collect()
    }

    fn sweep_pictures(&mut self) {
        GymTurn::sweep_pictures(self);
    }
}

// Coach's turns in the gym.
impl Device {
    // Where the links that Coach is told of lead.
    const APP_ORIGIN: &'static str = "https://windmill.works";

    // Sends what stands in a field that was opened, for the person it was opened as. None where nothing is sent, which `ask_coach` says when.
    pub fn ask_gym_coach(
        &self,
        field: &Held<ChatField<Chat>>,
        seat: PassSeat,
    ) -> (Option<Arc<CoachTurn>>, Turn) {
        let subject = TurnSubject::Draft(field.shown().chat().clone());
        let (ask, turn) = self.gym_coach(field.binding().cloned(), seat, subject);

        (ask.and_then(|ask| self.ask_coach(ask)), turn)
    }

    // Ends what an earlier process left running in the gym.
    pub fn take_up_gym_coach(&self, seat: PassSeat) -> (Option<Arc<CoachTurn>>, Turn) {
        let call = CallName::new("gym.take_up_coach");
        let (binding, turn) = self.gym.ask(call, |gym| gym.store().binding());
        let Some(binding) = binding else {
            return (None, turn);
        };

        let (ask, begun) = self.gym_coach(binding, seat, TurnSubject::Left);
        let taken_up = ask.and_then(|ask| self.take_up_coach(ask));
        (taken_up, turn.followed_by(begun))
    }

    fn gym_coach(
        &self,
        binding: Option<Binding>,
        seat: PassSeat,
        subject: TurnSubject,
    ) -> (Option<CoachAsk>, Turn) {
        let gym = match self.gym.held_open() {
            Ok(gym) => gym,
            Err(turn) => return (None, turn),
        };

        let call = CallName::new("gym.coach");
        let seat_kind = SeatKind::from(&seat);
        let made = self.entry.run(call, || {
            let coach = GymCoach::new()?;
            let profile = coach.profile(seat_kind)?;
            Ok::<_, CoachWordsFault>((coach, profile))
        });
        let (coach, profile) = match made {
            Ok(Ok(made)) => made,
            Ok(Err(_)) => {
                let report = Report::new(call, Cause::word("gym.coach_words"));
                return (None, Turn::default().with_report(report));
            }
            Err(report) => return (None, Turn::default().with_report(report)),
        };

        let store = TurnStore::new(gym, Box::new(self.clock.clone()), binding);
        let origin = AppOrigin::new(Device::APP_ORIGIN);
        let product = GymTurn::new(store, Arc::new(coach), origin, seat_kind, subject);
        let ask = CoachAsk::new(Box::new(product), Arc::new(profile), seat);
        (Some(ask), Turn::default())
    }
}
