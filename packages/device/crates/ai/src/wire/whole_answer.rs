use sync_core::json::Json;

use crate::live::LiveResult;
use crate::refusals::CallRefusal;
use crate::wire::allowance::Allowance;
use crate::wire::answer::CallAnswer;
use crate::wire::live::LastMessage;

// Why an answer does not say what was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerFault {
    Refused(CallRefusal),
    Unreadable,
    // Something between the phone and the service gave it in the service's place, or none came.
    Lost,
}

// An answer that is read once all of it is there: its status and its body.
#[derive(Clone, Copy)]
pub struct WholeAnswer<'a> {
    status: u16,
    body: &'a [u8],
}

impl<'a> WholeAnswer<'a> {
    pub const LONGEST: u64 = 1024 * 1024;

    pub fn new(status: u16, body: &'a [u8]) -> WholeAnswer<'a> {
        WholeAnswer { status, body }
    }

    pub fn allowance(self) -> Result<Allowance, AnswerFault> {
        Allowance::parse(&self.done()?).ok_or(AnswerFault::Unreadable)
    }

    // The words of a live call that was cut off are asked for by its name.
    pub fn live_result(self) -> Result<LiveResult, AnswerFault> {
        let message = match self.done() {
            Ok(message) => message,
            Err(AnswerFault::Refused(CallRefusal::Conflict)) => return Ok(LiveResult::Open),
            Err(AnswerFault::Refused(CallRefusal::ResultGone)) => return Ok(LiveResult::Gone),
            Err(AnswerFault::Refused(CallRefusal::CallUnknown)) => return Ok(LiveResult::Unknown),
            Err(fault) => return Err(fault),
        };

        let last = LastMessage::new(&message).ok_or(AnswerFault::Unreadable)?;
        Ok(LiveResult::Words(last.into_words()))
    }

    fn done(self) -> Result<Json, AnswerFault> {
        match self.status {
            200 => Json::parse(self.body).map_err(|_| AnswerFault::Unreadable),
            201..=399 => Err(AnswerFault::Unreadable),
            _ => {
                let refused = CallAnswer::refusal(self.status, self.body);

                Err(refused.map_or(AnswerFault::Lost, |(refusal, _)| {
                    AnswerFault::Refused(refusal)
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_core::jcs::Canonical;

    use super::*;

    fn wire() -> Json {
        let wire = include_str!("../../../../../api-contract/ai/wire/fixtures.json");
        Json::parse(wire.as_bytes()).unwrap()
    }

    #[test]
    fn a_live_call_that_was_cut_off_is_answered_with_its_words_or_with_why_there_are_none() {
        let wire = wire();
        let mut told = Vec::new();

        for (name, ending) in
            wire.get("liveTerminals").unwrap().as_object().unwrap().members().iter()
        {
            let body = Canonical::new(ending).into_string();
            let result = WholeAnswer::new(200, body.as_bytes()).live_result();
            let LiveResult::Words(words) = result.unwrap() else {
                panic!("{name} has no words");
            };
            assert_eq!(
                Some(words.as_str()),
                ending.get("text").unwrap().as_str(),
                "{name}"
            );
        }

        for refusal in CallRefusal::ALL {
            let body = format!(r#"{{"allowance":null,"code":"{}"}}"#, refusal.code());
            let answer = WholeAnswer::new(refusal.status(), body.as_bytes());
            match answer.live_result() {
                Ok(result) => told.push((refusal.code(), result)),
                Err(fault) => assert_eq!(fault, AnswerFault::Refused(refusal)),
            }
        }
        assert_eq!(
            told,
            [
                ("call_unknown", LiveResult::Unknown),
                ("conflict", LiveResult::Open),
                ("result_gone", LiveResult::Gone),
            ]
        );
    }

    #[test]
    fn an_allowance_is_read_of_the_service_s_own_answer_alone() {
        let allowance = Canonical::new(wire().get("allowance").unwrap()).into_string();
        let read = |status: u16, body: &str| WholeAnswer::new(status, body.as_bytes()).allowance();

        assert!(read(200, &allowance).is_ok());
        let faults = [
            read(200, "{}"),
            read(200, "<html>"),
            read(204, ""),
            read(302, &allowance),
            read(502, "<html>"),
            read(429, r#"{"allowance":null,"code":"busy"}"#),
            read(503, r#"{"allowance":null,"code":"busy"}"#),
        ];
        let unreadable = Err(AnswerFault::Unreadable);
        assert_eq!(
            faults,
            [
                unreadable,
                unreadable,
                unreadable,
                unreadable,
                Err(AnswerFault::Lost),
                Err(AnswerFault::Lost),
                Err(AnswerFault::Refused(CallRefusal::Busy)),
            ]
        );
    }
}
