use device_ai::ids::CallId;
use device_ai::words::Words;
use device_coach::changes::Changes;
use device_kit::draft::{Draft, RecordWrite};
use product_gym::addresses::AppOrigin;
use product_gym::coach::{Call, CallOutcome, Round};
use product_gym::coach_calls::{CallIdentity, TurnCalls};
use product_gym::ids::MessageId;
use product_gym::intent::Named;
use product_gym::movement::Seeds;
use product_gym::reads::receipt::ReadReceipt;
use product_gym::time::EpochMillis;
use sync_core::declarations::registry::Registry;
use sync_core::id::RecordId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::ability::GymAbility;
use crate::coach::answer::CoachAnswer;
use crate::coach::link_call::LinkCall;
use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::call_register::CallRegister;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::turn_message::TurnMessage;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;
use crate::errors::{ReadError, Unreadable};
use crate::records::GymScope;

// A call as the model made it: in which call of the service, and by which id of its own there.
#[derive(Clone)]
pub struct AskedCall {
    asked_in: CallId,
    id: String,
    ability: GymAbility,
    input: Json,
}

impl AskedCall {
    pub fn new(asked_in: CallId, id: String, ability: GymAbility, input: Json) -> AskedCall {
        AskedCall {
            asked_in,
            id,
            ability,
            input,
        }
    }
}

// What came of a call: what the model reads of it, or what the service is asked before that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RanCall {
    Answered(Words),
    Refused(CallOutcome),
    // Nothing is written of it before the service has answered.
    AsksService(LinkCall),
}

// Runs a call of Coach's: what it makes stands in one commit with the call on Coach's message, or neither does. So a call that runs again finds what it made, and makes it once.
#[derive(Clone)]
pub struct RunCall<'g> {
    message: MessageId,
    asked: AskedCall,
    seeds: &'g Seeds,
    app: &'g AppOrigin,
    // What came of it already: the answer of the service, or that the store would not take what it writes.
    settled: Option<Result<Json, CoachRefusal>>,
}

impl<'g> RunCall<'g> {
    // The deepest a record can hold an input.
    const MAX_INPUT_DEPTH: usize = 32;

