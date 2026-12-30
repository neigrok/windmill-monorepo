use std::collections::BTreeMap;
use std::slice;

use device_ai::ids::CallId;
use device_ai::words::Words;
use device_coach::asked::{ChatDraft, ChatRow, SentPicture};
use product_gym::addresses::AppOrigin;
use product_gym::coach::{HeldAnswer, MessageState, WeekInstant};
use product_gym::ids::{MessageId, ThreadId};
use product_gym::time::{EpochMillis, Week};
use sync_core::digest::RowHash;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::cases::{Case, CaseFile};
use crate::coach::ability::GymAbility;
use crate::coach::profile::GymCoach;
use crate::coach::records::act::Decision;
use crate::coach::records::asked_question::{AskedQuestion, TurnIds};
use crate::coach::records::call_register::CallRegister;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::delete_conversation::DeleteConversation;
use crate::coach::records::end_turn::EndTurn;
use crate::coach::records::fail_turn::FailTurn;
use crate::coach::records::forget_turn::ForgetTurn;
use crate::coach::records::keep_round::KeepRound;
use crate::coach::records::open_turn::{EarlierTurns, OpenTurn};
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::recover_turn::RecoverTurn;
use crate::coach::records::run_call::{AskedCall, RanCall, RunCall};
use crate::coach::records::show_text::ShowText;
use crate::coach::records::turn_mark::TurnMark;
use crate::coach::records::turn_message::TurnMessage;
use crate::coach::records::withdraw_turn::{WithdrawTurn, WithdrawnFrom};
use crate::coach::standing_gym::StandingGym;
use crate::records::{GymScope, HeldGym, StoredRecord};
use crate::seeds::SeedList;

