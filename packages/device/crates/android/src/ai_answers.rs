use std::sync::Arc;

use device_account::ai_answers::{AiAnswers, AiAsk, AiChoice, AiFeature, AiUse};
use device_account::ai_exchange::AiRequest;
use device_app::ai_answers::AiStanding;
use device_app::turn::Turn;
use device_kit::service_call::CallFault;
use sync_core::id::AccountId;

use crate::device::Device;
use crate::events::ApiFailure;
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    // The question that a use raises now, or none where it may go on.
    pub fn ai_ask(&self, usage: AiUseIn) -> AiAskTurnOut {
        let (ask, turn) = self.0.ai_ask(usage.into());

        AiAskTurnOut {
            ask: ask.map(AiAskOut::from),
            turn: TurnOut::from(&turn),
        }
    }

    // What a person chose in the question of a use.
    pub fn choose_ai(&self, usage: AiUseIn, choice: AiChoiceIn) -> AiTurnOut {
        let ask = AiAsk::new(usage.into());
        let (standing, turn) = self.0.choose_ai(ask, choice.into());

        AiTurnOut::changed(standing, &turn)
    }

    // A switch turned.
    pub fn answer_ai(&self, feature: AiFeatureIo, is_on: bool) -> AiTurnOut {
        let (standing, turn) = self.0.answer_ai(feature.into(), is_on);

        AiTurnOut::changed(standing, &turn)
    }

    // The answers as they stand. The account's are to be read again.
    pub fn read_ai_answers(&self) -> AiTurnOut {
        let (standing, turn) = self.0.read_ai_answers();

        AiTurnOut::new(standing, |()| (false, None), &turn)
    }

    // What to ask the account's door now, or none.
    pub fn next_ai_request(&self) -> NextAiRequestOut {
        let (request, turn) = self.0.next_ai_request();

        NextAiRequestOut {
            request: request.map(|request| Arc::new(AiAnswersRequest(request))),
            turn: TurnOut::from(&turn),
        }
    }

    // What the door answered, or none of either where no answer came.
    pub fn hear_ai_request(
        &self,
        request: &AiAnswersRequest,
        status: Option<u16>,
        body: Vec<u8>,
    ) -> AiTurnOut {
        let answer = status.map(|status| (status, body.as_slice()));
        let (standing, turn) = self.0.hear_ai_request(&request.0, answer);

        let failure = |fault: Option<CallFault>| fault.map(ApiFailure::from);
        AiTurnOut::new(standing, |fault| (false, failure(fault)), &turn)
    }
}

#[derive(Clone, Copy, uniffi::Enum)]
#[uniffi(name = "AiFeature")]
pub enum AiFeatureIo {
    Coach,
    Talk,
    Echoes,
}

impl AiFeatureIo {
    pub(crate) fn name(self) -> &'static str {
        AiFeature::from(self).name()
    }
}

impl From<AiFeatureIo> for AiFeature {
    fn from(feature: AiFeatureIo) -> Self {
        match feature {
            AiFeatureIo::Coach => AiFeature::Coach,
            AiFeatureIo::Talk => AiFeature::Talk,
            AiFeatureIo::Echoes => AiFeature::Echoes,
        }
    }
}

impl From<AiFeature> for AiFeatureIo {
    fn from(feature: AiFeature) -> Self {
        match feature {
            AiFeature::Coach => AiFeatureIo::Coach,
            AiFeature::Talk => AiFeatureIo::Talk,
            AiFeature::Echoes => AiFeatureIo::Echoes,
        }
    }
}

// What a person does that would use an AI service.
#[derive(uniffi::Enum)]
#[uniffi(name = "AiUse")]
pub enum AiUseIn {
    SendToCoach,
    PressTalk,
    OpenJournal,
}

impl From<AiUseIn> for AiUse {
    fn from(usage: AiUseIn) -> Self {
        match usage {
            AiUseIn::SendToCoach => AiUse::SendToCoach,
            AiUseIn::PressTalk => AiUse::PressTalk,
            AiUseIn::OpenJournal => AiUse::OpenJournal,
        }
    }
}

#[derive(Clone, Copy, uniffi::Enum)]
#[uniffi(name = "AiChoice")]
pub enum AiChoiceIn {
    TurnOn,
    NotNow,
    Dismissed,
    LeaveOff,
}

impl AiChoiceIn {
    pub(crate) fn word(self) -> &'static str {
        match self {
            AiChoiceIn::TurnOn => "turn_on",
            AiChoiceIn::NotNow => "not_now",
            AiChoiceIn::Dismissed => "dismissed",
            AiChoiceIn::LeaveOff => "leave_off",
        }
    }
}

