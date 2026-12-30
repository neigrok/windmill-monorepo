use crate::account::AccountId;
use crate::telemetry::SessionKey;

// What a person wrote to us from an app, signed in or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feedback {
    session: Option<SessionKey>,
    account: Option<AccountId>,
    message: String,
    email: Option<String>,
    context: Option<String>,
}

impl Feedback {
    // A report on an answer of Coach's brings the question and the answer with it.
    const COACH_ANSWER: &str = "coach-answer";
    const MOST_BYTES: usize = 2_000;
    const MOST_COACH_ANSWER_BYTES: usize = 32 * 1024;
    const MOST_BESIDE_BYTES: usize = 200;

    // Where it was written says how much may be said.
    pub fn most_bytes(context: Option<&str>) -> usize {
        if context == Some(Self::COACH_ANSWER) {
            return Self::MOST_COACH_ANSWER_BYTES;
        }
        Self::MOST_BYTES
    }

    // None where it says nothing, or more than it may.
    pub fn new(
        session: Option<SessionKey>,
        account: Option<AccountId>,
        message: &str,
        email: Option<&str>,
        context: Option<&str>,
    ) -> Option<Self> {
        // The database takes no such character in a text.
        let message = message.trim().replace('\0', "");
        let is_whole = (1..=Self::most_bytes(context)).contains(&message.len());
        let beside = |text: Option<&str>| {
            let text = text?.replace('\0', "");
            let text = &text[..text.floor_char_boundary(Self::MOST_BESIDE_BYTES)];
            (!text.is_empty()).then(|| text.to_owned())
        };

        is_whole.then(|| Self {
            session,
            account,
            message,
            email: beside(email),
            context: beside(context),
        })
    }

    pub fn session(&self) -> Option<&SessionKey> {
        self.session.as_ref()
    }

    pub fn account(&self) -> Option<AccountId> {
        self.account
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn email(&self) -> Option<&str> {
        self.email.as_deref()
    }

    pub fn context(&self) -> Option<&str> {
        self.context.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_report_on_coachs_answer_may_be_long() {
        let written = |message: &str, context: Option<&str>| {
            Feedback::new(None, None, message, None, context).map(|feedback| feedback.message.len())
        };

        assert_eq!(written(&"a".repeat(2_000), Some("settings")), Some(2_000));
        assert_eq!(written(&"a".repeat(2_001), Some("settings")), None);
        assert_eq!(
            written(&"a".repeat(32_768), Some("coach-answer")),
            Some(32_768)
        );
        assert_eq!(written(&"a".repeat(32_769), Some("coach-answer")), None);
        assert_eq!(written(" \n\0", None), None);
    }

    #[test]
    fn what_stands_beside_a_message_is_cut_between_letters() {
        let feedback = Feedback::new(
            None,
            None,
            "A test message",
            Some(""),
            Some(&"é".repeat(150)),
        );

        let feedback = feedback.unwrap();
        assert_eq!(
            (
                feedback.email(),
                feedback.context().unwrap().chars().count()
            ),
            (None, 100)
        );
    }
}