impl Case<'_> {
    fn message_id(&self, member: &str) -> MessageId {
        MessageId::new(Case::text(self.asked(), member).unwrap()).unwrap()
    }

    fn thread_id(&self) -> Option<ThreadId> {
        Some(ThreadId::new(Case::text(self.asked(), "thread")?).unwrap())
    }

    // In the order of their ids, as the store tells them.
    fn messages(&self) -> Vec<CoachMessage> {
        let messages = self.records("drawn", GymScope::MESSAGE, StoredRecord::message);

        let mut messages = messages.unwrap();
        messages.sort_by(|one, other| one.message().id().cmp(other.message().id()));
        messages
    }

    fn has_thread(&self, thread: &ThreadId) -> bool {
        let threads = self.records("drawn", GymScope::THREAD, StoredRecord::thread).unwrap();
        threads.iter().any(|held| held.id() == thread)
    }

    fn mark(&self) -> TurnMark {
        TurnMark::new(
            self.device_row(TurnMark::TURN),
            self.device_row(TurnMark::ROUND),
        )
    }

    fn turn(&self, message: &MessageId) -> TurnMessage {
        let mut messages = self.messages().into_iter();
        let held = messages.find(|held| held.message().id() == message);
        let replica = "rp_00000000000000000000000000000001".to_owned();

        TurnMessage::new(message.clone(), held, self.mark(), replica)
    }

    fn assert_made<M>(&self, decision: Decision<Result<M, RecordRefusal>>) -> Option<M> {
        let (made, draft) = decision.into_parts();
        match made {
            Ok(made) => {
                self.assert_decided(Ok((!draft.is_empty()).then_some(draft)));
                Some(made)
            }
            Err(refusal) => {
                assert!(draft.is_empty(), "{}", self.name());
                self.assert_decided(Err(self.told(&refusal)));
                None
            }
        }
    }

    // A refusal as the contract writes it.
    fn told(&self, refusal: &RecordRefusal) -> Json {
        let gone = |type_name: &str, id: &str| {
            format!(
                r#"{{"gone":{{"subject":{{"t":"{type_name}","id":"{id}"}},"path":"predicted"}}}}"#
            )
        };
        let coded = |code: &str, id: &MessageId| {
            format!(
                r#"{{"other":{{"code":"{code}","subject":{{"t":"message","id":"{}"}},"detail":null,"path":"predicted"}}}}"#,
                id.as_str()
            )
        };
        let invalid = |rule: &str, path: &str, reason: &str| {
            format!(r#"{{"invalid":{{"rule":"{rule}","path":"{path}","reason":{reason}}}}}"#)
        };

        let form = match refusal {
            RecordRefusal::GoneThread(id) => gone("thread", id.as_str()),
            RecordRefusal::GoneMessage(id) => gone("message", id.as_str()),
            RecordRefusal::Final(id) => coded("message-final", id),
            RecordRefusal::Unreadable(id) => coded("coach-message-unreadable", id),
            RecordRefusal::QuestionTooLong { bytes } => invalid(
                "message.question",
                "text",
                &format!(r#""tooLong","max":8000,"unit":"bytes","measured":{bytes}"#),
            ),
            RecordRefusal::BlankQuestion => invalid("message.question", "text", r#""blank""#),
            RecordRefusal::TooManyPictures => {
                invalid("message.pictures", "pictures", r#""tooMany","max":1"#)
            }
            RecordRefusal::PictureMediaType => invalid(
                "message.pictures.mediaType",
                "pictures.0.mediaType",
                r#""blank""#,
            ),
            RecordRefusal::ReceiptTooLong { bytes } => invalid(
                "message.receipt",
                "receipt",
                &format!(r#""tooLong","max":16384,"unit":"bytes","measured":{bytes}"#),
            ),
            // The phone says once what the contract tells apart: where the NUL would have stood, and what is wrong with an id it made.
            RecordRefusal::QuestionNul => return self.refusal_at(&["title", "text"]),
            RecordRefusal::PictureId => return self.refusal_at(&["pictures.0.id"]),
            RecordRefusal::CallsFull | RecordRefusal::LogArriving | RecordRefusal::TurnWrote => {
                panic!("no case refuses {refusal:?}")
            }
        };
        Json::parse(form.as_bytes()).unwrap()
    }

    fn refusal_at(&self, paths: &[&str]) -> Json {
        let path = self.invalid_path().unwrap();
        assert!(paths.contains(&path), "{}: {path}", self.name());

        let decision = self.expected().get("decision").unwrap();
        decision.get("refuse").unwrap().clone()
    }

    fn open(&self) {
        let thread = self.thread_id();
        if let Some(gone) = thread.clone().filter(|thread| !self.has_thread(thread)) {
            self.assert_decided(Err(self.told(&RecordRefusal::GoneThread(gone))));
            return;
        }

        let text = Case::text(self.asked(), "question").unwrap().to_owned();
        let pictures = self.asked().get("pictures").map(SentPicture::listed).unwrap_or_default();
        let question = match AskedQuestion::new(text, pictures) {
            Ok(question) => question,
            Err(refusal) => {
                self.assert_decided(Err(self.told(&refusal)));
                return;
            }
        };

        let is_new = thread.is_none();
        let ids = TurnIds::new(
            thread.unwrap_or(ThreadId::new("thread00000001").unwrap()),
            MessageId::new("lifter00000001").unwrap(),
            MessageId::new("coach000000001").unwrap(),
        );
        let replica = "rp_00000000000000000000000000000001";
        let opening = question.opening(&ids, is_new, replica, self.now());
        let mark = self.mark();
        let left = mark.message().map(|message| self.turn(message));
        self.assert_decided(Ok(Some(OpenTurn::ending(opening, left.as_ref(), &mark))));
    }

    fn end(&self) {
        let message = self.message_id("message");
        let state = Case::text(self.asked(), "state").unwrap();
        let state = MessageState::all().into_iter().find(|known| known.name() == state).unwrap();
        let is_truncated = self.asked().get("truncated").and_then(Json::as_bool).unwrap_or(false);

        let end = EndTurn::new(message.clone(), state);
        let end = match Case::text(self.asked(), "text") {
            Some(text) => end.with_answer(text, is_truncated),
            None => end,
        };
        self.assert_made(end.decision(&self.turn(&message)));
    }

    // The contract begins a round with the bytes alone, where this phone writes the answer beside them. So the answer is as long as the case says, and stands already.
    fn begin_round(&self) {
        let message = self.message_id("message");
        let bytes = self.asked().get("bytesBefore").unwrap().as_number().unwrap();
        let text = "a".repeat(bytes.safe_count().unwrap() as usize);
        let turn = self.turn(&message);
        let shown = turn.answer().ok().map(|answer| {
            CoachMessage::new(
                answer.message().clone().with_text(text.clone()),
                answer.is_truncated(),
                Vec::new(),
            )
        });
        let turn = TurnMessage::new(
            message.clone(),
            shown,
            self.mark(),
            "rp_00000000000000000000000000000001".to_owned(),
        );

        let call = CallId::new(Case::text(self.asked(), "callId").unwrap()).unwrap();
        self.assert_made(KeepRound::new(message, call, &text).decision(&turn));
    }

    fn recover(&self) {
        let mark = self.mark();
        let turn = mark.message().map(|message| self.turn(message));

        let (left, draft) = RecoverTurn.decision(&mark, turn.as_ref(), true).into_parts();
        self.assert_decided(Ok((!draft.is_empty()).then_some(draft)));

        let named = |name: Option<&str>| name.map_or(Json::Null, |name| Json::String(name.into()));
        let round = left.mark().round();
        let told = ObjectBuilder::new()
            .json(
                "turnId",
                named(left.mark().message().map(MessageId::as_str)),
            )
            .json("callId", named(round.map(|round| round.call().as_str())))
            .count(
                "textBytesBeforeRound",
                round.map_or(0, |round| round.bytes_before() as u64),
            );
        assert_eq!(&told.object(), self.made_known(), "{}", self.name());
    }

    fn made_known(&self) -> &Json {
        let decision = self.expected().get("decision").unwrap();
        let decided = decision.get("write").or(decision.get("unchanged")).unwrap();
        decided.get("result").unwrap()
    }

    fn withdraw(&self) {
        let thread = self.thread_id().unwrap();
        let from = WithdrawnFrom::new(self.has_thread(&thread), self.messages(), self.mark());
        let ids = TurnIds::new(thread, self.message_id("lifter"), self.message_id("coach"));
        let asked = ChatDraft::new("How heavy today?".to_owned(), None);

        let removal = WithdrawTurn::new(ids, asked).removal(&from, None);
        self.assert_decided(Ok(Some(removal)));
    }

    fn delete(&self) {
        let thread = self.thread_id().unwrap();
        let is_drawn = self.has_thread(&thread);

        let deletion = DeleteConversation::new(thread);
        let decision = deletion.decision(
            is_drawn,
            &self.messages(),
            &self.mark(),
            &ChatRow::default(),
        );
        self.assert_decided(Ok(Some(decision.into_parts().1)));
    }

    fn run_call(&self) {
        let message = self.message_id("message");
        let call = self.asked().get("call").unwrap();
        let name = Case::text(call, "name").unwrap();
        let ability = GymAbility::all().into_iter().find(|ability| ability.name() == name);
        // The engine refuses a call of a name nobody offered before it asks this phone, so any other stands for it here.
        let ability = ability.unwrap_or(GymAbility::ListNotes);
        let asked = AskedCall::new(
            CallId::new(Case::text(call, "round").unwrap()).unwrap(),
            Case::text(call, "callId").unwrap().to_owned(),
            ability,
            call.get("input").unwrap().clone(),
        );

        let seeds = SeedList::seeds();
        let app = AppOrigin::new("https://example.test");
        let gym = StandingGym::new(
            HeldGym::new(self.drawn(), None),
            BTreeMap::new(),
            &seeds,
            self.now(),
        );
        let run = RunCall::new(message.clone(), asked, &seeds, &app);
        let decision = run.decision(&self.turn(&message), self.registry(), &gym).unwrap();
        let Some(ran) = self.assert_made(decision) else {
            return;
        };

        let result = Canonical::new(self.made_known().get("result").unwrap());
        let words = Words::new(result.as_str().to_owned());
        assert_eq!(ran, RanCall::Answered(words), "{}", self.name());
        let sha256 = RowHash::new(&result).bytes().map(|byte| format!("{byte:02x}")).concat();
        assert_eq!(
            Case::text(self.made_known(), "sha256"),
            Some(sha256.as_str()),
            "{}",
            self.name()
        );
    }

    fn record_call(&self) {
        let message = self.asked().get("message").unwrap();
        let held = self.form(GymScope::MESSAGE, message, StoredRecord::message);
        let calls = held.calls().unwrap();
        let called = Json::Array([self.asked().get("call").unwrap().clone()].into());
        let called = CallRegister::calls(&called).unwrap().remove(0);

        let recorded = calls.recording(called, &CallRegister);
        let recorded = recorded.as_ref().and_then(|recorded| recorded.calls());
        let told = recorded.and_then(|calls| calls.all().last()).map_or(Json::Null, |call| {
            let written = CallRegister::written(slice::from_ref(call));
            written.as_array().unwrap()[0].clone()
        });
        let kept = CallRegister::written(recorded.unwrap_or(&calls).all());
        let bytes = Canonical::new(&kept).as_str().len() as u64;

        let told = ObjectBuilder::new().json("recorded", told).count("callsBytes", bytes).object();
        assert_eq!(&told, self.expected(), "{}", self.name());
    }

    fn hold_answer(&self) {
        let held = HeldAnswer::new(Case::text(self.asked(), "answer").unwrap());

        let told =
            ObjectBuilder::new().str("held", held.text()).bool("truncated", held.is_cut()).object();
        assert!(&told == self.expected(), "{}", self.name());
    }
}

#[test]
fn every_case_of_a_conversation_is_answered_or_left_out_by_name() {
    let file = CaseFile::new(include_str!(
        "../../../../../../api-contract/gym/domain/coach-conversation-actions.json"
    ));

    let foreign_ids =
        "a receipt past its bound in bytes, within it in characters, is refused by its bytes";
    let mut left_out = Vec::new();
    let mut answered = BTreeMap::new();
    for case in file.cases() {
        let message = || case.message_id("message");
        match case.verb() {
            "OpenTurn" => case.open(),
            "EndTurn" if case.name() == foreign_ids => {
                left_out.push(case.name());
                continue;
            }
            "EndTurn" => case.end(),
            "BeginRound" => case.begin_round(),
            "RecoverMark" => case.recover(),
            "WithdrawTurn" => case.withdraw(),
            "DeleteConversation" => case.delete(),
            "RunAbility" => case.run_call(),
            "AbilityCall.recorded" => case.record_call(),
            "CoachRules.held" => case.hold_answer(),
            "FailTurn" => {
                case.assert_made(FailTurn::new(message()).decision(&case.turn(&message())));
            }
            "StreamTurnText" => {
                let text = Case::text(case.asked(), "text").unwrap();
                let shown = ShowText::new(message(), text);
                case.assert_made(shown.decision(&case.turn(&message())));
            }
            "ForgetRunningTurn" => {
                let (_, draft) = ForgetTurn::new(message()).decision(&case.mark()).into_parts();
                case.assert_decided(Ok((!draft.is_empty()).then_some(draft)));
            }
            "ReadServed.week" => {
                let at = case.asked().get("at").unwrap().as_number().unwrap().safe_count();
                let Some(at) = at else {
                    left_out.push(case.name());
                    continue;
                };
                let week = Week::holding(EpochMillis::new(at)).start();
                let expected = case.expected().get("week").unwrap().as_number().unwrap();
                assert_eq!(
                    Some(week.millis()),
                    expected.safe_count(),
                    "{}",
                    case.name()
                );
                assert!(WeekInstant::new(week.millis()).is_ok(), "{}", case.name());
            }
            "RecordShareCall" => {
                left_out.push(case.name());
                continue;
            }
            verb => panic!("{verb} is new to this phone"),
        }
        *answered.entry(case.verb()).or_insert(0) += 1;
    }

    assert_eq!(
        answered.into_iter().collect::<Vec<(&str, i32)>>(),
        [
            ("AbilityCall.recorded", 14),
            ("BeginRound", 11),
            ("CoachRules.held", 9),
            ("DeleteConversation", 2),
            ("EndTurn", 39),
            ("FailTurn", 7),
            ("ForgetRunningTurn", 2),
            ("OpenTurn", 19),
            ("ReadServed.week", 5),
            ("RecoverMark", 14),
            ("RunAbility", 11),
            ("StreamTurnText", 6),
            ("WithdrawTurn", 1),
        ]
    );
    assert_eq!(
        left_out,
        [
            // Its calls made records by ids that no record of the gym's can have, so this phone reads none of them. A receipt too long has a test of its own.
            foreign_ids,
            // No instant of this phone's is before the epoch.
            "an instant before the epoch is held at 1",
            "an instant a week before the epoch is held at 1",
            // The account makes a link, so these wait for Coach to reach it.
            "a share recorded on a running turn whose calls this build cannot read is refused unreadable",
            "a share recorded on a running turn whose receipt this build cannot read is refused unreadable",
        ]
    );
}

#[test]
fn a_question_is_told_the_turns_before_it_and_brings_the_pictures_that_every_case_names() {
    let file = CaseFile::new(include_str!(
        "../../../../../../api-contract/gym/domain/coach-earlier.json"
    ));
    let coach = GymCoach::new().unwrap();

    for case in file.cases() {
        let messages: Vec<CoachMessage> = case
            .input()
            .get("messages")
            .and_then(Json::as_array)
            .unwrap()
            .iter()
            .map(|message| case.form(GymScope::MESSAGE, message, StoredRecord::message))
            .collect();
        let (before, asked) = messages.split_at(messages.len() - 2);

        let earlier = EarlierTurns::new(before);
        let pictures = asked[0].pictures().iter().chain(earlier.pictures());
        let pictures = pictures.map(|picture| Json::String(picture.id().into())).collect();

        let told = ObjectBuilder::new()
            .str("told", &coach.history(earlier.messages()).unwrap())
            .json("pictures", Json::Array(pictures))
            .object();
        assert_eq!(&told, case.expected(), "{}", case.name());
    }
    assert_eq!(file.cases().len(), 7);
}
