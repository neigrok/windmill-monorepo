use std::mem;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use device_kit::errors::StoreError;
use device_kit::service_call::{CallFault, Secret, ServiceAnswer};
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_replica_sqlite::entropy::Entropy;
use sync_replica_sqlite::errors::{CallError, TurnError};

use crate::account_call::OpenedSession;
use crate::phone_file::PhoneFile;

// What is signed: the accounts service's own words, or the phone's where nobody checks the signature. All that Google's services on the phone are asked is said here, as WebAuthn has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyChallenge(Box<str>);

impl KeyChallenge {
    // The site that every key is of, as the accounts service reads it.
    const DOMAIN: &'static str = "windmill.works";

    pub(crate) fn new(text: &str) -> KeyChallenge {
        KeyChallenge(text.into())
    }

    pub(crate) fn drawn(entropy: &dyn Entropy) -> Result<KeyChallenge, StoreError> {
        let Some(drawn) = entropy.draw(32) else {
            let lacking = TurnError::LacksDraws {
                call: "restoreKey",
                draws: 32,
            };
            return Err(StoreError::Call(CallError::Failed(lacking)));
        };

        Ok(KeyChallenge::new(&URL_SAFE_NO_PAD.encode(drawn)))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    // What the key is known by on the phone. It holds nothing but the account's id.
    fn handle(account: &AccountId) -> String {
        URL_SAFE_NO_PAD.encode(account.as_str())
    }

    // To make a key that says whose it is, and never by a name or an address.
    fn creation(&self, account: &AccountId) -> String {
        let site = ObjectBuilder::new().str("id", KeyChallenge::DOMAIN).str("name", "Windmill");
        let user = ObjectBuilder::new()
            .str("id", &KeyChallenge::handle(account))
            .str("name", "Windmill")
            .str("displayName", "Windmill");
        let es256 = ObjectBuilder::new()
            .str("type", "public-key")
            .json("alg", Json::Number(Number::integer(-7)));
        let choice = ObjectBuilder::new()
            .str("residentKey", "required")
            .bool("requireResidentKey", true)
            .str("userVerification", "discouraged");

        let asked = ObjectBuilder::new()
            .str("challenge", self.as_str())
            .json("rp", site.object())
            .json("user", user.object())
            .json("pubKeyCredParams", Json::Array([es256.object()].into()))
            .json("authenticatorSelection", choice.object())
            .str("attestation", "none");
        Canonical::new(&asked.object()).into_string()
    }

    // To sign with the key that is here, whosever it is.
    fn signature(&self) -> String {
        let asked = ObjectBuilder::new()
            .str("challenge", self.as_str())
            .str("rpId", KeyChallenge::DOMAIN)
            .json("allowCredentials", Json::Array([].into()))
            .str("userVerification", "discouraged");

        Canonical::new(&asked.object()).into_string()
    }
}

// What Google's services on the phone answered, whole as the accounts service takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyAnswer {
    body: Secret,
    // Of a key that signed: whose it is, as the phone knows it.
    handle: Option<Secret>,
}

impl KeyAnswer {
    // None of a text that is no answer.
    pub fn parse(text: &str) -> Option<KeyAnswer> {
        let answer = Json::parse(text.as_bytes()).ok()?;
        let said = answer.as_object()?.get("response")?;
        let handle = said.get("userHandle").and_then(Json::as_str).map(Secret::new);

        let body = ObjectBuilder::new().json("answer", answer.clone()).object();
        Some(KeyAnswer {
            body: Secret::new(Canonical::new(&body).as_str()),
            handle,
        })
    }

    pub(crate) fn body(&self) -> &Secret {
        &self.body
    }

    // Whether the key is this account's, or none where the answer does not say whose it is.
    fn is_of(&self, account: &AccountId) -> Option<bool> {
        let handle = self.handle.as_ref()?;

        Some(handle.as_str() == KeyChallenge::handle(account))
    }
}

// What the phone's file holds of the one key that a phone has. It says what has been here, so nobody has to guess it from what is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyNote {
    // No key is here that the phone knows of.
    Nothing,
    // The file was copied from a phone whose key was kept, and no session has been here since.
    CameAlong,
    // A key may be here that no session of this phone stands behind. It opens neither this phone nor one that is set up from it.
    Loose,
    // A key was begun by this challenge, and may be made and may be kept.
    Begun(KeyChallenge),
    // The accounts service keeps the public half beside the session that the account has here.
    Kept(AccountId),
}

