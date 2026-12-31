use std::collections::{BTreeSet, VecDeque};
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard};

use device_account::event_queue::Event;
use device_ai::doors::{DoorAnswer, DoorFault};
use device_ai::ids::{CallId, PictureId};
use device_ai::passes::{PassDesk, PassNumber, PassSeat, PassUse};
use device_ai::refusals::CallRefusal;
use device_ai::service::{MediaType, Picture};
use device_ai::wire::request::Method;
use device_ai::words::Words;
use device_app::coach_turn::{CoachAsk, CoachProduct, CoachTurn, TurnNext};
use device_app::report::Report;
use device_app::service_line::SentCall;
use device_app::turn::{self as app, Lane};
use device_coach::call::{AbilityCall, AbilityRefusal, AbilityResult};
use device_coach::end::{EndCode, TurnEnd, TurnOver};
use device_coach::product::{
    Abilities, DraftRow, MarkedTurn, OpenedTurn, ProductFailure, ProductRule, Question, Ran,
    RoundMark, TurnRecords,
};
use device_coach::profile::Profile;
use device_coach::told::{Told, TurnTold};
use device_gym::coach::link_call::LinkCall;
use device_kit::service_call::CallFault;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

use crate::phone::Phone;
use crate::wire::{self, PlayedClock, Reply};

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
struct StoryDesk {
    story: Json,
    phone: Phone,
    controls: Vec<Json>,
    // What a control made happen, which the turn hears once the call is over.
    happened: Vec<Meddling>,
    exists: bool,
    executed: BTreeSet<String>,
    calls: Vec<Json>,
    marks: Vec<Json>,
    // The abilities the model asked for and nothing was told of yet.
    model_calls: VecDeque<String>,
    gate_refusals: Vec<Json>,
    told: Vec<Json>,
    printed: String,
    sweeps: usize,
}

