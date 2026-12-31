use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use device_account::event_queue::Event;
use device_ai::ids::CallId;
use device_ai::passes::PassSeat;
use device_ai::words::Words;
use device_app::coach_turn::{self, CoachAsk, CoachProduct};
use device_app::device::Device as AppDevice;
use device_app::report::Report;
use device_app::turn::Lane;
use device_coach::call::{AbilityCall, AbilityRefusal, AbilityResult};
use device_coach::end::TurnEnd;
use device_coach::product::{
    Abilities, DraftRow, MarkedTurn, OpenedTurn, ProductFailure, ProductRule, Question, Ran,
    RoundMark, TurnRecords,
};
use device_coach::profile::Profile;
use device_coach::told::Told;
use device_gym::coach::link_call::LinkCall;
use device_kit::service_call::CallFault;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach_turn::CoachTurn;
use crate::device::Device;
use crate::turn::FailureOut;

// A chat of one question, in a file of its own beside the stores: the smallest product a turn can have.
#[derive(uniffi::Object)]
pub struct ProbeCoach(ChatFile);

#[uniffi::export]
impl ProbeCoach {
    #[uniffi::constructor]
    pub fn new(folder: String) -> ProbeCoach {
        ProbeCoach(ChatFile(Path::new(&folder).join("probe_chat.json")))
    }

    // What stands in the field from now on, beside the chat as it is. Answers whether it was written.
    pub fn type_question(&self, words: String) -> Result<bool, FailureOut> {
        FailureOut::or_read("probe.type_question", || {
            self.0.read().is_ok_and(|chat| {
                let typed = ProbeChat {
                    draft: Some(words),
                    ..chat
                };
                self.0.write(&typed).is_ok()
            })
        })
    }

    pub fn chat(&self) -> Result<ProbeChat, FailureOut> {
        FailureOut::or_read("probe.chat", || self.0.read().unwrap_or_default())
    }

    pub fn ask(
        &self,
        device: Arc<Device>,
        account: Option<String>,
    ) -> Result<Option<Arc<CoachTurn>>, FailureOut> {
        FailureOut::or_read("probe.ask", || {
            self.begin(&device, account, AppDevice::ask_coach)
        })
    }

    pub fn take_up(
        &self,
        device: Arc<Device>,
        account: Option<String>,
    ) -> Result<Option<Arc<CoachTurn>>, FailureOut> {
        FailureOut::or_read("probe.take_up", || {
            self.begin(&device, account, AppDevice::take_up_coach)
        })
    }
}

impl ProbeCoach {
    const PROFILE: &str = r#"{
        "name": "probe.coach", "version": 1, "label": "probe", "system": ["Be useful."], "model": "small", "effort": "low",
        "output": { "maxTokens": 100, "minTokens": null },
        "limits": { "modelCalls": 3, "abilityCalls": 4, "writes": 4 },
        "firstContent": { "historyPrefix": "", "contextPrefix": "", "questionPrefix": "", "emptyQuestion": "Look." },
        "tools": [{ "name": "write", "description": "write", "input": {}, "countsAsWrite": true }],
        "groups": [], "refusals": {}
    }"#;

    fn begin(
        &self,
        device: &Device,
        account: Option<String>,
        begin: fn(&AppDevice, CoachAsk) -> Option<Arc<coach_turn::CoachTurn>>,
    ) -> Option<Arc<CoachTurn>> {
        let profile = Json::parse(ProbeCoach::PROFILE.as_bytes()).ok()?;
        let profile = Arc::new(Profile::new(&profile).ok()?);
        let seat = match account {
            None => PassSeat::Installation,
            Some(account) => PassSeat::Account(AccountId::new(&account).ok()?),
        };

        let ask = CoachAsk::new(Box::new(self.0.clone()), profile, seat);
        begin(&device.0, ask).map(|turn| Arc::new(CoachTurn(turn)))
    }
}

// The whole chat, as it stands on the disk.
#[derive(Clone, Default, uniffi::Record)]
pub struct ProbeChat {
    pub draft: Option<String>,
    pub question: Option<String>,
    pub answer: String,
    // `running`, or how it ended, or none before a question was sent.
    pub state: Option<String>,
    pub call: Option<String>,
    pub bytes_before: u64,
    // How often the ability ran.
    pub runs: u64,
}

impl ProbeChat {
    fn parse(chat: &Json) -> Option<ProbeChat> {
        let text = |name: &str| chat.get(name)?.as_str().map(str::to_owned);
        let count = |name: &str| chat.get(name)?.as_number()?.safe_count();

        Some(ProbeChat {
            draft: text("draft"),
            question: text("question"),
            answer: text("answer")?,
            state: text("state"),
            call: text("call"),
            bytes_before: count("bytesBefore")?,
            runs: count("runs")?,
        })
    }