impl KeyNote {
    // None of nothing.
    pub(crate) fn to_json(&self) -> Option<Json> {
        let note = ObjectBuilder::new();
        let note = match self {
            KeyNote::Nothing => return None,
            KeyNote::CameAlong => note.str("stage", "came-along"),
            KeyNote::Loose => note.str("stage", "loose"),
            KeyNote::Begun(challenge) => {
                note.str("stage", "begun").str("challenge", challenge.as_str())
            }
            KeyNote::Kept(account) => note.str("stage", "kept").str("account", account.as_str()),
        };

        Some(note.object())
    }

    // What this build cannot read may be of any key, which is let go of or made anew.
    pub(crate) fn parse(note: &[u8]) -> KeyNote {
        let read = || {
            let note = Json::parse(note).ok()?;
            let said = |name: &str| note.get(name)?.as_str();
            match said("stage")? {
                "came-along" => Some(KeyNote::CameAlong),
                "begun" => Some(KeyNote::Begun(KeyChallenge::new(said("challenge")?))),
                "kept" => Some(KeyNote::Kept(AccountId::new(said("account")?).ok()?)),
                _ => None,
            }
        };

        read().unwrap_or(KeyNote::Loose)
    }

    // What it is on a phone that was set up from this one. A key that no session here stood behind may be the one that let this phone in, of a phone before it. Whoever ended the session of this one ended it for every copy of it.
    pub(crate) fn copied(self) -> KeyNote {
        match self {
            KeyNote::Nothing => KeyNote::Nothing,
            KeyNote::CameAlong | KeyNote::Kept(_) => KeyNote::CameAlong,
            KeyNote::Loose | KeyNote::Begun(_) => KeyNote::Loose,
        }
    }

