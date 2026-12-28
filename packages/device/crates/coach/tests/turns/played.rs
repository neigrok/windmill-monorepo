use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use device_ai::ids::{CallId, PictureId};
use device_ai::refusals::{CallFailure, CallRefusal, PassRefusal};
use device_ai::service::{
    AnswerEnd, Ask, MediaType, Picture, Said, ServiceEvent, ServiceHeard, Stop,
};
use device_ai::words::{WordedJson, Words};
use device_coach::call::{AbilityCall, AbilityRefusal, AbilityResult};
use device_coach::end::{TurnEnd, TurnOver};
use device_coach::product::{
    Abilities, DraftRow, MarkedTurn, OpenedTurn, ProductFailure, ProductRule, Question, Ran,
    RoundMark, TurnRecords,
};
use device_coach::profile::Profile;
use device_coach::told::{SeatKind, Told, TurnTold};
use device_coach::turn::{Heard, Next, Turn};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

use crate::phone::Phone;

// A member of a story, or null where it has none.
pub fn at<'a>(value: &'a Json, path: &str) -> &'a Json {
    path.split('.').fold(value, |value, name| value.get(name).unwrap_or(&Json::Null))
}

pub fn text(value: &Json, path: &str) -> String {
    at(value, path).as_str().unwrap().to_owned()
}

pub fn count(value: &Json, path: &str) -> u64 {
    at(value, path).as_number().unwrap().safe_count().unwrap()
}

fn list(value: &Json, path: &str) -> Vec<Json> {
    at(value, path).as_array().unwrap().to_vec()
}

fn array(values: Vec<Json>) -> Json {
    Json::Array(values.into())
}

fn json_count(count: u64) -> Json {
    Json::Number(Number::count(count))
}

fn op(name: &str) -> ObjectBuilder {
    ObjectBuilder::new().str("op", name)
}

fn pictures(value: &Json, path: &str) -> Vec<Picture> {
    let pictures = list(value, path).into_iter().map(|picture| {
        let media_type = match &*text(&picture, "mediaType") {
            "image/png" => MediaType::Png,
            "image/jpeg" => MediaType::Jpeg,
            other => unreachable!("{other}"),
        };
        let bytes = list(&picture, "bytes").into_iter();
        let bytes: Vec<u8> = bytes
            .map(|byte| u8::try_from(byte.as_number().unwrap().safe_count().unwrap()).unwrap())
            .collect();
        let id = PictureId::new(&text(&picture, "pictureId")).unwrap();
        Picture::new(id, media_type, bytes.into())
    });
    pictures.collect()
}

fn call_json(call: &AbilityCall) -> Json {
    ObjectBuilder::new()
        .str("id", call.id())
        .str("name", call.name())
        .json("input", call.input().json().clone())
        .object()
}

fn end_json(end: &TurnEnd) -> Json {
    ObjectBuilder::new()
        .str("state", end.state().name())
        .str("text", end.text().as_str())
        .bool("truncated", end.is_truncated())
        .str_or_null("code", end.code().map(|code| code.text()))
        .object()
}

// The product of a story, which answers what the story says and keeps what it was asked.
struct StoryProduct {
    story: Json,
    phone: Phone,
    controls: Vec<Json>,
    // What a control made happen, which the turn hears once the call is over.
    happened: Vec<Heard>,
    exists: bool,
    executed: BTreeSet<String>,
    calls: Vec<Json>,
    marks: Vec<Json>,
}

impl StoryProduct {
    fn control(&mut self, checkpoint: &str) {
        let (due, later) =
            self.controls.drain(..).partition(|control| text(control, "at") == checkpoint);
        self.controls = later;

        let due: Vec<Json> = due;
        for control in due {
            match &*text(&control, "action") {
                "stop" => self.happened.push(Heard::Stop),
                "seat" => self.happened.push(Heard::SeatChanges),
                "delete" => self.exists = false,
                // Another device ended the turn, which the writer of the turn does not look at.
                "stale" => {}
                "disconnect" => self.phone.connection.turn_off(),
                "off" => self.phone.consent.turn_off(),
                other => unreachable!("{other}"),
            }
        }
    }

