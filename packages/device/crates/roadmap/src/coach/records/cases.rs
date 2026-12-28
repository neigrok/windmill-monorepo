use std::collections::BTreeSet;

use device_ai::ids::CallId;
use device_coach::product::RoundMark;
use device_kit::draft::Draft;
use device_kit::picture_row::PictureRow;
use product_roadmap::coach::{
    CoachMessage, CoachThread, CoachWriteFate, MessageState, WriteFateKind,
};
use product_roadmap::errors::TextError;
use product_roadmap::ids::{
    MessageId, ProposalId, ReplicaId, StepId, ThreadId, TreeId, WriteFateId,
};
use product_roadmap::time::EpochMillis;
use serde_json::{Map, Value, json};
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::acts::act::Decision;
use crate::cases::{CaseRecord, Segment};
use crate::coach::records::chat_drafts::{Chat, ChatDraft};
use crate::coach::records::coach_record::CoachRecord;
use crate::coach::records::conversation::Conversation;
use crate::coach::records::delete_conversation::DeleteConversation;
use crate::coach::records::end_turn::{EndTurn, EndedBy, RecordedEnd};
use crate::coach::records::fail_turn::FailTurn;
use crate::coach::records::forget_turn::ForgetTurn;
use crate::coach::records::interrupt_stale_turn::InterruptStaleTurn;
use crate::coach::records::keep_round::KeepRound;
use crate::coach::records::open_turn::{AskedQuestion, TurnIds};
use crate::coach::records::picture::CoachPicture;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::record_write_fate::RecordWriteFate;
use crate::coach::records::recover_turns::{RecoverTurns, RecoveredTurn};
use crate::coach::records::running_mark::RunningMark;
use crate::coach::records::show_text::ShowText;
use crate::coach::records::sweep_pictures::SweepPictures;
use crate::coach::records::turn_message::TurnMessage;
use crate::coach::records::withdraw_turn::{WithdrawTurn, WithdrawnFrom};
use crate::drawn::{DrawnRecord, RoadmapScope};

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn message(value: &Value) -> MessageId {
    MessageId::new(value.as_str().unwrap()).unwrap()
}

fn thread(value: &Value) -> ThreadId {
    ThreadId::new(value.as_str().unwrap()).unwrap()
}

fn list(value: &Value) -> Option<Vec<Json>> {
    Some(value.as_array()?.iter().map(CaseRecord::parsed).collect())
}

fn pictures(value: &Value) -> Vec<CoachPicture> {
    let pictures = value.as_array().into_iter().flatten().map(|picture| {
        let is_local_only = picture["localOnly"] == true;
        CoachPicture::new(
            text(&picture["id"]),
            text(&picture["mediaType"]),
            is_local_only,
        )
    });
    pictures.collect()
}

// What the phone of a case holds of Coach's.
struct Scene {
    threads: Vec<CoachThread>,
    messages: Vec<CoachMessage>,
    fates: Vec<CoachWriteFate>,
    // Each with the conversation it was made in.
    proposals: Vec<(ProposalId, String)>,
    confirmed: Vec<Value>,
    device: Map<String, Value>,
    replica: ReplicaId,
}

impl Scene {
    fn new(registry: &Registry, input: &Value) -> Scene {
        let scope = &input["scopes"]["self/roadmap"];
        let rows = scope["drawn"].as_array().unwrap().iter();
        let records: Vec<CaseRecord> =
            rows.map(|row| CaseRecord::new(registry, row, &[])).collect();
        let drawn: Vec<DrawnRecord<'_>> = records.iter().map(CaseRecord::drawn).collect();
        let of_type = |name: &'static str| {
            drawn.iter().filter(move |drawn| drawn.type_name() == name && drawn.record().is_alive())
        };
        let proposals = of_type(DrawnRecord::PROPOSAL).map(|drawn| {
            let made_in = drawn.text(DrawnRecord::PROPOSAL, "threadId").unwrap();
            let id = CoachRecord::new(drawn).proposal_id().unwrap();
            (id, made_in.unwrap().to_owned())
        });
        let mut proposals: Vec<(ProposalId, String)> = proposals.collect();
        proposals.sort();