impl From<AiChoiceIn> for AiChoice {
    fn from(choice: AiChoiceIn) -> Self {
        match choice {
            AiChoiceIn::TurnOn => AiChoice::TurnOn,
            AiChoiceIn::NotNow => AiChoice::NotNow,
            AiChoiceIn::Dismissed => AiChoice::Dismissed,
            AiChoiceIn::LeaveOff => AiChoice::LeaveOff,
        }
    }
}

// The question about one feature. One that blocks waits for an answer, and any other can be put off.
#[derive(uniffi::Record)]
#[uniffi(name = "AiAsk")]
pub struct AiAskOut {
    pub feature: AiFeatureIo,
    pub is_blocking: bool,
}

impl From<AiAsk> for AiAskOut {
    fn from(ask: AiAsk) -> Self {
        AiAskOut {
            feature: ask.feature().into(),
            is_blocking: ask.is_blocking(),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "AiAskTurn")]
pub struct AiAskTurnOut {
    pub ask: Option<AiAskOut>,
    pub turn: TurnOut,
}

// Which features are on, and for whom. One that nobody was asked about is off.
#[derive(uniffi::Record)]
#[uniffi(name = "AiAnswers")]
pub struct AiAnswersOut {
    // None while nobody is signed in.
    pub account: Option<String>,
    pub is_coach_on: bool,
    pub is_talk_on: bool,
    pub is_echoes_on: bool,
    // The question that the journal opens with, until it is answered.
    pub journal_ask: Option<AiAskOut>,
}

impl AiAnswersOut {
    fn new(account: Option<&AccountId>, answers: &AiAnswers) -> AiAnswersOut {
        AiAnswersOut {
            account: account.map(|account| account.as_str().to_owned()),
            is_coach_on: answers.is_on(AiFeature::Coach),
            is_talk_on: answers.is_on(AiFeature::Talk),
            is_echoes_on: answers.is_on(AiFeature::Echoes),
            journal_ask: answers.ask(AiUse::OpenJournal).map(AiAskOut::from),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "AiTurn")]
pub struct AiTurnOut {
    // None where the phone's file does not say. What was asked of it did not happen then.
    pub answers: Option<AiAnswersOut>,
    // Whether a person's word changed what stood before.
    pub is_changed: bool,
    // The features whose answer waited for somebody who is signed in no more.
    pub dropped: Vec<AiFeatureIo>,
    // The features whose answer the account will not take.
    pub refused: Vec<AiFeatureIo>,
    // Why the account's door did not do what was asked.
    pub failure: Option<ApiFailure>,
    pub turn: TurnOut,
}

impl AiTurnOut {
    fn new<Came>(
        standing: Option<AiStanding<Came>>,
        said: impl FnOnce(Came) -> (bool, Option<ApiFailure>),
        turn: &Turn,
    ) -> AiTurnOut {
        let turn = TurnOut::from(turn);
        let Some(standing) = standing else {
            return AiTurnOut {
                answers: None,
                is_changed: false,
                dropped: Vec::new(),
                refused: Vec::new(),
                failure: None,
                turn,
            };
        };

        let answers = AiAnswersOut::new(standing.account.as_ref(), &standing.answers);
        let (is_changed, failure) = said(standing.came);
        AiTurnOut {
            answers: Some(answers),
            is_changed,
            dropped: standing.dropped.into_iter().map(AiFeatureIo::from).collect(),
            refused: standing.refused.into_iter().map(AiFeatureIo::from).collect(),
            failure,
            turn,
        }
    }

    fn changed(standing: Option<AiStanding<bool>>, turn: &Turn) -> AiTurnOut {
        AiTurnOut::new(standing, |is_changed| (is_changed, None), turn)
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "NextAiRequest")]
pub struct NextAiRequestOut {
    pub request: Option<Arc<AiAnswersRequest>>,
    pub turn: TurnOut,
}

// One request to the account's door for its answers.
#[derive(uniffi::Object)]
pub struct AiAnswersRequest(AiRequest);

#[uniffi::export]
impl AiAnswersRequest {
    // Whose credential it carries.
    pub fn account(&self) -> String {
        self.0.account().as_str().to_owned()
    }

    pub fn path(&self) -> String {
        self.0.path()
    }

    // What it puts there, or none where it only reads.
    pub fn body(&self) -> Option<String> {
        self.0.body()
    }
}