    // What there is to do about it while the account is at rest, of whoever is named here and may have a session. A phone comes in by a key once, before any session has been here. One whose session was refused never does, since its person may have ended it from another phone.
    pub(crate) fn duty(&self, named: Option<&AccountId>, has_session: bool) -> KeyDuty {
        match (named, self) {
            (Some(account), KeyNote::Kept(kept)) if has_session && kept == account => {
                KeyDuty::Rests
            }
            (Some(account), _) if has_session => KeyDuty::Makes(account.clone()),
            (Some(account), KeyNote::CameAlong) => KeyDuty::Opens(account.clone()),
            (Some(_) | None, KeyNote::Nothing) => KeyDuty::Rests,
            (Some(_) | None, KeyNote::Loose | KeyNote::Begun(_) | KeyNote::Kept(_))
            | (None, KeyNote::CameAlong) => KeyDuty::LetsGo,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyDuty {
    Rests,
    Makes(AccountId),
    Opens(AccountId),
    LetsGo,
}

// What the phone does about its key.
#[derive(Debug)]
pub enum KeyTask {
    // For its person's next phone.
    Makes(KeyMaking),
    // By the key that came along from the last phone.
    Opens(RestoreDoor),
    // Google's services forget the key, which no service is asked about. The phone says so by `key_let_go`.
    LetsGo,
}

// A key that is being made, by which the account opens on its person's next phone. The phone has one key at a time, so whatever was noted of the one before was struck out as this one was begun.
#[derive(Debug)]
pub struct KeyMaking {
    account: AccountId,
    challenge: KeyChallenge,
}

impl KeyMaking {
    pub(crate) fn new(account: AccountId, challenge: KeyChallenge) -> KeyMaking {
        KeyMaking { account, challenge }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    // What Google's services make the key of.
    pub fn request(&self) -> String {
        self.challenge.creation(&self.account)
    }

    // What the accounts service answered to the public half, and what of it there is to report. Only a half that it keeps is noted, and only of the key that was begun last: whoever signed in since has another session, and nothing is kept beside that.
    pub fn hear(
        &self,
        phone: &PhoneFile,
        answer: ServiceAnswer<'_>,
    ) -> Result<Option<CallFault>, StoreError> {
        if answer.status() != Some(204) {
            return Ok(Some(answer.fault()));
        }

        if phone.key_note()? == KeyNote::Begun(self.challenge.clone()) {
            phone.keep_key_note(&KeyNote::Kept(self.account.clone()))?;
        }
        Ok(None)
    }
}

// What the phone does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreStep {
    // Signs what nobody checks, which says without any service whether a key is here and whose.
    LooksForKey { request: String },
    AsksChallenge,
    Signs { request: String },
    SendsSignature(KeyAnswer),
    Over(RestoreEnd),
}

// How it ended. No end of it is a word to the person, who can sign in by hand all the while.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreEnd {
    Opened(OpenedSession),
    // The key opens nothing here, and never will.
    Refused,
    // Nothing came of it now, and the next start tries again.
    Nothing,
}

// What the phone does once the way is at its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restored {
    // As by any other door.
    SignsIn(OpenedSession),
    // Nobody waits for the session any more, so the phone ends it.
    EndsSession(OpenedSession),
    Nothing,
}

// The way in for a person whom the phone knows and has no session of, by the key that came along from their last phone. Google's services sign without a word to anybody.
#[derive(Debug)]
pub struct RestoreDoor {
    account: AccountId,
    step: RestoreStep,
    // A challenge that has run out begins the way anew by itself, once.
    has_begun_again: bool,
}

impl RestoreDoor {
    pub(crate) fn new(account: AccountId, own: &KeyChallenge) -> RestoreDoor {
        RestoreDoor {
            account,
            step: RestoreStep::LooksForKey {
                request: own.signature(),
            },
            has_begun_again: false,
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn step(&self) -> &RestoreStep {
        &self.step
    }

    // What the phone does where its person is not to come in by it.
    pub fn unwanted(&self) -> Restored {
        match &self.step {
            RestoreStep::Over(RestoreEnd::Opened(session)) => {
                Restored::EndsSession(session.clone())
            }
            RestoreStep::LooksForKey { .. }
            | RestoreStep::AsksChallenge
            | RestoreStep::Signs { .. }
            | RestoreStep::SendsSignature(_)
            | RestoreStep::Over(RestoreEnd::Refused | RestoreEnd::Nothing) => Restored::Nothing,
        }
    }

    // What the key signed, or none where no key is here or nothing could be signed. A key of somebody else's is never shown to the service.
    pub fn hear_key(&mut self, answer: Option<KeyAnswer>) {
        let is_looking = match &self.step {
            RestoreStep::LooksForKey { .. } => true,
            RestoreStep::Signs { .. } => false,
            RestoreStep::AsksChallenge | RestoreStep::SendsSignature(_) | RestoreStep::Over(_) => {
                return;
            }
        };
        let Some(answer) = answer else {
            self.step = RestoreStep::Over(RestoreEnd::Nothing);
            return;
        };

        self.step = match answer.is_of(&self.account) {
            Some(true) if is_looking => RestoreStep::AsksChallenge,
            Some(true) => RestoreStep::SendsSignature(answer),
            Some(false) => RestoreStep::Over(RestoreEnd::Refused),
            None => RestoreStep::Over(RestoreEnd::Nothing),
        };
    }

    // What the accounts service answered to the call that is out, and what of it there is to report.
    pub fn hear_call(&mut self, answer: ServiceAnswer<'_>) -> Option<CallFault> {
        let next = match &self.step {
            RestoreStep::AsksChallenge => RestoreDoor::read_challenge(answer),
            RestoreStep::SendsSignature(_) => self.read_session(answer),
            RestoreStep::LooksForKey { .. } | RestoreStep::Signs { .. } | RestoreStep::Over(_) => {
                return None;
            }
        };
        if let Some(next) = next {
            self.step = next;
            return None;
        }

        let is_spent = answer.is_refused(410, "restore-challenge-expired");
        self.step = if is_spent && !mem::replace(&mut self.has_begun_again, true) {
            RestoreStep::AsksChallenge
        } else if answer.is_refused(401, "restore-key-refused") {
            RestoreStep::Over(RestoreEnd::Refused)
        } else {
            RestoreStep::Over(RestoreEnd::Nothing)
        };
        Some(answer.fault())
    }

    fn read_challenge(answer: ServiceAnswer<'_>) -> Option<RestoreStep> {
        let minted = answer.done(201)?;
        let challenge = minted.get("challenge")?.as_str().filter(|text| !text.is_empty())?;

        Some(RestoreStep::Signs {
            request: KeyChallenge::new(challenge).signature(),
        })
    }

    // A session of somebody else's in its place is an answer nobody can read.
    fn read_session(&self, answer: ServiceAnswer<'_>) -> Option<RestoreStep> {
        let opened = OpenedSession::parse(&answer.done(200)?)?;
        if opened.person.account() != &self.account {
            return None;
        }

        Some(RestoreStep::Over(RestoreEnd::Opened(opened)))
    }
}

#[cfg(test)]
mod tests {
    use device_kit::service_call::ServiceCall;

    use crate::account_call::AccountCall;

    use super::*;

    fn john() -> AccountId {
        AccountId::new("John Doe").unwrap()
    }

    // What the key of an account signs, as far as the phone reads it.
    fn signed(account: &str) -> Option<KeyAnswer> {
        let handle = URL_SAFE_NO_PAD.encode(account);

        KeyAnswer::parse(&format!(r#"{{"response":{{"userHandle":"{handle}"}}}}"#))
    }

    fn told(call: &ServiceCall) -> String {
        format!("{} {}", call.path(), call.body().unwrap_or_default())
    }

    // Walks as John's phone does: the key here signs whatever it is asked to, and the service gives its answers in their order.
    fn walked(key: Option<KeyAnswer>, answers: &[(u16, &str)]) -> String {
        let mut door = RestoreDoor::new(john(), &KeyChallenge::new("own-words"));
        let mut told_so_far = Vec::new();
        let mut answers = answers.iter();

        loop {
            let call = match door.step().clone() {
                RestoreStep::LooksForKey { request } | RestoreStep::Signs { request } => {
                    told_so_far.push(format!("key {request}"));
                    door.hear_key(key.clone());
                    continue;
                }
                RestoreStep::AsksChallenge => AccountCall::MintRestoreChallenge,
                RestoreStep::SendsSignature(signed) => AccountCall::SendRestoreSignature(signed),
                RestoreStep::Over(end) => {
                    told_so_far.push(format!("{end:?}"));
                    return told_so_far.join("\n");
                }
            };

            let answer = answers.next().map(|(status, body)| (*status, body.as_bytes()));
            let fault = door.hear_call(ServiceAnswer::new(answer));
            let fault = fault.map_or(String::new(), |fault| format!(" {fault:?}"));
            told_so_far.push(format!("{}{fault}", told(&call.request())));
        }
    }

    // How it ends where the service answers so to the signature.
    fn end(status: u16, body: &str) -> String {
        let minted = (201, r#"{"challenge":"first-words"}"#);
        let walked = walked(signed("John Doe"), &[minted, (status, body)]);

        walked.lines().last().unwrap().to_owned()
    }

    #[test]
    fn a_key_is_made_of_the_account_alone_and_kept_as_google_answered() {
        let making = KeyMaking::new(john(), KeyChallenge::new("own-words"));
        let expected = concat!(
            r#"{"attestation":"none","#,
            r#""authenticatorSelection":{"requireResidentKey":true,"residentKey":"required","userVerification":"discouraged"},"#,
            r#""challenge":"own-words","pubKeyCredParams":[{"alg":-7,"type":"public-key"}],"#,
            r#""rp":{"id":"windmill.works","name":"Windmill"},"#,
            r#""user":{"displayName":"Windmill","id":"Sm9obiBEb2U","name":"Windmill"}}"#,
        );
        assert_eq!(making.request(), expected);

        let made = r#"{"id":"first-key","response":{"attestationObject":"o2M","transports":[]},"clientExtensionResults":{}}"#;
        let call = AccountCall::KeepRestoreKey(KeyAnswer::parse(made).unwrap());
        let kept = r#"/v1/me/restore-key {"answer":{"clientExtensionResults":{},"id":"first-key","response":{"attestationObject":"o2M","transports":[]}}}"#;
        assert_eq!(told(&call.request()), kept);

        assert_eq!(
            ["", "cleared", "[]", "{}"].map(KeyAnswer::parse),
            [None, None, None, None]
        );
    }

    #[test]
    fn a_person_comes_in_by_their_key_once_the_phone_knows_that_it_is_theirs() {
        let walked = walked(
            signed("John Doe"),
            &[
                (201, r#"{"challenge":"first-words","expiresAt":900000}"#),
                (
                    200,
                    r#"{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"first-token"}"#,
                ),
            ],
        );

        let expected = [
            r#"key {"allowCredentials":[],"challenge":"own-words","rpId":"windmill.works","userVerification":"discouraged"}"#,
            "/v1/auth/restore/challenge ",
            r#"key {"allowCredentials":[],"challenge":"first-words","rpId":"windmill.works","userVerification":"discouraged"}"#,
            r#"/v1/auth/restore {"answer":{"response":{"userHandle":"Sm9obiBEb2U"}}}"#,
            "Opened(OpenedSession { person: Person, credential: Secret })",
        ];
        assert_eq!(walked, expected.join("\n"));
    }

    // What the phone's own words were signed with says it all, so no service hears of any of these.
    #[test]
    fn a_key_of_somebody_else_is_refused_here_and_no_service_is_asked_without_one() {
        let unsaid = KeyAnswer::parse(r#"{"response":{"userHandle":null}}"#);
        assert!(unsaid.is_some());

        let ends = [signed("Jane Doe"), unsaid, None].map(|key| {
            let walked = walked(key, &[]);
            let (looked, end) = walked.split_once('\n').unwrap();
            assert!(looked.starts_with("key "));
            end.to_owned()
        });
        assert_eq!(ends, ["Refused", "Nothing", "Nothing"]);
    }

    #[test]
    fn a_challenge_that_ran_out_is_asked_for_once_more_and_not_twice() {
        let spent = (
            410,
            r#"{"code":"restore-challenge-expired","error":"ask again"}"#,
        );
        let walked = walked(
            signed("John Doe"),
            &[
                (201, r#"{"challenge":"first-words"}"#),
                spent,
                (201, r#"{"challenge":"second-words"}"#),
                spent,
            ],
        );

        let asked = walked.lines().filter(|line| !line.starts_with("key "));
        let sent =
            r#"/v1/auth/restore {"answer":{"response":{"userHandle":"Sm9obiBEb2U"}}} Refused"#;
        let expected = [
            "/v1/auth/restore/challenge ",
            sent,
            "/v1/auth/restore/challenge ",
            sent,
            "Nothing",
        ];
        assert_eq!(asked.collect::<Vec<&str>>(), expected);
    }

    // Only the service's own word about the key ends it. Whatever else goes wrong may go right in the next start.
    #[test]
    fn a_key_that_the_service_refuses_is_over_and_any_other_is_tried_again() {
        let coded = |code: &str| format!(r#"{{"code":"{code}","error":"John Doe"}}"#);

        assert_eq!(end(401, &coded("restore-key-refused")), "Refused");
        assert_eq!(end(403, &coded("restore-key-refused")), "Nothing");
        assert_eq!(end(401, &coded("unauthenticated")), "Nothing");
        assert_eq!(end(404, &coded("restore-keys-unset")), "Nothing");
        assert_eq!(end(429, &coded("rate_limited")), "Nothing");
        assert_eq!(end(503, "<html>"), "Nothing");
        assert_eq!(end(200, "<html>"), "Nothing");

        // Nor does anybody come in as somebody else.
        let jane = r#"{"user":{"id":"Jane Doe","email":"jane@example.com","name":"Jane"},"session":"another-token"}"#;
        assert_eq!(end(200, jane), "Nothing");

        let unreached = walked(signed("John Doe"), &[]);
        let unreached: Vec<&str> = unreached.lines().skip(1).collect();
        let door = "/v1/auth/restore/challenge";
        assert_eq!(unreached, [&format!("{door}  NoAnswer"), "Nothing"]);
        let unread = walked(signed("John Doe"), &[(201, r#"{"challenge":""}"#)]);
        let unread: Vec<&str> = unread.lines().skip(1).collect();
        assert_eq!(unread, [&format!("{door}  Unreadable"), "Nothing"]);
    }

    // What the phone does about its key, with a session and without one, and what the same key is to its next phone.
    #[test]
    fn a_key_opens_only_a_phone_where_no_session_has_been() {
        let begun = KeyNote::Begun(KeyChallenge::new("own-words"));
        let jane = AccountId::new("Jane Doe").unwrap();
        let notes = [
            KeyNote::Nothing,
            KeyNote::CameAlong,
            KeyNote::Loose,
            begun,
            KeyNote::Kept(john()),
            KeyNote::Kept(jane),
        ];

        let rows = notes.map(|note| {
            let duties = [(true, true), (true, false), (false, false)].map(|(is_named, has)| {
                let john = john();
                let duty = note.duty(is_named.then_some(&john), has);
                match duty {
                    KeyDuty::Rests => "rests",
                    KeyDuty::Makes(_) => "makes",
                    KeyDuty::Opens(_) => "opens",
                    KeyDuty::LetsGo => "lets go",
                }
            });
            (duties, note.copied())
        });
        let expected = [
            (["makes", "rests", "rests"], KeyNote::Nothing),
            (["makes", "opens", "lets go"], KeyNote::CameAlong),
            (["makes", "lets go", "lets go"], KeyNote::Loose),
            (["makes", "lets go", "lets go"], KeyNote::Loose),
            (["rests", "lets go", "lets go"], KeyNote::CameAlong),
            (["makes", "lets go", "lets go"], KeyNote::CameAlong),
        ];
        assert_eq!(rows, expected);
    }

    #[test]
    fn a_word_that_nobody_waits_for_changes_nothing() {
        let mut door = RestoreDoor::new(john(), &KeyChallenge::new("own-words"));
        let looking = door.step().clone();
        assert_eq!(door.hear_call(ServiceAnswer::new(Some((201, b"{}")))), None);
        assert_eq!(door.step(), &looking);

        door.hear_key(signed("John Doe"));
        door.hear_key(None);
        assert_eq!(door.step(), &RestoreStep::AsksChallenge);
    }
}