        Scene {
            threads: of_type(DrawnRecord::THREAD)
                .map(|drawn| CoachRecord::new(drawn).thread().unwrap())
                .collect(),
            messages: of_type(DrawnRecord::MESSAGE)
                .map(|drawn| CoachRecord::new(drawn).message().unwrap())
                .collect(),
            fates: of_type(DrawnRecord::WRITE_FATE)
                .map(|drawn| CoachRecord::new(drawn).write_fate().unwrap())
                .collect(),
            proposals,
            confirmed: scope["confirmed"].as_array().cloned().unwrap_or_default(),
            device: input["device"].as_object().cloned().unwrap_or_default(),
            replica: ReplicaId::new("rp_00000000000000000000000000000001"),
        }
    }

    fn message(&self, id: &MessageId) -> Option<&CoachMessage> {
        self.messages.iter().find(|message| message.id() == id)
    }

    fn is_drawn(&self, id: &ThreadId) -> bool {
        self.threads.iter().any(|thread| thread.id() == id)
    }

    fn of_thread(&self, id: &ThreadId) -> Vec<CoachMessage> {
        let messages = self.messages.iter();
        messages.filter(|message| message.thread() == Some(id)).cloned().collect()
    }

    fn turn(&self, id: &MessageId) -> TurnMessage {
        let row = self.device.get(&RunningMark::key(id)).map(CaseRecord::parsed);

        TurnMessage::new(
            id.clone(),
            self.message(id).cloned(),
            row,
            self.replica.clone(),
        )
    }

    fn rows(&self, kind: &str) -> Vec<String> {
        let mut keys: Vec<String> = self.device.keys().cloned().collect();
        keys.retain(|key| key.starts_with(&format!("{kind}:")));
        keys.sort();
        keys
    }
}

// What a case's act came to: what it writes, and what it makes known.
struct Came {
    written: Option<(RoadmapScope, Draft)>,
    result: Value,
}

impl Came {
    fn new<M>(decision: Decision<M>, result: fn(M) -> Value) -> Result<Came, RecordRefusal> {
        let (made, written, _) = decision.into_parts();

        Ok(Came {
            written,
            result: result(made),
        })
    }

    fn judged<M>(
        decision: Decision<Result<M, RecordRefusal>>,
        result: fn(M) -> Value,
    ) -> Result<Came, RecordRefusal> {
        let (made, written, _) = decision.into_parts();

        Ok(Came {
            written,
            result: result(made?),
        })
    }
}

fn refused(refusal: &RecordRefusal) -> Value {
    let named = |type_name: &str, id: &str| json!({ "subject": { "t": type_name, "id": id }, "path": "predicted" });
    let too_long = |rule: &str, max: usize, bytes: usize| {
        json!({ "invalid": {
            "rule": rule, "path": "text", "reason": "tooLong",
            "max": max, "unit": "bytes", "measured": bytes,
        } })
    };

    match refusal {
        RecordRefusal::GoneThread(id) => json!({ "gone": named("coachThread", id.as_str()) }),
        RecordRefusal::GoneMessage(id) => json!({ "gone": named("coachMessage", id.as_str()) }),
        RecordRefusal::Final(id) => json!({ "other": {
            "code": "turn-final", "subject": { "t": "coachMessage", "id": id.as_str() },
            "detail": null, "path": "predicted",
        } }),
        RecordRefusal::QuestionTooLong { bytes } => {
            too_long("coachMessage.question", AskedQuestion::MAX_BYTES, *bytes)
        }
        RecordRefusal::BlankQuestion => json!({ "invalid": {
            "rule": "coachMessage.question", "path": "text", "reason": "blank",
        } }),
        RecordRefusal::TooManyPictures => json!({ "invalid": {
            "rule": "coachMessage.pictures", "path": "pictures", "reason": "tooMany",
            "max": AskedQuestion::MAX_PICTURES,
        } }),
        RecordRefusal::Title(TextError::Nul) => json!({ "invalid": {
            "rule": "coachThread.title", "path": "title", "reason": "nul",
        } }),
        RecordRefusal::Title(error) => panic!("no case refuses a title that {error}"),
        RecordRefusal::AnswerTooLong { bytes } => {
            too_long("coachMessage.text", ShowText::MAX_BYTES, *bytes)
        }
        RecordRefusal::NotACode => json!({ "invalid": {
            "rule": "coachMessage.refusal", "path": "refusal", "reason": "custom",
            "custom": "notACode",
        } }),
    }
}