    fn json(&self) -> Json {
        ObjectBuilder::new()
            .str_or_null("draft", self.draft.as_deref())
            .str_or_null("question", self.question.as_deref())
            .str("answer", &self.answer)
            .str_or_null("state", self.state.as_deref())
            .str_or_null("call", self.call.as_deref())
            .count("bytesBefore", self.bytes_before)
            .count("runs", self.runs)
            .object()
    }
}

#[derive(Clone)]
struct ChatFile(PathBuf);

impl ChatFile {
    fn read(&self) -> Result<ProbeChat, ProductFailure> {
        let bytes = match fs::read(&self.0) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(ProbeChat::default());
            }
            Err(_) => return Err(ProductFailure::Fault),
        };
        let chat = Json::parse(&bytes).map_err(|_| ProductFailure::Fault)?;

        ProbeChat::parse(&chat).ok_or(ProductFailure::Fault)
    }

    // Whole or not at all, as a store's commit is.
    fn write(&self, chat: &ProbeChat) -> Result<(), ProductFailure> {
        let written = || -> io::Result<()> {
            let unfinished = self.0.with_extension("new");
            let mut file = File::create(&unfinished)?;
            file.write_all(Canonical::new(&chat.json()).into_string().as_bytes())?;
            file.sync_all()?;
            fs::rename(&unfinished, &self.0)
        };

        written().map_err(|_| ProductFailure::Fault)
    }
}

impl CoachProduct for ChatFile {
    // The one that is no gym, so that tests see two products on the phone's one line.
    fn lane(&self) -> Lane {
        Lane::Roadmap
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

    fn hear_told(&mut self, _: &Told) -> Option<Event> {
        None
    }

    fn take_reports(&mut self) -> Vec<Report> {
        vec![]
    }

    fn sweep_pictures(&mut self) {}

    // Its one ability asks no service.
    fn link_call(&self) -> Option<&LinkCall> {
        None
    }

    fn hear_link(&mut self, _: Result<Json, CallFault>) -> Result<Ran, ProductFailure> {
        Err(ProductFailure::Fault)
    }
}

impl TurnRecords for ChatFile {
    fn open(&mut self) -> Result<OpenedTurn, ProductFailure> {
        let question = self.read()?.draft.ok_or(ProductFailure::Gone)?;
        self.write(&ProbeChat {
            question: Some(question.clone()),
            state: Some("running".to_owned()),
            ..ProbeChat::default()
        })?;

        let question = Question::new(Words::new(question), vec![]);
        Ok(OpenedTurn::new(question, Words::default(), vec![]))
    }

    fn recover(&mut self) -> Result<Option<MarkedTurn>, ProductFailure> {
        let chat = self.read()?;
        if chat.state.as_deref() != Some("running") {
            return Ok(None);
        }

        let bytes = usize::try_from(chat.bytes_before).map_err(|_| ProductFailure::Fault)?;
        let call = chat.call.and_then(|call| CallId::new(&call));
        let round = call.map(|call| RoundMark::new(call, bytes));
        Ok(Some(MarkedTurn::new(Words::new(chat.answer), round)))
    }

    fn keep_round(&mut self, round: &RoundMark, text: &Words) -> Result<(), ProductFailure> {
        self.write(&ProbeChat {
            answer: text.as_str().to_owned(),
            call: Some(round.call().as_str().to_owned()),
            bytes_before: round.bytes_before() as u64,
            ..self.read()?
        })
    }

    fn show(&mut self, text: &Words) -> Result<(), ProductFailure> {
        self.write(&ProbeChat {
            answer: text.as_str().to_owned(),
            ..self.read()?
        })
    }

    fn end(&mut self, end: &TurnEnd) -> Result<TurnEnd, ProductFailure> {
        self.write(&ProbeChat {
            answer: end.text().as_str().to_owned(),
            state: Some(end.state().name().to_owned()),
            ..self.read()?
        })?;

        Ok(end.clone())
    }

    fn withdraw(&mut self, question: &Question) -> Result<DraftRow, ProductFailure> {
        self.write(&ProbeChat {
            draft: Some(question.words().as_str().to_owned()),
            ..ProbeChat::default()
        })?;

        Ok(DraftRow::new("draft"))
    }
}

impl Abilities for ChatFile {
    fn check(
        &mut self,
        _: ProductRule,
        _: &AbilityCall,
    ) -> Result<Option<AbilityRefusal>, ProductFailure> {
        Ok(None)
    }

    fn run(&mut self, _: &AbilityCall, _: &CallId) -> Result<Ran, ProductFailure> {
        let chat = self.read()?;
        self.write(&ProbeChat {
            runs: chat.runs + 1,
            ..chat
        })?;

        let made = AbilityResult::Done(Words::new("made".to_owned()));
        Ok(Ran::Answered(made))
    }
}