    fn guard(&self) -> Result<(), ProductFailure> {
        self.exists.then_some(()).ok_or(ProductFailure::Gone)
    }

    fn mark(&self, round: Option<&RoundMark>) -> Json {
        let bytes = round.map_or(0, RoundMark::bytes_before);
        ObjectBuilder::new()
            .str("turnId", &text(&self.story, "input.turnId"))
            .str_or_null("callId", round.map(|round| round.call().as_str()))
            .count("textBytesBeforeRound", bytes.try_into().unwrap())
            .object()
    }

    // The code of a story, for as long as the test runs.
    fn refusal(code: &Json) -> Option<AbilityRefusal> {
        code.as_str().map(AbilityRefusal::new)
    }
}

impl TurnRecords for StoryProduct {
    fn open(&mut self) -> Result<OpenedTurn, ProductFailure> {
        self.control("open:beforeCommit");
        self.exists = true;

        let opened = op("open").json("input", at(&self.story, "input").clone());
        self.calls.push(opened.object());
        self.marks.push(self.mark(None));

        let question = Words::new(text(&self.story, "input.question"));
        let context = list(&self.story, "host.open.context").into_iter();
        Ok(OpenedTurn::new(
            Question::new(question, pictures(&self.story, "host.open.pictures")),
            Words::new(text(&self.story, "host.open.history")),
            context.map(|part| Words::new(part.as_str().unwrap().to_owned())).collect(),
        ))
    }

    fn recover(&mut self) -> Result<Option<MarkedTurn>, ProductFailure> {
        let recovery = at(&self.story, "host.recovery").clone();
        if text(&recovery, "state") != "running" {
            return Ok(None);
        }

        self.exists = true;
        let turn = text(&self.story, "input.turnId");
        self.calls.push(op("recover").str("turnId", &turn).object());

        let bytes = count(&recovery, "mark.textBytesBeforeRound").try_into().unwrap();
        let round = at(&recovery, "mark.callId")
            .as_str()
            .map(|call| RoundMark::new(CallId::new(call).unwrap(), bytes));
        Ok(Some(MarkedTurn::new(
            Words::new(text(&recovery, "text")),
            round,
        )))
    }

    fn keep_round(&mut self, round: &RoundMark, words: &Words) -> Result<(), ProductFailure> {
        self.control("beginRound:beforeCommit");
        self.guard()?;

        let mark = self.mark(Some(round));
        let kept = op("beginRound").str("text", words.as_str()).json("mark", mark.clone());
        self.calls.push(kept.object());
        self.marks.push(mark);
        Ok(())
    }

    fn show(&mut self, words: &Words) -> Result<(), ProductFailure> {
        self.control("text:beforeCommit");
        self.guard()?;

        self.calls.push(op("text").str("text", words.as_str()).object());
        Ok(())
    }

    fn end(&mut self, end: &TurnEnd) -> Result<TurnEnd, ProductFailure> {
        self.guard()?;

        self.calls.push(op("end").json("end", end_json(end)).object());
        self.marks.push(Json::Null);
        Ok(end.clone())
    }

    fn withdraw(&mut self, question: &Question) -> Result<DraftRow, ProductFailure> {
        self.guard()?;
        assert_eq!(
            question.words().as_str(),
            text(&self.story, "input.question")
        );

        self.exists = false;
        self.calls.push(op("withdraw").object());
        self.marks.push(Json::Null);
        Ok(DraftRow::new("draft"))
    }
}

impl Abilities for StoryProduct {
    fn check(
        &mut self,
        rule: ProductRule,
        call: &AbilityCall,
    ) -> Result<Option<AbilityRefusal>, ProductFailure> {
        let rule = match rule {
            ProductRule::Seat => "seat",
            ProductRule::Shape => "shape",
            ProductRule::Product => "product",
        };
        let checked = op("check").str("rule", rule).json("call", call_json(call));
        self.calls.push(checked.object());
        self.control(&format!("check:{}:{rule}", call.id()));
        self.guard()?;

        let checks = at(&self.story, "host.checks");
        let refused = checks.get(call.id()).and_then(|rules| rules.get(rule));
        Ok(refused.and_then(StoryProduct::refusal))
    }