fn opened(scene: &Scene, input: &Value) -> Result<Came, RecordRefusal> {
    let asked = &input["input"];
    let new_about = asked.get("about").map(|about| {
        let tree = about["treeId"].as_str().map(|tree| TreeId::new(tree).unwrap());
        let step = about["stepId"].as_str();
        Chat::new(tree, step.map(|step| StepId::new(step).unwrap()))
    });
    if let Some(named) = asked.get("thread").map(thread)
        && !scene.is_drawn(&named)
    {
        return Err(RecordRefusal::GoneThread(named));
    }

    let kept = asked["kept"].as_object().into_iter().flatten();
    let kept = kept.map(|(id, row)| (PictureRow::key(id), CaseRecord::parsed(row)));
    let question = AskedQuestion::new(
        text(&asked["question"]),
        pictures(&asked["pictures"]),
        kept.collect(),
    )?;

    let mut minted = input["ids"].as_array().unwrap().iter();
    let ids = TurnIds::new(
        asked.get("thread").map(thread).unwrap_or_else(|| thread(minted.next().unwrap())),
        message(minted.next().unwrap()),
        message(minted.next().unwrap()),
    );
    let now = EpochMillis::new(input["now"].as_u64().unwrap());
    let draft = question.opening(&ids, new_about.as_ref(), &scene.replica, now);
    Ok(Came {
        written: Some((RoadmapScope::Account, draft)),
        result: json!({
            "thread": ids.thread().as_str(),
            "person": ids.person().as_str(),
            "coach": ids.coach().as_str(),
        }),
    })
}

fn ended(scene: &Scene, asked: &Value) -> Result<Came, RecordRefusal> {
    let id = message(&asked["message"]);
    let state = MessageState::all().into_iter().find(|state| asked["state"] == state.name());
    let held = scene.message(&id).and_then(CoachMessage::text).unwrap_or_default();
    let refusal = asked["refusal"].as_str().map(EndedBy::new).transpose()?;

    let end = RecordedEnd::new(
        state.unwrap(),
        asked["text"].as_str().unwrap_or(held).to_owned(),
    )
    .with_truncated(asked["truncated"] == true)
    .with_refusal(refusal)
    .with_calls(list(&asked["calls"]))
    .with_receipts(list(&asked["receipts"]));
    Came::judged(
        EndTurn::new(id.clone(), end).decision(&scene.turn(&id)),
        |()| Value::Null,
    )
}

fn marks(turns: Vec<RecoveredTurn>) -> Value {
    let marks = turns.iter().map(RecoveredTurn::mark).map(|mark| {
        json!({
            "message": mark.message().as_str(),
            "callId": mark.round().map(|round| round.call().as_str()),
            "bytesBefore": mark.round().map_or(0, RoundMark::bytes_before),
        })
    });
    marks.collect()
}

