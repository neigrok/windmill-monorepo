use std::mem;

use sync_core::id::AccountId;
use sync_core::json::Json;

use crate::account_call::{AccountAnswer, CallFault, ProviderRefusal, Secret};

// What a person wants of Google.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoogleWish {
    SignIn,
    // A second door to the account that is signed in.
    Add,
}

// The session that Google opened, for whose account the phone keeps its credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedSession {
    pub account: AccountId,
    pub credential: Secret,
    pub name: String,
    pub email: String,
}

// How it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoogleEnd {
    SignedIn(OpenedSession),
    Added,
    // The person closed Google's sheet.
    Closed,
    Refused(ProviderRefusal),
}

// What the phone does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoogleStep {
    // Of the account service.
    AsksNonce,
    // Google's own sheet, with a nonce of ours that goes to Google exactly as it is.
    ShowsSheet { nonce: String },
    SendsStatement(Secret),
    Over(GoogleEnd),
}

// What came of Google's sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SheetAnswer {
    Statement(Secret),
    Closed,
    // The phone has no Google account or no Google services, or the sheet failed.
    Failed,
}

// The way through Google's door: a nonce of the account service's, Google's sheet with it, and the statement of who the person is, which the service takes once.
#[derive(Debug)]
pub struct GoogleDoor {
    wish: GoogleWish,
    step: GoogleStep,
    // A nonce that has run out begins the way anew by itself, once.
    has_begun_again: bool,
}

impl GoogleDoor {
    pub fn new(wish: GoogleWish) -> GoogleDoor {
        GoogleDoor {
            wish,
            step: GoogleStep::AsksNonce,
            has_begun_again: false,
        }
    }

    pub fn step(&self) -> &GoogleStep {
        &self.step
    }

    // What came of Google's sheet. It is heard only while the sheet is what the phone does.
    pub fn hear_sheet(&mut self, answer: SheetAnswer) {
        let GoogleStep::ShowsSheet { .. } = self.step else {
            return;
        };

        self.step = match answer {
            SheetAnswer::Statement(statement) => GoogleStep::SendsStatement(statement),
            SheetAnswer::Closed => GoogleStep::Over(GoogleEnd::Closed),
            SheetAnswer::Failed => {
                GoogleStep::Over(GoogleEnd::Refused(ProviderRefusal::ProviderFailed))
            }
        };
    }

    // What the account service answered to the call that is out, and what of it there is to report.
    pub fn hear_call(&mut self, answer: AccountAnswer<'_>) -> Option<CallFault> {
        let next = match &self.step {
            GoogleStep::AsksNonce => GoogleDoor::read_nonce(answer),
            GoogleStep::SendsStatement(_) => self.read_end(answer).map(GoogleStep::Over),
            GoogleStep::ShowsSheet { .. } | GoogleStep::Over(_) => return None,
        };
        if let Some(next) = next {
            self.step = next;
            return None;
        }

        let is_spent = answer.is_refused(410, "google-nonce-expired");
        self.step = if is_spent && !mem::replace(&mut self.has_begun_again, true) {
            GoogleStep::AsksNonce
        } else {
            GoogleStep::Over(GoogleEnd::Refused(self.refusal(answer)))
        };
        Some(answer.fault())
    }

    fn read_nonce(answer: AccountAnswer<'_>) -> Option<GoogleStep> {
        let minted = answer.done(201)?;
        let nonce = minted.get("nonce")?.as_str().filter(|nonce| !nonce.is_empty())?;

        Some(GoogleStep::ShowsSheet {
            nonce: nonce.to_owned(),
        })
    }

    // Whoever adds a door stays who they are: only an answer that says the door was added is one, and a session in its place cannot be read.
    fn read_end(&self, answer: AccountAnswer<'_>) -> Option<GoogleEnd> {
        let opened = answer.done(200)?;
        match self.wish {
            GoogleWish::SignIn => OpenedSession::parse(&opened).map(GoogleEnd::SignedIn),
            GoogleWish::Add => {
                let is_added = opened.get("attached").and_then(Json::as_bool) == Some(true);
                is_added.then_some(GoogleEnd::Added)
            }
        }
    }