    fn run(&mut self, call: &AbilityCall, asked_in: &CallId) -> Result<Ran, ProductFailure> {
        self.control(&format!("execute:{}:beforeCommit", call.id()));
        self.guard()?;

        self.executed.insert(call.id().to_owned());
        let run = op("execute").str("callId", asked_in.as_str()).json("call", call_json(call));
        self.calls.push(run.object());

        let result = match at(&self.story, "host.executions").get(call.id()) {
            None => {
                let value = at(call.input().json(), "value").as_number().unwrap();
                let value = value.safe_integer().unwrap().to_string();
                AbilityResult::Done(Words::new(value))
            }
            Some(result) if at(result, "ok").as_bool().unwrap() => {
                AbilityResult::Done(Words::new(text(result, "content")))
            }
            Some(result) => {
                AbilityResult::Refused(StoryProduct::refusal(at(result, "code")).unwrap())
            }
        };
        Ok(Ran::Answered(result))
    }
}

// The service of a story and the pass it is asked with.
struct StoryService {
    story: Json,
    pass_until: Option<u64>,
    passes: usize,
    pictures: usize,
    exchanges: usize,
    repeats: u64,
    requests: Vec<Json>,
    // The answer under way: the ask it is of, and what is left of it by the number of its exchange.
    stream: Option<(u64, usize, VecDeque<Json>)>,
    model_calls: VecDeque<String>,
}

impl StoryService {
    // None where the answer is a stream, which is heard event by event.
    fn asked(&mut self, number: u64, ask: Ask<'_>, now: &mut u64) -> Option<ServiceHeard> {
        let label = text(&self.story, "profile.label");
        match ask {
            Ask::Pass { is_renewed } => {
                let is_held = self.pass_until.is_some_and(|until| until >= *now + 60_000);
                if is_held && !is_renewed {
                    return Some(ServiceHeard::PassReady);
                }
                Some(self.pass(now))
            }
            Ask::Picture(leaving) => {
                let picture = leaving.picture();
                let bytes = picture.bytes().iter().map(|byte| json_count(u64::from(*byte)));
                let path = format!("/v1/pictures/{}", picture.id().as_str());
                self.request("PUT", &path, array(bytes.collect()));

                let status = list(&self.story, "service.pictures").get(self.pictures).cloned();
                let status = status.map(|status| status.as_number().unwrap().safe_count());
                self.pictures += 1;
                assert!(matches!(status, None | Some(Some(204))));
                Some(ServiceHeard::PictureKept)
            }
            Ask::Words(leaving) => {
                let path = format!("/v1/calls/{}/text?label={label}", leaving.call().as_str());
                let body = Json::parse(leaving.body().as_str().as_bytes()).unwrap();
                self.request("PUT", &path, body);
                self.exchange(number)
            }
            Ask::Answer { call, after } => {
                let after = after.map(|after| format!("?after={after}")).unwrap_or_default();
                let path = format!("/v1/calls/{}/result{after}", call.as_str());
                self.request("GET", &path, Json::Null);
                self.exchange(number)
            }
        }
    }

    fn request(&mut self, method: &str, path: &str, body: Json) {
        let request = ObjectBuilder::new().str("method", method).str("path", path);
        self.requests.push(request.json("body", body).object());
    }

    fn pass(&mut self, now: &mut u64) -> ServiceHeard {
        let passes = list(&self.story, "service.passes");
        let pass = &passes[self.passes.min(passes.len() - 1)];
        self.passes += 1;

        let asked_at = *now;
        if let Some(elapsed) = pass.get("elapsedMs") {
            *now += elapsed.as_number().unwrap().safe_count().unwrap();
        }
        if pass.get("transport").is_some() {
            return ServiceHeard::Lost;
        }
        if let Some(code) = pass.get("code") {
            return ServiceHeard::PassRefused(PassRefusal::new(code.as_str().unwrap()).unwrap());
        }
        self.pass_until = Some(asked_at + count(pass, "expiresIn"));
        ServiceHeard::PassReady
    }