// None of an act that is not this phone's yet.
fn acted(scene: &Scene, input: &Value) -> Option<Result<Came, RecordRefusal>> {
    let asked = &input["input"];
    let id = || message(&asked["message"]);
    let done = |()| Value::Null;

    let came = match input["action"].as_str().unwrap() {
        "OpenTurn" => opened(scene, input),
        "BeginRound" => {
            let said = text(&asked["text"]);
            let call = CallId::new(asked["callId"].as_str().unwrap()).unwrap();
            let round = RoundMark::new(call, said.len());
            Came::judged(
                KeepRound::new(id(), round, said).decision(&scene.turn(&id())),
                done,
            )
        }
        "StreamTurnText" => {
            let act = ShowText::new(id(), text(&asked["text"]));
            Came::judged(act.decision(&scene.turn(&id())), done)
        }
        "EndTurn" => ended(scene, asked),
        "FailTurn" => Came::judged(FailTurn::new(id()).decision(&scene.turn(&id())), done),
        "ForgetRunningTurn" => {
            let is_marked = scene.turn(&id()).is_marked();
            Came::new(ForgetTurn::new(id()).decision(is_marked), done)
        }
        "RecoverMark" => {
            let rows = scene.rows(RunningMark::KIND).into_iter().map(|key| {
                let turn = RunningMark::message_id(&key).map(|id| scene.turn(&id));
                (key, turn)
            });
            Came::new(RecoverTurns.decision(rows.collect()), marks)
        }
        "InterruptStaleTurn" => {
            let server_now = EpochMillis::new(asked["serverNow"].as_u64().unwrap());
            let mut confirmed = scene.confirmed.iter();
            let row = confirmed.find(|row| row["id"] == asked["message"]);
            let written_at = row.and_then(|row| row["ru"].as_u64()).map(EpochMillis::new);
            let act = InterruptStaleTurn::new(id(), server_now);
            Came::new(act.decision(&scene.turn(&id()), written_at), Value::Bool)
        }
        "WithdrawTurn" => {
            let of = thread(&asked["thread"]);
            let ids = TurnIds::new(
                of.clone(),
                message(&asked["person"]),
                message(&asked["coach"]),
            );
            let is_marked = scene.turn(ids.coach()).is_marked();
            let from = WithdrawnFrom::new(scene.is_drawn(&of), scene.of_thread(&of), is_marked);
            let nothing = ChatDraft::new(String::new(), None);
            let act = WithdrawTurn::new(ids.clone(), Chat::new(None, None), nothing);

            let withdrawn = scene.message(ids.person()).into_iter().collect::<Vec<_>>();
            let gone = CoachPicture::kept_rows(&withdrawn);
            Ok(Came {
                written: Some((RoadmapScope::Account, act.removal(&from, None))),
                result: gone.iter().map(|key| PictureRow::picture(key).unwrap()).collect(),
            })
        }
        "DeleteConversation" => {
            let of = thread(&asked["thread"]);
            let proposals = scene.proposals.iter().filter(|(_, made_in)| made_in == of.as_str());
            let proposals: Vec<ProposalId> = proposals.map(|(id, _)| id.clone()).collect();
            let mut replaced: Vec<String> =
                proposals.iter().map(DeleteConversation::replaced_key).collect();
            replaced.retain(|key| scene.device.contains_key(key));
            let messages = scene.of_thread(&of);
            let act = DeleteConversation::new(of.clone());
            let decision = act.decision(scene.is_drawn(&of), &messages, &proposals, &replaced);
            Came::judged(decision, done)
        }
        "RecordWriteFate" => {
            let kinds = WriteFateKind::all().into_iter();
            let fate = kinds.into_iter().find(|kind| asked["fate"] == kind.name()).unwrap();
            // A receipt below the first is none, as one past the last is.
            let receipt = asked["receipt"].as_u64().unwrap_or(u64::MAX);
            let code = asked["code"].as_str().map(str::to_owned);
            let act = RecordWriteFate::new(id(), receipt, fate).with_code(code);

            let fates = scene.fates.iter().filter(|fate| fate.message() == Some(&id()));
            let fates: Vec<CoachWriteFate> = fates.cloned().collect();
            let minted = WriteFateId::new(input["ids"][0].as_str().unwrap()).unwrap();
            let decision = act.decision(scene.message(&id()), &fates, minted);
            Came::judged(decision, |id: WriteFateId| json!(id.as_str()))
        }
        "SweepPictures" => {
            let kept = scene.rows(PictureRow::KIND).into_iter();
            let kept = kept.map(|key| PictureRow::picture(&key).unwrap().to_owned()).collect();
            let named: BTreeSet<String> = CoachPicture::every_named(&scene.messages, &[]);
            let stands_clean = input["checkpoint"]["cleanSeq"].is_u64();
            let has_pulled = stands_clean && input["firstPullComplete"] != false;
            let has_caught_up = input["anonymous"] == true || has_pulled;
            Came::new(
                SweepPictures.decision(kept, &named, has_caught_up),
                |gone| json!(gone),
            )
        }
        "MintProposal" => return None,
        other => panic!("no act is called {other}"),
    };
    Some(came)
}