    pub fn new(
        message: MessageId,
        asked: AskedCall,
        seeds: &'g Seeds,
        app: &'g AppOrigin,
    ) -> RunCall<'g> {
        RunCall {
            message,
            asked,
            seeds,
            app,
            settled: None,
        }
    }

    pub fn settled(self, end: Result<Json, CoachRefusal>) -> RunCall<'g> {
        RunCall {
            settled: Some(end),
            ..self
        }
    }

    // The input with the id of what the call makes, which the turn gives and never the model.
    fn seeded(&self, calls: &TurnCalls, call: &CallIdentity, registry: &Registry) -> Json {
        let Some(kind) = self.asked.ability.creates() else {
            return self.asked.input.clone();
        };
        let making = GymAbility::all().into_iter().filter(|ability| ability.creates().is_some());
        let making: Vec<&str> = making.map(GymAbility::name).collect();
        let ordinal = calls.ordinal(call, &making);
        let declared = registry.type_decl(kind.name());
        let id = declared.and_then(|made| made.seeded_id(self.message.as_str(), ordinal).ok());

        let sent = self.asked.input.as_object().map(|sent| sent.members()).unwrap_or_default();
        let sent = sent.iter().filter(|(member, _)| &**member != "id");
        let input = sent.fold(ObjectBuilder::new(), |input, (member, value)| {
            input.json(member, value.clone())
        });
        match id {
            Some(id) => input.str("id", &id.to_string()).object(),
            None => input.object(),
        }
    }

    // Whether something else goes by the id that this call would give: a record nobody tells of as made here is not this call's to answer for, or to write over.
    fn is_taken(
        &self,
        input: &Json,
        before: Option<&Call>,
        gym: &StandingGym<'_>,
    ) -> Result<bool, Unreadable> {
        let id = input.get("id").and_then(Json::as_str);
        let Some((kind, id)) = self.asked.ability.creates().zip(id) else {
            return Ok(false);
        };

        let standing = gym.made(kind.name(), id, |_, _| Ok(()))?;
        let mut made_before = before.map(Call::created).unwrap_or_default().iter();
        Ok(standing != Named::Unknown && !made_before.any(|made| made.id() == id))
    }

    fn answer(
        &self,
        input: &Json,
        before: Option<&Call>,
        gym: &StandingGym<'_>,
    ) -> Result<(Canonical, CoachAnswer), Unanswered> {
        if let Some(end) = &self.settled {
            let answer = CoachAnswer::new(end.clone()?);
            return Ok((answer.result()?, answer));
        }
        if input.depth() > RunCall::MAX_INPUT_DEPTH {
            return Err(Unanswered::Refused(CoachRefusal::InvalidArguments));
        }
        if self.is_taken(input, before, gym)? {
            return Err(Unanswered::Refused(CoachRefusal::Refused));
        }

        let answer = self.asked.ability.answer(input, gym, self.app)?;
        Ok((answer.result()?, answer))
    }

    fn call(&self, input: &Json, outcome: CallOutcome, answer: Option<&CoachAnswer>) -> Call {
        let Ok(round) = Round::new(self.asked.asked_in.as_str()) else {
            unreachable!("a round goes by the id of a call of the service, which has its form");
        };
        // A message holds no NUL, and nothing nested deeper than its field may be.
        let is_kept = input.depth() <= RunCall::MAX_INPUT_DEPTH && !input.holds_nul();
        Call::new(
            self.asked.id.clone(),
            self.asked.ability.name().to_owned(),
            is_kept.then(|| Canonical::new(input).into_string()),
            outcome,
            answer.and_then(CoachAnswer::created).cloned().into_iter().collect(),
            answer.map(CoachAnswer::read).unwrap_or(&ReadReceipt::default()).served(),
            Some(round),
        )
    }

    pub fn decision(
        &self,
        turn: &TurnMessage,
        registry: &Registry,
        gym: &StandingGym<'_>,
    ) -> Result<Decision<Result<RanCall, RecordRefusal>>, Unreadable> {
        let calls = match turn.running_calls() {
            Ok(calls) => calls,
            Err(refusal) => return Ok(Decision::unchanged(Err(refusal))),
        };

        let round = Round::new(self.asked.asked_in.as_str()).ok();
        let identity = CallIdentity::new(round, self.asked.id.clone());
        let input = self.seeded(&calls, &identity, registry);
        let (ran, call, write) = match self.answer(&input, calls.call(&identity), gym) {
            Ok((result, answer)) => (
                RanCall::Answered(Words::new(result.into_string())),
                self.call(&input, CallOutcome::Ok, Some(&answer)),
                answer.into_write(),
            ),
            Err(Unanswered::Refused(refusal)) => {
                let outcome = refusal.outcome();
                (
                    RanCall::Refused(outcome),
                    self.call(&input, outcome, None),
                    None,
                )
            }
            Err(Unanswered::AsksService(link)) => (
                RanCall::AsksService(link),
                self.call(&input, CallOutcome::Ok, None),
                None,
            ),
            Err(Unanswered::Unreadable(unreadable)) => return Err(unreadable),
        };

        let Some(recording) = calls.recording(call, &CallRegister) else {
            return Ok(Decision::unchanged(Err(RecordRefusal::CallsFull)));
        };
        let (ran, draft) = match (recording.is_full(), write) {
            (true, _) => (RanCall::Refused(CallOutcome::CoachTurnVolume), Draft::new()),
            (false, Some(draft)) => (ran, draft),
            (false, None) => (ran, Draft::new()),
        };
        // The message has room for it, so the service may be asked.
        if matches!(ran, RanCall::AsksService(_)) {
            return Ok(Decision::unchanged(Ok(ran)));
        }

        let draft = match recording.calls() {
            Some(calls) => {
                let id = RecordId::named(self.message.as_str());
                let update = RecordWrite::update(GymScope::MESSAGE, id);
                draft.with(update.with_value("calls", CallRegister::written(calls.all())))
            }
            None => draft,
        };
        Ok(Decision::new(Ok(ran), draft))
    }
}