    fn exchange(&mut self, number: u64) -> Option<ServiceHeard> {
        let index = self.exchanges;
        let exchange = list(&self.story, "service.exchanges")[index].clone();
        self.repeats += 1;
        if self.repeats >= count(&exchange, "repeat") {
            self.exchanges += 1;
            self.repeats = 0;
        }

        let is_lost = exchange.get("transport").is_some() || at(&exchange, "http") != &Json::Null;
        if is_lost {
            return Some(ServiceHeard::Lost);
        }
        if let Some(code) = at(&exchange, "refusal.code").as_str() {
            return Some(ServiceHeard::Refused(CallRefusal::new(code).unwrap()));
        }
        self.stream = Some((number, index, list(&exchange, "events").into()));
        None
    }

    fn said(&mut self, event: &Json) -> ServiceEvent {
        let data = at(event, "data");
        let said = match &*text(event, "event") {
            "started" => Said::Started,
            "text" => Said::Text(Words::new(text(data, "delta"))),
            "ended" => {
                let message = at(data, "message").clone();
                let parts = message.get("parts").unwrap().as_array().unwrap().iter();
                let calls = parts.filter_map(|part| part.get("toolCall"));
                self.model_calls = calls.map(|call| text(call, "id")).collect();
                let stop = Stop::new(&text(data, "stop")).unwrap();
                Said::Ended(AnswerEnd::new(stop, WordedJson::new(message)))
            }
            "failed" => Said::Failed(CallFailure::new(&text(data, "code")).unwrap()),
            other => unreachable!("{other}"),
        };
        ServiceEvent::new(count(event, "id"), said)
    }
}

// What is done to a turn beside what its story says, before the so-many-th thing it asks for.
#[derive(Clone, Copy, Debug)]
pub enum Meddling {
    TurnOff,
    Stop,
    ChangeSeat,
}

// A story played to its end over the engine.
pub struct Played {
    // In the form of what the story expects.
    pub trace: Json,
    // Everything that a log could have printed.
    pub printed: String,
    // The paths asked for once something was meddled with.
    pub asked_after: Vec<String>,
    pub things: usize,
}