fn conversation(scene: &Scene, asked: &Value) -> Value {
    let id = thread(&asked["thread"]);
    let Some(held) = scene.threads.iter().find(|thread| *thread.id() == id) else {
        return Value::Null;
    };

    let read = Conversation::new(held.clone(), scene.of_thread(&id), scene.fates.clone());
    let messages: Vec<&str> = read.messages().iter().map(|message| message.id().as_str()).collect();
    let fates: Vec<&str> = read.fates().iter().map(|fate| fate.id().as_str()).collect();
    json!({ "thread": read.id().as_str(), "messages": messages, "fates": fates, "proposals": [] })
}

// What is left for the proposals, each with how many cases it has.
fn waiting(cases: &str) -> (usize, Vec<String>) {
    let registry = CaseRecord::registry();
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    let mut answered = 0;
    let mut waiting = Vec::new();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let scene = Scene::new(&registry, input);
        if let Some(read) = input["read"].as_str() {
            match read {
                "conversation" if scene.proposals.is_empty() => {
                    let read = conversation(&scene, &input["input"]);
                    assert_eq!(read, case["expect"]["result"], "{name}");
                    answered += 1;
                }
                "conversation" | "history" | "pendingProposal" => waiting.push(read.to_owned()),
                other => panic!("nothing reads {other}"),
            }
            continue;
        }
        let about = &input["input"]["about"]["treeId"];
        if about.as_str().is_some_and(|tree| TreeId::new(tree).is_err()) {
            waiting.push("about what is no roadmap".to_owned());
            continue;
        }

        let decision = &case["expect"]["decision"];
        let Some(came) = acted(&scene, input) else {
            waiting.push(input["action"].as_str().unwrap().to_owned());
            continue;
        };
        answered += 1;
        let result = came.as_ref().ok().map(|came| came.result.clone());
        let written = came.map(|came| {
            let written = came.written.into_iter();
            written.map(|(scope, draft)| Segment::new(&registry, scope, draft)).collect()
        });
        let written = written.map_err(|refusal| refused(&refusal));
        assert_eq!(written, Segment::decided(&registry, decision), "{name}");
        let expected = decision.get("write").or(decision.get("unchanged"));
        assert_eq!(
            result.as_ref(),
            expected.map(|expected| &expected["result"]),
            "{name}"
        );
    }

    waiting.sort();
    (answered, waiting)
}

#[test]
fn a_turn_keeps_its_records_as_the_shared_cases_say() {
    let cases =
        include_str!("../../../../../../api-contract/roadmap/domain/turn-records-actions.json");

    assert_eq!(waiting(cases), (48, vec!["history".to_owned(); 5]));
}

#[test]
fn a_conversation_is_kept_and_read_as_the_shared_cases_say() {
    let cases =
        include_str!("../../../../../../api-contract/roadmap/domain/conversation-actions.json");
    let (answered, waiting) = waiting(cases);

    // What names a roadmap here is a roadmap's id by its type, so no question is about anything else.
    let mut expected = vec!["MintProposal"; 9];
    expected.extend(["about what is no roadmap"; 2]);
    expected.push("conversation");
    expected.extend(["pendingProposal"; 3]);
    assert_eq!(waiting, expected);
    assert_eq!(answered, 39);
}
