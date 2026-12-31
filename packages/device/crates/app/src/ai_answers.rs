use std::sync::PoisonError;

use device_account::ai_answers::{AiAnswers, AiAsk, AiChoice, AiFeature, AiUse, Chosen};
use device_account::ai_exchange::{AiExchange, AiRequest};
use device_account::phone_file::PhoneFile;
use device_kit::day::EpochMillis;
use device_kit::errors::StoreError;
use device_kit::service_call::CallFault;
use sync_core::id::AccountId;

use crate::device::Device;
use crate::report::{CallName, Cause, Report};
use crate::turn::Turn;

// The answers as they stand after a call, and what the call let go of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiStanding<Came> {
    // Whose the answers are, or none while nobody is signed in.
    pub account: Option<AccountId>,
    pub answers: AiAnswers,
    // The features whose answer waited for somebody who is signed in no more.
    pub dropped: Vec<AiFeature>,
    // The features whose answer the account will not take.
    pub refused: Vec<AiFeature>,
    pub came: Came,
}

// Whether Coach, Talk and Echoes may use an AI service. Where the phone's file does not say, no call here does, and nothing may.
impl Device {
    // The question a use raises now, or none where it goes on. Where the answers cannot be read it is raised.
    pub fn ai_ask(&self, usage: AiUse) -> (Option<AiAsk>, Turn) {
        let (copy, turn) = self.phone.ask(CallName::new("ai.ask"), PhoneFile::ai_copy);
        let answers = copy.map(|copy| copy.answers()).unwrap_or_default();

        (answers.ask(usage), turn)
    }

    // A choice in a question. It answers as `answer_ai` does, and one that puts the question off changes nothing.
    pub fn choose_ai(&self, ask: AiAsk, choice: AiChoice) -> (Option<AiStanding<bool>>, Turn) {
        let call = CallName::new("ai.choose");

        match ask.chosen(choice) {
            Chosen::Answers { is_on } => self.answer_ai(ask.feature(), is_on),
            Chosen::PutsOff => self.with_ai_answers(call, |_, _| Ok(false)),
            Chosen::NotOffered => {
                let told = Report::new(call, Cause::word("ai.choice_not_offered"));
                (None, Turn::default().with_report(told))
            }
        }
    }

    // The account or the network is there, perhaps again, so the account's answers are read anew.
    pub fn read_ai_answers(&self) -> (Option<AiStanding<()>>, Turn) {
        self.with_ai_answers(CallName::new("ai.read_answers"), |exchange, _| {
            exchange.read_again();
            Ok(())
        })
    }

    // Whether the answer changes what stood before. Where it cannot be kept nothing comes back, and the feature stays as it was.
    pub fn answer_ai(&self, feature: AiFeature, is_on: bool) -> (Option<AiStanding<bool>>, Turn) {
        let now = EpochMillis::new(i64::try_from(self.clock.now().wall()).unwrap_or(i64::MAX));

        self.with_ai_answers(CallName::new("ai.answer"), |exchange, phone| {
            exchange.answer(phone, feature, is_on, now)
        })
    }

    // What to ask the account's door now, or none until there is a reason.
    pub fn next_ai_request(&self) -> (Option<AiRequest>, Turn) {
        let exchange = self.ai.lock().unwrap_or_else(PoisonError::into_inner);
        let (request, turn) =
            self.phone.ask(CallName::new("ai.next"), |phone| exchange.next(phone));

        (request.flatten(), turn)
    }

    // What the door answered, or none where no answer came.
    pub fn hear_ai_request(
        &self,
        request: &AiRequest,
        answer: Option<(u16, &[u8])>,
    ) -> (Option<AiStanding<Option<CallFault>>>, Turn) {
        self.with_ai_answers(CallName::new("ai.hear"), |exchange, phone| {
            exchange.hear(phone, request, answer)
        })
    }

    fn with_ai_answers<Came>(
        &self,
        call: CallName,
        change: impl FnOnce(&mut AiExchange, &PhoneFile) -> Result<Came, StoreError>,
    ) -> (Option<AiStanding<Came>>, Turn) {
        let mut exchange = self.ai.lock().unwrap_or_else(PoisonError::into_inner);

        self.phone.ask(call, |phone| {
            let came = change(&mut exchange, phone)?;
            Ok(AiStanding {
                account: phone.ai_account()?,
                answers: phone.ai_copy()?.answers(),
                dropped: exchange.take_dropped(),
                refused: exchange.refused_features(phone)?,
                came,
            })
        })
    }
}