impl Played {
    pub fn new(story: &Json, meddling: Option<(usize, Meddling)>) -> Played {
        let phone = Phone::new(at(story, "runtime.connected").as_bool().unwrap());
        let calls = list(story, "runtime.callIds").into_iter();
        let calls = calls.map(|call| CallId::new(call.as_str().unwrap()).unwrap()).collect();
        let profile = Arc::new(Profile::new(at(story, "profile")).unwrap());
        let seat = match &*text(story, "input.seat.kind") {
            "anon" => SeatKind::Anon,
            "bound" => SeatKind::Bound,
            other => unreachable!("{other}"),
        };
        let mut now = count(story, "runtime.nowMs");
        let mut turn = match at(story, "host.recovery") {
            Json::Object(_) => Turn::recovered(profile, seat, phone.ports(calls), now),
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::String(_) | Json::Array(_) => {
                Turn::new(profile, seat, phone.ports(calls), now)
            }
        };

        let mut product = StoryProduct {
            story: story.clone(),
            phone: phone.clone(),
            controls: list(story, "controls"),
            happened: Vec::new(),
            exists: false,
            executed: BTreeSet::new(),
            calls: Vec::new(),
            marks: Vec::new(),
        };
        let mut service = StoryService {
            story: story.clone(),
            pass_until: None,
            passes: 0,
            pictures: 0,
            exchanges: 0,
            repeats: 0,
            requests: Vec::new(),
            stream: None,
            model_calls: VecDeque::new(),
        };
        let mut waits = Vec::new();
        let mut told = Vec::new();
        let mut gate_refusals = Vec::new();
        let mut printed = String::new();
        let mut asked_after = Vec::new();
        let mut things = 0;

        let over = loop {
            for heard in product.happened.drain(..) {
                turn.hear(heard, now);
            }
            if let Some((_, meddling)) = meddling.filter(|(before, _)| *before == things) {
                match meddling {
                    Meddling::TurnOff => phone.consent.turn_off(),
                    Meddling::Stop => turn.hear(Heard::Stop, now),
                    Meddling::ChangeSeat => turn.hear(Heard::SeatChanges, now),
                }
            }
            things += 1;

            for telling in turn.take_told() {
                printed += &format!("{telling:?}\n");
                if let Told::Ability { refused, .. } = &telling {
                    let id = service.model_calls.pop_front().unwrap();
                    if let Some(code) = refused.as_ref().filter(|_| !product.executed.contains(&id))
                    {
                        let refusal = ObjectBuilder::new().str("id", &id).str("code", code);
                        gate_refusals.push(refusal.object());
                    }
                }
                told.push(Played::telling(&telling));
            }

            let heard = match turn.next(now) {
                Next::Over(over) => break over.clone(),
                Next::Elsewhere => unreachable!("no ability of a story runs elsewhere"),
                Next::Step(step) => {
                    printed += &format!("{step:?}\n");
                    turn.step(&mut product, now);
                    continue;
                }
                Next::Wait { until } => {
                    let wait = waits.len();
                    waits.push(json_count(until - now));
                    product.control(&format!("wait:{wait}"));
                    if product.happened.is_empty() {
                        now = until;
                        turn.hear(Heard::Clock, now);
                    }
                    continue;
                }
                Next::Ask { number, ask, .. } => {
                    printed += &format!("{ask:?}\n");
                    let is_streaming =
                        service.stream.as_ref().is_some_and(|(of, ..)| *of == number);
                    let answer = match is_streaming {
                        true => None,
                        false => {
                            let requests = service.requests.len();
                            let answer = service.asked(number, ask, &mut now);
                            if meddling.is_some_and(|(before, _)| before < things) {
                                let asked = service.requests[requests..].iter();
                                asked_after.extend(asked.map(|asked| text(asked, "path")));
                            }
                            answer
                        }
                    };
                    let heard = match (answer, &mut service.stream) {
                        (Some(heard), _) => heard,
                        (None, Some((_, exchange, events))) => match events.pop_front() {
                            None => ServiceHeard::Lost,
                            Some(event) => {
                                let id = count(&event, "id");
                                product.control(&format!("event:{exchange}:{id}"));
                                ServiceHeard::Event(service.said(&event))
                            }
                        },
                        (None, None) => unreachable!("an ask is answered or streamed"),
                    };
                    Heard::Service { number, heard }
                }
            };
            for happened in product.happened.drain(..) {
                turn.hear(happened, now);
            }
            printed += &format!("{heard:?}\n");
            turn.hear(heard, now);
        };
        printed += &format!("{over:?}\n");

        let end = match &over {
            TurnOver::Recorded(end)
            | TurnOver::Unrecorded(end)
            | TurnOver::Withdrawn { why: end, .. } => end_json(end),
            TurnOver::Gone => Json::Null,
        };
        let trace = ObjectBuilder::new()
            .json("requests", array(service.requests))
            .json("hostCalls", array(product.calls))
            .json("gateRefusals", array(gate_refusals))
            .json("marks", array(product.marks))
            .json("waitsMs", array(waits))
            .json("telemetry", array(told))
            .json("end", end);
        Played {
            trace: trace.object(),
            printed,
            asked_after,
            things,
        }
    }

    fn telling(told: &Told) -> Json {
        match told {
            Told::Ability { name, refused } => ObjectBuilder::new()
                .str("kind", "ability")
                .str("name", name.as_deref().unwrap_or("unoffered"))
                .str("outcome", if refused.is_some() { "refused" } else { "ok" })
                .str_or_null("code", refused.as_deref())
                .object(),
            Told::Turn(told) => Played::turn_telling(told),
            Told::Fault(fault) => {
                ObjectBuilder::new().str("kind", "failure").str("operation", fault.name()).object()
            }
        }
    }

    fn turn_telling(told: &TurnTold) -> Json {
        ObjectBuilder::new()
            .str("kind", "turn")
            .str("state", told.state().name())
            .str("seat", told.seat().name())
            .str_or_null("code", told.code())
            .count("rounds", told.rounds())
            .count("abilityCalls", told.runs())
            .count("refusals", told.refusals())
            .count("answerBytes", told.answer_bytes().try_into().unwrap())
            .count("durationMs", told.duration_ms())
            .object()
    }
}