impl StoryDesk {
    fn control(&mut self, checkpoint: &str) {
        let (due, later) =
            self.controls.drain(..).partition(|control| text(control, "at") == checkpoint);
        self.controls = later;

        let due: Vec<Json> = due;
        for control in due {
            match &*text(&control, "action") {
                "stop" => self.happened.push(Meddling::Stop),
                "seat" => self.happened.push(Meddling::ChangeSeat),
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
}

#[derive(Clone)]
struct StoryProduct(Arc<Mutex<StoryDesk>>);

impl StoryProduct {
    fn desk(&self) -> MutexGuard<'_, StoryDesk> {
        self.0.lock().unwrap()
    }

    // The code of a story, for as long as the test runs.
    fn refusal(code: &Json) -> Option<AbilityRefusal> {
        code.as_str().map(AbilityRefusal::new)
    }
}

impl CoachProduct for StoryProduct {
    fn lane(&self) -> Lane {
        Lane::Gym
    }

    fn is_kicked(&self) -> bool {
        false
    }

    fn conversation(&self) -> Option<&str> {
        None
    }

    fn take_change(&mut self) -> bool {
        false
    }

    fn text_writes(&self) -> u32 {
        0
    }

    fn hear_told(&mut self, told: &Told) -> Option<Event> {
        let mut desk = self.desk();
        desk.printed += &format!("{told:?}\n");
        if let Told::Ability { refused, .. } = told {
            let id = desk.model_calls.pop_front().unwrap();
            if let Some(code) = refused.as_ref().filter(|_| !desk.executed.contains(&id)) {
                let refusal = ObjectBuilder::new().str("id", &id).str("code", code);
                desk.gate_refusals.push(refusal.object());
            }
        }
        desk.told.push(Played::telling(told));
        None
    }

    fn take_reports(&mut self) -> Vec<Report> {
        vec![]
    }

    fn sweep_pictures(&mut self) {
        self.desk().sweeps += 1;
    }

    fn link_call(&self) -> Option<&LinkCall> {
        None
    }

    fn hear_link(&mut self, _: Result<Json, CallFault>) -> Result<Ran, ProductFailure> {
        unreachable!("none of its abilities asks a service")
    }
}

impl TurnRecords for StoryProduct {
    fn open(&mut self) -> Result<OpenedTurn, ProductFailure> {
        let mut desk = self.desk();
        desk.control("open:beforeCommit");
        desk.exists = true;

        let opened = op("open").json("input", at(&desk.story, "input").clone());
        desk.calls.push(opened.object());
        let mark = desk.mark(None);
        desk.marks.push(mark);

        let question = Words::new(text(&desk.story, "input.question"));
        let context = list(&desk.story, "host.open.context").into_iter();
        Ok(OpenedTurn::new(
            Question::new(question, pictures(&desk.story, "host.open.pictures")),
            Words::new(text(&desk.story, "host.open.history")),
            context.map(|part| Words::new(part.as_str().unwrap().to_owned())).collect(),
        ))
    }

    fn recover(&mut self) -> Result<Option<MarkedTurn>, ProductFailure> {
        let mut desk = self.desk();
        let recovery = at(&desk.story, "host.recovery").clone();
        if text(&recovery, "state") != "running" {
            return Ok(None);
        }

        desk.exists = true;
        let turn = text(&desk.story, "input.turnId");
        desk.calls.push(op("recover").str("turnId", &turn).object());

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
        let mut desk = self.desk();
        desk.control("beginRound:beforeCommit");
        desk.guard()?;

        let mark = desk.mark(Some(round));
        let kept = op("beginRound").str("text", words.as_str()).json("mark", mark.clone());
        desk.calls.push(kept.object());
        desk.marks.push(mark);
        Ok(())
    }

    fn show(&mut self, words: &Words) -> Result<(), ProductFailure> {
        let mut desk = self.desk();
        desk.control("text:beforeCommit");
        desk.guard()?;

        desk.calls.push(op("text").str("text", words.as_str()).object());
        Ok(())
    }

    fn end(&mut self, end: &TurnEnd) -> Result<TurnEnd, ProductFailure> {
        let mut desk = self.desk();
        desk.guard()?;

        desk.calls.push(op("end").json("end", end_json(end)).object());
        desk.marks.push(Json::Null);
        Ok(end.clone())
    }

    fn withdraw(&mut self, question: &Question) -> Result<DraftRow, ProductFailure> {
        let mut desk = self.desk();
        desk.guard()?;
        assert_eq!(
            question.words().as_str(),
            text(&desk.story, "input.question")
        );

        desk.exists = false;
        desk.calls.push(op("withdraw").object());
        desk.marks.push(Json::Null);
        Ok(DraftRow::new("draft"))
    }
}

impl Abilities for StoryProduct {
    fn check(
        &mut self,
        rule: ProductRule,
        call: &AbilityCall,
    ) -> Result<Option<AbilityRefusal>, ProductFailure> {
        let mut desk = self.desk();
        let rule = match rule {
            ProductRule::Seat => "seat",
            ProductRule::Shape => "shape",
            ProductRule::Product => "product",
        };
        let checked = op("check").str("rule", rule).json("call", call_json(call));
        desk.calls.push(checked.object());
        desk.control(&format!("check:{}:{rule}", call.id()));
        desk.guard()?;

        let checks = at(&desk.story, "host.checks");
        let refused = checks.get(call.id()).and_then(|rules| rules.get(rule));
        Ok(refused.and_then(StoryProduct::refusal))
    }

    fn run(&mut self, call: &AbilityCall, asked_in: &CallId) -> Result<Ran, ProductFailure> {
        let mut desk = self.desk();
        desk.control(&format!("execute:{}:beforeCommit", call.id()));
        desk.guard()?;

        desk.executed.insert(call.id().to_owned());
        let run = op("execute").str("callId", asked_in.as_str()).json("call", call_json(call));
        desk.calls.push(run.object());

        let result = match at(&desk.story, "host.executions").get(call.id()) {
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

// The service of a story and the door its passes come from.
struct StoryService {
    story: Json,
    door: Arc<Mutex<PassDesk>>,
    passes: usize,
    pictures: usize,
    exchanges: usize,
    repeats: u64,
    requests: Vec<Json>,
}

impl StoryService {
    fn pass(
        &mut self,
        usage: &PassUse,
        expired: Option<PassNumber>,
        clock: &PlayedClock,
    ) -> Result<PassNumber, DoorFault> {
        let mut door = self.door.lock().unwrap();
        if let Some(serving) = door.serving(usage, expired, clock.mono()) {
            return Ok(serving.number());
        }

        let asked = door.ask(usage.clone(), clock.mono());
        let passes = list(&self.story, "service.passes");
        let pass = &passes[self.passes.min(passes.len() - 1)];
        self.passes += 1;
        if let Some(elapsed) = pass.get("elapsedMs") {
            clock.goes_on(elapsed.as_number().unwrap().safe_count().unwrap());
        }
        if pass.get("transport").is_some() {
            return Err(DoorFault::Lost);
        }

        let status = pass.get("status").map_or(200, |status| {
            status.as_number().unwrap().safe_count().unwrap().try_into().unwrap()
        });
        let body = Canonical::new(pass).into_string();
        let signed = door.signed(&asked, DoorAnswer::new(status, body.as_bytes()));
        signed.map(|pass| pass.number())
    }

    // What is answered, with the number of the exchange that the events belong to.
    fn answer(&mut self, sent: &SentCall) -> (usize, Reply) {
        let is_picture = sent.path().starts_with("/v1/pictures/");
        let (method, body) = match (sent.method(), is_picture) {
            (Method::Get, _) => ("GET", Json::Null),
            (Method::Put, false) => ("PUT", Json::parse(sent.body()).unwrap()),
            (Method::Put, true) => {
                let bytes = sent.body().iter().map(|byte| json_count(u64::from(*byte)));
                ("PUT", array(bytes.collect()))
            }
        };
        let request = ObjectBuilder::new().str("method", method).str("path", sent.path());
        self.requests.push(request.json("body", body).object());

        if is_picture {
            let status = list(&self.story, "service.pictures").get(self.pictures).cloned();
            let status = status.map(|status| status.as_number().unwrap().safe_count());
            self.pictures += 1;
            assert!(matches!(status, None | Some(Some(204))));
            return (0, Reply::Kept);
        }
        self.exchange()
    }

    fn exchange(&mut self) -> (usize, Reply) {
        let index = self.exchanges;
        let exchange = list(&self.story, "service.exchanges")[index].clone();
        self.repeats += 1;
        if self.repeats >= count(&exchange, "repeat") {
            self.exchanges += 1;
            self.repeats = 0;
        }

        if exchange.get("transport").is_some() {
            return (index, Reply::Nothing);
        }
        if let Some(http) = exchange.get("http") {
            return (
                index,
                Reply::Proxy(count(http, "status").try_into().unwrap()),
            );
        }
        if let Some(code) = at(&exchange, "refusal.code").as_str() {
            return (index, Reply::Refused(CallRefusal::new(code).unwrap()));
        }
        let events = list(&exchange, "events");
        let events = events.iter().map(|event| {
            Reply::event(count(event, "id"), &text(event, "event"), at(event, "data"))
        });
        (index, Reply::Events(events.collect()))
    }
}

// What is done to a turn beside what its story says, before the so-many-th thing it asks for.
#[derive(Clone, Copy, Debug)]
pub enum Meddling {
    TurnOff,
    Stop,
    ChangeSeat,
    // The next picture leaves, and nothing comes back.
    LosePicture,
}

// A story played to its end, as a phone carries a turn.
pub struct Played {
    // In the form of what the story expects.
    pub trace: Json,
    // Everything that a log could have printed.
    pub printed: String,
    // The paths asked for once something was meddled with.
    pub asked_after: Vec<String>,
    pub things: usize,
}

// A story under way.
struct Playing {
    turn: CoachTurn,
    product: StoryProduct,
    phone: Phone,
    clock: PlayedClock,
    meddling: Option<(usize, Meddling)>,
    things: usize,
    loses_picture: bool,
}

impl Playing {
    // Before each thing the turn asks for or hears, whatever is to happen to it does.
    fn go_on(&mut self) {
        let happened = mem::take(&mut self.product.desk().happened);
        for meddling in happened {
            self.meddle(meddling);
        }
        if let Some((_, meddling)) = self.meddling.filter(|(before, _)| *before == self.things) {
            self.meddle(meddling);
        }
        self.things += 1;
    }

    fn meddle(&mut self, meddling: Meddling) {
        match meddling {
            Meddling::TurnOff => self.phone.consent.turn_off(),
            Meddling::Stop => self.heard(&self.turn.stop()),
            Meddling::ChangeSeat => self.heard(&self.turn.change_seat()),
            Meddling::LosePicture => self.loses_picture = true,
        }
    }

    fn heard(&self, turned: &app::Turn) {
        self.product.desk().printed += &format!("{turned:?}\n");
    }

    fn hear_reply(&mut self, exchange: usize, reply: Reply) {
        let is_told_by_event = matches!(reply, Reply::Events(_));
        for bytes in reply.begin(&self.turn) {
            if is_told_by_event {
                self.hear_event(exchange, &bytes);
            }

            let (is_over, turned) = wire::hear(&self.turn, &bytes);
            turned.iter().for_each(|turned| self.heard(turned));
            if is_over {
                return;
            }
            self.go_on();
        }
        self.heard(&self.turn.end_answer());
    }

    fn hear_event(&mut self, exchange: usize, bytes: &[u8]) {
        let event = str::from_utf8(bytes).unwrap();
        let id = event.lines().next().unwrap().strip_prefix("id: ").unwrap();
        let data = event.lines().find_map(|line| line.strip_prefix("data: ")).unwrap();
        let data = Json::parse(data.as_bytes()).unwrap();

        let mut desk = self.product.desk();
        desk.control(&format!("event:{exchange}:{id}"));
        if let Some(message) = data.get("message") {
            let parts = list(message, "parts");
            let calls = parts.iter().filter_map(|part| part.get("toolCall"));
            desk.model_calls = calls.map(|call| text(call, "id")).collect();
        }
        drop(desk);

        let happened = mem::take(&mut self.product.desk().happened);
        happened.into_iter().for_each(|meddling| self.meddle(meddling));
    }
}

impl Played {
    pub fn new(story: &Json, meddling: Option<(usize, Meddling)>) -> Played {
        let phone = Phone::new(at(story, "runtime.connected").as_bool().unwrap());
        let calls = list(story, "runtime.callIds").into_iter();
        let calls = calls.map(|call| CallId::new(call.as_str().unwrap()).unwrap()).collect();
        let profile = Arc::new(Profile::new(at(story, "profile")).unwrap());
        let seat = match &*text(story, "input.seat.kind") {
            "anon" => PassSeat::Installation,
            "bound" => PassSeat::Account(AccountId::new("John Doe").unwrap()),
            other => unreachable!("{other}"),
        };
        let clock = PlayedClock::new(count(story, "runtime.nowMs"));
        let begin = match at(story, "host.recovery") {
            Json::Object(_) => CoachTurn::taking_up,
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::String(_) | Json::Array(_) => {
                CoachTurn::new
            }
        };

        let product = StoryProduct(Arc::new(Mutex::new(StoryDesk {
            story: story.clone(),
            phone: phone.clone(),
            controls: list(story, "controls"),
            happened: Vec::new(),
            exists: false,
            executed: BTreeSet::new(),
            calls: Vec::new(),
            marks: Vec::new(),
            model_calls: VecDeque::new(),
            gate_refusals: Vec::new(),
            told: Vec::new(),
            printed: String::new(),
            sweeps: 0,
        })));
        let passes = Arc::new(Mutex::new(PassDesk::new()));
        let mut service = StoryService {
            story: story.clone(),
            door: Arc::clone(&passes),
            passes: 0,
            pictures: 0,
            exchanges: 0,
            repeats: 0,
            requests: Vec::new(),
        };
        let ask = CoachAsk::new(Box::new(product.clone()), profile, seat);
        let mut playing = Playing {
            turn: begin(ask, phone.ports(calls), passes, Box::new(clock.clone())),
            product: product.clone(),
            phone,
            clock,
            meddling,
            things: 0,
            loses_picture: false,
        };

        let mut waits = Vec::new();
        let mut asked_after = Vec::new();
        let over = loop {
            playing.go_on();
            let (next, left) = playing.turn.next();
            match next {
                TurnNext::Over(over) => break over,
                TurnNext::Steps => {
                    let turned = playing.turn.step();
                    playing.heard(&turned);
                }
                TurnNext::Asks(_) => unreachable!("none of its abilities asks a service"),
                TurnNext::Waits => {
                    let wait = waits.len();
                    waits.push(json_count(left));
                    product.desk().control(&format!("wait:{wait}"));
                    if product.desk().happened.is_empty() {
                        playing.clock.goes_on(left);
                        playing.heard(&playing.turn.wake());
                    }
                }
                TurnNext::NeedsPass { expired } => {
                    let found = service.pass(playing.turn.usage(), expired, &playing.clock);
                    playing.heard(&playing.turn.hear_pass(found));
                }
                TurnNext::Sends(sent) => {
                    if meddling.is_some_and(|(before, _)| before < playing.things) {
                        asked_after.push(sent.path().to_owned());
                    }
                    let (exchange, reply) = service.answer(&sent);
                    if playing.loses_picture && matches!(reply, Reply::Kept) {
                        playing.clock.goes_on(left);
                        playing.heard(&playing.turn.wake());
                    } else {
                        playing.hear_reply(exchange, reply);
                    }
                }
            }
        };

        let end = match &over {
            TurnOver::Recorded(end)
            | TurnOver::Unrecorded(end)
            | TurnOver::Withdrawn { why: end, .. } => end_json(end),
            TurnOver::Gone => Json::Null,
        };
        let mut desk = product.desk();
        let trace = ObjectBuilder::new()
            .json("requests", array(service.requests))
            .json("hostCalls", array(mem::take(&mut desk.calls)))
            .json("gateRefusals", array(mem::take(&mut desk.gate_refusals)))
            .json("marks", array(mem::take(&mut desk.marks)))
            .json("waitsMs", array(waits))
            .json("telemetry", array(mem::take(&mut desk.told)))
            .json("end", end);
        Played {
            trace: trace.object(),
            printed: format!("{}{over:?}\n", desk.printed),
            asked_after,
            things: playing.things,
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
            .str_or_null("code", told.code().map(EndCode::text))
            .count("rounds", told.rounds())
            .count("abilityCalls", told.runs())
            .count("refusals", told.refusals())
            .count("answerBytes", told.answer_bytes().try_into().unwrap())
            .count("durationMs", told.duration_ms())
            .object()
    }
}