    // Two refusals are a 401, and only one of them is about the session.
    fn refusal(&self, answer: AccountAnswer<'_>) -> ProviderRefusal {
        if let Some(common) = answer.common_refusal() {
            return common;
        }
        if answer.is_refused(409, "identity-taken") {
            return ProviderRefusal::OpensAnother;
        }

        match self.wish {
            GoogleWish::Add if answer.is_refused(401, "unauthenticated") => {
                ProviderRefusal::SignedOut
            }
            GoogleWish::Add | GoogleWish::SignIn => ProviderRefusal::ProviderFailed,
        }
    }
}

impl OpenedSession {
    // Some accounts have no name.
    fn parse(opened: &Json) -> Option<OpenedSession> {
        let user = opened.get("user")?;
        let shown = |name: &str| user.get(name).and_then(Json::as_str).unwrap_or_default();
        let credential = opened.get("session")?.as_str().filter(|session| !session.is_empty())?;

        Some(OpenedSession {
            account: AccountId::new(user.get("id")?.as_str()?).ok()?,
            credential: Secret::new(credential),
            name: shown("name").to_owned(),
            email: shown("email").to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::account_call::AccountCall;

    use super::*;

    // Walks as a phone does: the service gives its answers in their order, and Google's sheet a statement each time it is shown.
    fn walked(wish: GoogleWish, answers: &[(u16, &str)]) -> String {
        let mut door = GoogleDoor::new(wish);
        let mut told = Vec::new();
        let mut answers = answers.iter();

        loop {
            let call = match door.step().clone() {
                GoogleStep::AsksNonce => AccountCall::MintGoogleNonce,
                GoogleStep::SendsStatement(statement) => {
                    AccountCall::SendGoogleStatement(statement)
                }
                GoogleStep::ShowsSheet { nonce } => {
                    told.push(format!("sheet {nonce}"));
                    let statement = Secret::new(&format!("\"John Doe\" by {nonce}"));
                    door.hear_sheet(SheetAnswer::Statement(statement));
                    continue;
                }
                GoogleStep::Over(end) => {
                    told.push(format!("{end:?}"));
                    return told.join("\n");
                }
            };

            let answer = answers.next().map(|(status, body)| (*status, body.as_bytes()));
            let fault = door.hear_call(AccountAnswer::new(answer));
            let fault = fault.map_or(String::new(), |fault| format!(" {fault:?}"));
            told.push(format!(
                "{} {}{fault}",
                call.path(),
                call.body().unwrap_or_default()
            ));
        }
    }

    // How it ends where the service answers so to the statement.
    fn end(wish: GoogleWish, status: u16, body: &str) -> String {
        let minted = (201, r#"{"nonce":"first-nonce","expiresAt":900000}"#);
        let walked = walked(wish, &[minted, (status, body)]);

        walked.lines().last().unwrap().to_owned()
    }

    #[test]
    fn a_person_signs_in_with_the_statement_that_google_made_of_our_nonce() {
        let walked = walked(
            GoogleWish::SignIn,
            &[
                (201, r#"{"nonce":"first-nonce","expiresAt":900000}"#),
                (
                    200,
                    r#"{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"first-token","created":true,"privateEmail":false}"#,
                ),
            ],
        );

        let expected = [
            "/v1/auth/google/nonce ",
            "sheet first-nonce",
            r#"/v1/auth/google/native {"identityToken":"\"John Doe\" by first-nonce"}"#,
            r#"SignedIn(OpenedSession { account: AccountId("John Doe"), credential: Secret, name: "John", email: "john@example.com" })"#,
        ];
        assert_eq!(walked, expected.join("\n"));
    }

    #[test]
    fn a_door_is_added_where_the_answer_says_so_and_never_by_another_session() {
        let user = r#""user":{"id":"Jane Doe","email":"jane@example.com","name":"Jane"}"#;
        let added = format!(r#"{{{user},"attached":true}}"#);
        let not_added = format!(r#"{{{user},"attached":false}}"#);
        let opened = format!(r#"{{{user},"session":"another-token","created":true}}"#);

        let ends = [&added, &not_added, &opened].map(|body| end(GoogleWish::Add, 200, body));
        let unread = "Refused(ProviderFailed)";
        assert_eq!(ends, ["Added", unread, unread]);

        // Nor does whoever signs in take a door for a session.
        assert_eq!(end(GoogleWish::SignIn, 200, &added), unread);
    }

    #[test]
    fn a_nonce_that_ran_out_shows_the_sheet_once_more_and_not_twice() {
        let spent = (
            410,
            r#"{"code":"google-nonce-expired","error":"ask again"}"#,
        );
        let walked = walked(
            GoogleWish::Add,
            &[
                (201, r#"{"nonce":"first-nonce"}"#),
                spent,
                (201, r#"{"nonce":"second-nonce"}"#),
                spent,
            ],
        );

        let expected = [
            "/v1/auth/google/nonce ",
            "sheet first-nonce",
            r#"/v1/auth/google/native {"identityToken":"\"John Doe\" by first-nonce"} Refused"#,
            "/v1/auth/google/nonce ",
            "sheet second-nonce",
            r#"/v1/auth/google/native {"identityToken":"\"John Doe\" by second-nonce"} Refused"#,
            "Refused(ProviderFailed)",
        ];
        assert_eq!(walked, expected.join("\n"));
    }

    #[test]
    fn each_refusal_is_told_for_what_it_is() {
        let coded = |code: &str| format!(r#"{{"code":"{code}","error":"John Doe"}}"#);
        let ended = |status: u16, code: &str| end(GoogleWish::Add, status, &coded(code));

        assert_eq!(ended(409, "identity-taken"), "Refused(OpensAnother)");
        assert_eq!(ended(401, "unauthenticated"), "Refused(SignedOut)");
        assert_eq!(ended(401, "google-failed"), "Refused(ProviderFailed)");
        assert_eq!(ended(403, "unauthenticated"), "Refused(ProviderFailed)");
        assert_eq!(ended(503, "account-erasing"), "Refused(NotNow)");
        assert_eq!(ended(426, "update-required"), "Refused(NewerAppAlone)");
        assert_eq!(
            end(GoogleWish::Add, 404, "<html>"),
            "Refused(ProviderFailed)"
        );

        // Whoever signs in sent no credential, so none has ended.
        let signing_in = end(GoogleWish::SignIn, 401, &coded("unauthenticated"));
        assert_eq!(signing_in, "Refused(ProviderFailed)");
    }

    #[test]
    fn nothing_is_shown_of_google_where_no_nonce_came() {
        let first = |answers: &[(u16, &str)]| walked(GoogleWish::SignIn, answers);

        let door = "/v1/auth/google/nonce ";
        assert_eq!(first(&[]), format!("{door} NoAnswer\nRefused(NoAnswer)"));
        let missing = first(&[(404, r#"{"error":"no Google sign-in"}"#)]);
        assert_eq!(missing, format!("{door} Refused\nRefused(ProviderFailed)"));
        let unread = format!("{door} Unreadable\nRefused(ProviderFailed)");
        assert_eq!(first(&[(201, r#"{"nonce":""}"#)]), unread);
        assert_eq!(first(&[(201, "<html>")]), unread);
    }

    #[test]
    fn a_sheet_that_was_closed_or_failed_sends_nothing() {
        let mut sheets = [SheetAnswer::Closed, SheetAnswer::Failed].map(|answer| {
            let mut door = GoogleDoor::new(GoogleWish::SignIn);
            door.hear_sheet(SheetAnswer::Statement(Secret::new("too early")));
            assert_eq!(door.step(), &GoogleStep::AsksNonce);

            door.hear_call(AccountAnswer::new(Some((
                201,
                br#"{"nonce":"first-nonce"}"#,
            ))));
            door.hear_sheet(answer);
            door
        });

        let ends = sheets.each_mut().map(|door| {
            let late = door.hear_call(AccountAnswer::new(Some((200, b"{}"))));
            (door.step().clone(), late)
        });
        let refused = GoogleEnd::Refused(ProviderRefusal::ProviderFailed);
        assert_eq!(
            ends,
            [
                (GoogleStep::Over(GoogleEnd::Closed), None),
                (GoogleStep::Over(refused), None),
            ]
        );
    }
}