impl CoachAct for RunCall<'_> {
    type Made = Result<RanCall, RecordRefusal>;

    const CHANGES: Changes = Changes::Product;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ReadError> {
        let replica = desk.head().replica().as_str().to_owned();
        let now = EpochMillis::new(desk.head().now());
        let turn = CoachReading::new(desk.store())?.turn_message(&self.message, &replica)?;
        let gym = StandingGym::read(desk.store(), self.seeds, now)?;

        let registry = desk.store().registry();
        Ok(self.decision(&turn, registry, &gym)?)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use product_gym::coach::{Held, Message, MessageState, Role};
    use product_gym::ids::{ThreadId, WorkoutId};

    use super::*;
    use crate::cases::{Case, CaseFile};
    use crate::coach::records::coach_message::CoachMessage;
    use crate::coach::records::turn_mark::TurnMark;
    use crate::records::HeldGym;
    use crate::seeds::SeedList;

    // A turn that runs on this phone, with these calls behind it.
    fn turn(calls: Vec<Call>) -> TurnMessage {
        let id = MessageId::new("coach000000001").unwrap();
        let thread = ThreadId::new("thread00000001").unwrap();
        let message = Message::new(id.clone(), thread, Role::Coach, EpochMillis::new(1000));
        let message = message
            .with_replica("this phone".to_owned())
            .with_state(MessageState::Running)
            .with_calls(Held::new(Ok(calls)));
        let mark = TurnMark::new(Some(&Json::String(id.as_str().into())), None);

        TurnMessage::new(
            id,
            Some(CoachMessage::new(message, false, vec![])),
            mark,
            "this phone".to_owned(),
        )
    }

    // What came of one more `save_note`, over a gym that holds these rows of the account's: what the model reads, and how many records are written, that of the call among them.
    fn saved(calls: Vec<Call>, rows: &str) -> (RanCall, usize) {
        let input = ObjectBuilder::new().str("title", "Big note").str("body", "Big words");

        ran(calls, rows, GymAbility::SaveNote, input.object(), None)
    }

    fn ran(
        calls: Vec<Call>,
        rows: &str,
        ability: GymAbility,
        input: Json,
        settled: Option<Result<Json, CoachRefusal>>,
    ) -> (RanCall, usize) {
        let (ran, records) = decided(calls, rows, ability, input, settled);

        (ran.unwrap(), records)
    }

    fn decided(
        calls: Vec<Call>,
        rows: &str,
        ability: GymAbility,
        input: Json,
        settled: Option<Result<Json, CoachRefusal>>,
    ) -> (Result<RanCall, RecordRefusal>, usize) {
        let file = CaseFile::new("[]");
        let seeds = SeedList::seeds();
        let app = AppOrigin::new("https://example.test");
        let rows = Json::parse(rows.as_bytes()).unwrap();
        let gym = StandingGym::new(
            HeldGym::new(Case::view(file.registry(), rows.as_array().unwrap()), None),
            BTreeMap::new(),
            &seeds,
            EpochMillis::new(5000),
        );

        let round = CallId::new(&"A".repeat(22)).unwrap();
        let asked = AskedCall::new(round, "one".to_owned(), ability, input);
        let message = MessageId::new("coach000000001").unwrap();
        let run = RunCall {
            settled,
            ..RunCall::new(message, asked, &seeds, &app)
        };
        let decision = run.decision(&turn(calls), file.registry(), &gym).unwrap();

        let (ran, draft) = decision.into_parts();
        let gym = GymScope::new().unwrap();
        let gesture = draft.gesture(file.registry(), gym.scope()).unwrap();
        (ran, gesture.names().len())
    }

    // One note of the account's, under the id that the first `save_note` of the turn would give.
    fn held_note(life: &str) -> String {
        format!(
            r#"[{{"t":"note","id":"coach000000001-1","seq":1,"born":"1000:0:r_aaaaaaaaaaaa","life":["{life}","1000:0:r_aaaaaaaaaaaa"],"f":{{"title":["Synced note","1000:0:r_aaaaaaaaaaaa"],"body":["Synced words","1000:0:r_aaaaaaaaaaaa"],"ord":["a0","1000:0:r_aaaaaaaaaaaa"],"updatedAt":[1000,"1000:0:r_aaaaaaaaaaaa"]}}}}]"#
        )
    }

    #[test]
    fn a_note_that_the_account_has_under_the_id_is_refused_and_never_told_as_made() {
        let refused = RanCall::Refused(CallOutcome::Refused);
        for life in ["alive", "dead"] {
            assert_eq!(
                saved(vec![], &held_note(life)),
                (refused.clone(), 1),
                "{life}"
            );
        }
    }

    // A call of an earlier round, with a name so long.
    fn earlier(bytes: usize) -> Vec<Call> {
        vec![Call::new(
            "earlier".to_owned(),
            "n".repeat(bytes),
            None,
            CallOutcome::Ok,
            vec![],
            ReadReceipt::default().served(),
            None,
        )]
    }

    #[test]
    fn a_call_that_the_message_has_no_room_for_makes_nothing() {
        // All the calls of a message take 32 KiB at most.
        let (ran, records) = saved(earlier(32_400), "[]");
        assert!(matches!(ran, RanCall::Answered(_)));
        assert_eq!(records, 2);

        let refused = RanCall::Refused(CallOutcome::CoachTurnVolume);
        assert_eq!(saved(earlier(32_500), "[]"), (refused, 1));
    }

    #[test]
    fn a_link_is_asked_for_where_the_message_can_tell_of_it_and_is_written_once_it_is_answered() {
        let link =
            |calls: Vec<Call>, workout: &str, settled: Option<Result<Json, CoachRefusal>>| {
                let input = ObjectBuilder::new().str("sessionId", workout).object();
                decided(calls, "[]", GymAbility::ShareSession, input, settled)
            };
        let workout = WorkoutId::new("big-workout").unwrap();
        let asked = Ok(RanCall::AsksService(LinkCall::Make(workout)));
        let refused = || Ok(RanCall::Refused(CallOutcome::Refused));

        assert_eq!(link(vec![], "big-workout", None), (asked, 0));
        assert_eq!(link(vec![], "Big workout", None), (refused(), 1));
        let full = Err(RecordRefusal::CallsFull);
        assert_eq!(link(earlier(32_600), "big-workout", None), (full, 0));

        let words = r#"{"url":"https://example.test/a"}"#;
        let made = Json::parse(words.as_bytes()).unwrap();
        let read = Ok(RanCall::Answered(Words::new(words.to_owned())));
        assert_eq!(link(vec![], "big-workout", Some(Ok(made))), (read, 1));
        let unmade = Some(Err(CoachRefusal::Refused));
        assert_eq!(link(vec![], "big-workout", unmade), (refused(), 1));
    }

    #[test]
    fn a_call_the_store_would_not_take_is_told_of_as_refused_and_makes_nothing() {
        let input = ObjectBuilder::new().str("title", "Big note").str("body", "Big words");

        let refused = ran(
            vec![],
            "[]",
            GymAbility::SaveNote,
            input.object(),
            Some(Err(CoachRefusal::Refused)),
        );

        assert_eq!(refused, (RanCall::Refused(CallOutcome::Refused), 1));
    }

    #[test]
    fn an_input_deeper_than_a_record_holds_is_refused_and_the_call_told_of_without_it() {
        let nested = |depth: usize| {
            let input = ObjectBuilder::new().str("title", "Big note").str("body", "Big words");
            let deep =
                (2..depth).fold(Json::Array([].into()), |deep, _| Json::Array([deep].into()));
            input.json("more", deep).object()
        };
        assert_eq!(nested(32).depth(), 32);

        let (deepest, records) = ran(vec![], "[]", GymAbility::SaveNote, nested(32), None);
        assert!(matches!(deepest, RanCall::Answered(_)));
        assert_eq!(records, 2);

        let refused = RanCall::Refused(CallOutcome::InvalidArguments);
        assert_eq!(
            ran(vec![], "[]", GymAbility::SaveNote, nested(33), None),
            (refused, 1)
        );
    }

    #[test]
    fn a_change_to_a_note_goes_by_the_model_s_id_and_is_written_with_its_call() {
        let changed = |ability: GymAbility, id: &str| {
            let input = ObjectBuilder::new().str("id", id).str("title", "Small note");
            ran(vec![], &held_note("alive"), ability, input.object(), None)
        };

        for ability in [GymAbility::EditNote, GymAbility::DeleteNote] {
            let (answered, records) = changed(ability, "coach000000001-1");
            assert!(matches!(answered, RanCall::Answered(_)), "{answered:?}");
            assert_eq!(records, 2);

            let refused = RanCall::Refused(CallOutcome::Refused);
            assert_eq!(changed(ability, "no-such-note"), (refused, 1));
        }
    }
}
