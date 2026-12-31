use std::collections::VecDeque;

use device_kit::service_call::{CallFault, Secret, ServiceAnswer};
use sync_core::digest::RowHash;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica_sqlite::entropy::Entropy;

use crate::account_call::{AccountCall, OpenedSession, ProviderRefusal};
use crate::sign_in_methods::SignInMethods;

// What a person wanted as they went to Apple, which is what the sheet says where it comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppleWish {
    KeepPages,
    KeepLog,
    KeepRoutines,
    PickUp,
    // What a press of Talk needs.
    Talk,
    ShareRoadmap,
    ForkRoadmap,
    OpenRoadmap,
    BlockPerson,
    // The account is paused, and asks for its person again.
    SignInAgain,
    // A second door to the account that is signed in.
    Add,
}

// How far the walk has come. Each stage is on the phone before what follows it is done.
#[derive(Clone, Debug, PartialEq, Eq)]
enum WalkStage {
    // At Apple's page.
    Away,
    // The link came with this code, which the service takes once.
    Back { code: Secret },
    // The service knows nobody by this Apple Account, and holds it for whoever brings the ticket.
    Asking { ticket: Secret },
}

// Why Apple's page led back without a code. Any app may say so, and only a code with its verifier ends the walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkHint {
    Cancelled,
    Failed,
    Expired,
}

// Why a question about somebody Apple named has no answer yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestionRefusal {
    WrongCode,
    TooManyCodes,
    // Nobody has an account at that address.
    NoAccount,
    Provider(ProviderRefusal),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppleEnd {
    SignedIn(OpenedSession),
    Added,
    // The service held the Apple Account for as long as it does, and nothing was made.
    Expired,
    Refused(ProviderRefusal),
    // Somebody else is signed in than when the walk began.
    Dropped,
}

// What the phone does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppleStep {
    // Writes the attempt over the one before it, where no backup sees it.
    KeepsAttempt,
    OpensBrowser { path: String },
    AwaitsLink { hint: Option<WalkHint> },
    Calls(AccountCall),
    // Asks whose account it is: a new one, or one that a mail proves.
    AsksWhose { refusal: Option<QuestionRefusal> },
    // It could not be done now, and the attempt stays for another try.
    Rests(ProviderRefusal),
    // Forgets the attempt. Of a session it is forgotten in the write that keeps the credential.
    Over(AppleEnd),
}

// The way through Apple's door, which leads out of the app into a browser and back by a link. The process may die at any step of it, so what the next one takes up is an attempt that was written before.
#[derive(Debug)]
pub struct AppleWalk {
    verifier: Secret,
    began_at: u64,
    // Whoever was signed in as it began.
    seat: Option<AccountId>,
    wish: AppleWish,
    stage: WalkStage,
    step: AppleStep,
    hint: Option<WalkHint>,
    // How many codes the walk took up.
    tried: u64,
    // Codes that came while another was on its way, in their order. Any app may bring one, so none takes the place of another.
    later_codes: VecDeque<Secret>,
    has_opened: bool,
}

impl AppleWalk {
    // How long the service holds what it knows of a walk. Here it only clears away what nobody came back for: the phone's clock may be set, so whether a code is late is for the service to say.
    const HELD_FOR: u64 = 15 * 60 * 1000;

    // A walk has one code of its own. More are a stranger's, whom neither the service nor the person is to wait on without end.
    const MOST_CODES: u64 = 8;

    // None where the phone has no random bytes to give.
    pub fn new(
        wish: AppleWish,
        seat: Option<AccountId>,
        entropy: &dyn Entropy,
        now: u64,
    ) -> Option<AppleWalk> {
        let drawn = entropy.draw(32)?;
        let verifier: String = drawn.iter().map(|byte| format!("{byte:02x}")).collect();

        Some(AppleWalk {
            verifier: Secret::new(&verifier),
            began_at: now,
            seat,
            wish,
            stage: WalkStage::Away,
            step: AppleStep::KeepsAttempt,
            hint: None,
            tried: 0,
            later_codes: VecDeque::new(),
            has_opened: false,
        })
    }

    // The walk that another process began, at the step it had come to, with the link that may have started this one. None where there is nothing to go on with: nobody came back in time, or somebody else is signed in.
    pub fn resumed(
        attempt: &Secret,
        seat: Option<&AccountId>,
        link: Option<&str>,
        now: u64,
    ) -> Option<AppleWalk> {
        let mut walk = AppleWalk::parse(attempt)?;
        if walk.seat.as_ref() != seat {
            return None;
        }

        // A clock that was set back lets no attempt live on. A code that came just now is late only by the service's word.
        let has_code = link.is_some_and(|link| walk.hear_link(link, seat));
        let is_over = now.abs_diff(walk.began_at) > AppleWalk::HELD_FOR;

        (has_code || !is_over).then_some(walk)
    }

    pub fn step(&self) -> &AppleStep {
        &self.step
    }

    pub fn wish(&self) -> AppleWish {
        self.wish
    }

    // The attempt as it is written, for `resumed`.
    pub fn attempt(&self) -> Secret {
        let attempt = ObjectBuilder::new()
            .str("verifier", self.verifier.as_str())
            .count("beganAt", self.began_at)
            .count("tried", self.tried)
            .str("wish", self.wish.word());
        let attempt = match &self.seat {
            Some(account) => attempt.str("account", account.as_str()),
            None => attempt,
        };
        let attempt = match &self.stage {
            WalkStage::Away => attempt,
            WalkStage::Back { code } => attempt.str("code", code.as_str()),
            WalkStage::Asking { ticket } => attempt.str("ticket", ticket.as_str()),
        };

        Secret::new(Canonical::new(&attempt.object()).as_str())
    }

    // Whether the attempt is on the disk now. What was not written is not gone on with.
    pub fn hear_kept(&mut self, is_kept: bool) {
        let AppleStep::KeepsAttempt = self.step else {
            return;
        };

        self.step = match is_kept {
            true => self.next(),
            false => AppleStep::Rests(ProviderRefusal::NotNow),
        };
    }

    // Whether a browser took the address.
    pub fn hear_browser(&mut self, is_open: bool) {
        let AppleStep::OpensBrowser { .. } = self.step else {
            return;
        };

        self.has_opened = true;
        self.step = match is_open {
            true => AppleStep::AwaitsLink { hint: None },
            false => AppleStep::Over(AppleEnd::Refused(ProviderRefusal::NotOnPhone)),
        };
    }

    // A link opened the app. It says whether the link brought a code that the walk takes up. One that comes while nothing waits for it changes nothing.
    pub fn hear_link(&mut self, link: &str, seat: Option<&AccountId>) -> bool {
        let is_awaited = match &self.stage {
            WalkStage::Away => self.has_opened,
            WalkStage::Back { .. } => true,
            WalkStage::Asking { .. } => false,
        };
        if !is_awaited || matches!(self.step, AppleStep::Over(_)) {
            return false;
        }
        if self.seat.as_ref() != seat {
            self.step = AppleStep::Over(AppleEnd::Dropped);
            return false;
        }

        match WalkLink::parse(link) {
            Some(WalkLink::Code(code)) => self.take_code(code),
            Some(WalkLink::Hint(hint)) => {
                if let AppleStep::AwaitsLink { hint: shown } = &mut self.step {
                    *shown = Some(hint);
                }
                false
            }
            None => false,
        }
    }

    // Once more, where it could not be done.
    pub fn go_on(&mut self, seat: Option<&AccountId>) {
        let AppleStep::Rests(_) = self.step else {
            return;
        };

        self.step = match self.seat.as_ref() == seat {
            true => AppleStep::KeepsAttempt,
            false => AppleStep::Over(AppleEnd::Dropped),
        };
    }

    // Whoever Apple named is new here.
    pub fn create_account(&mut self) {
        if let (AppleStep::AsksWhose { .. }, WalkStage::Asking { ticket }) =
            (&self.step, &self.stage)
        {
            self.step = AppleStep::Calls(AccountCall::CreateAppleAccount(ticket.clone()));
        }
    }

    // Whoever Apple named has an account, whose mail got this code.
    pub fn prove_account(&mut self, email: &str, code: &str) {
        if let (AppleStep::AsksWhose { .. }, WalkStage::Asking { ticket }) =
            (&self.step, &self.stage)
        {
            self.step = AppleStep::Calls(AccountCall::ProveAppleAccount {
                email: Secret::new(email),
                code: Secret::new(code),
                ticket: ticket.clone(),
            });
        }
    }

    // What the account service answered to the call that is out, and what of it there is to report.
    pub fn hear_call(&mut self, answer: ServiceAnswer<'_>) -> Option<CallFault> {
        let AppleStep::Calls(call) = &self.step else {
            return None;
        };

        match call {
            AccountCall::SendAppleReturn { .. } => self.hear_return(answer),
            AccountCall::ReadMethods => self.hear_methods(answer),
            AccountCall::CreateAppleAccount(_) | AccountCall::ProveAppleAccount { .. } => {
                self.hear_question(answer)
            }
            AccountCall::RemoveMethod(_)
            | AccountCall::CloseAccount(_)
            | AccountCall::ReadSubscription
            | AccountCall::MintGoogleNonce
            | AccountCall::SendGoogleStatement(_)
            | AccountCall::KeepRestoreKey(_)
            | AccountCall::MintRestoreChallenge
            | AccountCall::SendRestoreSignature(_)
            | AccountCall::ReportAnswer(_) => {
                unreachable!("Apple's walk makes no call of another door")
            }
        }
    }

    fn take_code(&mut self, code: Secret) -> bool {
        let is_under_way = match &self.stage {
            WalkStage::Back { code: taken } => *taken == code,
            WalkStage::Away | WalkStage::Asking { .. } => false,
        };
        if is_under_way || self.later_codes.contains(&code) {
            return true;
        }
        if self.tried + self.later_codes.len() as u64 >= AppleWalk::MOST_CODES {
            return false;
        }
        self.later_codes.push_back(code);

        // Whatever else is out is answered first.
        match &self.step {
            AppleStep::AwaitsLink { .. } => self.step = self.next(),
            AppleStep::Rests(_) => self.step = AppleStep::KeepsAttempt,
            AppleStep::KeepsAttempt
            | AppleStep::OpensBrowser { .. }
            | AppleStep::Calls(_)
            | AppleStep::AsksWhose { .. }
            | AppleStep::Over(_) => {}
        }
        true
    }

    // What follows once the stage is on the disk.
    fn next(&mut self) -> AppleStep {
        if self.stage == WalkStage::Away
            && let Some(code) = self.later_codes.pop_front()
        {
            self.tried += 1;
            self.stage = WalkStage::Back { code };
            return AppleStep::KeepsAttempt;
        }

        match &self.stage {
            WalkStage::Away if self.has_opened => AppleStep::AwaitsLink { hint: self.hint },
            WalkStage::Away => {
                let challenge = RowHash::sha256(self.verifier.as_str().as_bytes());
                AppleStep::OpensBrowser {
                    path: format!("/v1/auth/apple/browser/start?challenge={challenge}"),
                }
            }
            WalkStage::Back { code } => AppleStep::Calls(AccountCall::SendAppleReturn {
                code: code.clone(),
                verifier: self.verifier.clone(),
            }),
            WalkStage::Asking { .. } => AppleStep::AsksWhose { refusal: None },
        }
    }

    fn hear_return(&mut self, answer: ServiceAnswer<'_>) -> Option<CallFault> {
        if let Some(opened) = answer.done(200) {
            let end = match self.wish {
                // Whoever adds a door stays who they are, so a session in its place cannot be read.
                AppleWish::Add => {
                    let is_added = opened.get("attached").and_then(Json::as_bool) == Some(true);
                    is_added.then_some(AppleEnd::Added)
                }
                AppleWish::KeepPages
                | AppleWish::KeepLog
                | AppleWish::KeepRoutines
                | AppleWish::PickUp
                | AppleWish::Talk
                | AppleWish::ShareRoadmap
                | AppleWish::ForkRoadmap
                | AppleWish::OpenRoadmap
                | AppleWish::BlockPerson
                | AppleWish::SignInAgain => {
                    let ticket = opened.get("appleTicket").and_then(Json::as_str);
                    if let Some(ticket) = ticket.filter(|ticket| !ticket.is_empty()) {
                        self.stage = WalkStage::Asking {
                            ticket: Secret::new(ticket),
                        };
                        self.step = AppleStep::KeepsAttempt;
                        return None;
                    }
                    OpenedSession::parse(&opened).map(AppleEnd::SignedIn)
                }
            };
            return self.end(end, answer);
        }

        if answer.is_refused(410, "apple-return-expired") {
            // The service may have added the door and only its answer was lost, which the account itself can say.
            match self.wish {
                AppleWish::Add if self.later_codes.is_empty() => {
                    self.step = AppleStep::Calls(AccountCall::ReadMethods)
                }
                AppleWish::Add
                | AppleWish::KeepPages
                | AppleWish::KeepLog
                | AppleWish::KeepRoutines
                | AppleWish::PickUp
                | AppleWish::Talk
                | AppleWish::ShareRoadmap
                | AppleWish::ForkRoadmap
                | AppleWish::OpenRoadmap
                | AppleWish::BlockPerson
                | AppleWish::SignInAgain => self.await_another(),
            }
            return Some(answer.fault());
        }

        self.step = match ProviderRefusal::common(answer) {
            Some(why) => AppleStep::Rests(why),
            None if answer.is_refused(401, "unauthenticated") => {
                AppleStep::Rests(ProviderRefusal::SignedOut)
            }
            None if answer.is_refused(409, "identity-taken") => {
                AppleStep::Over(AppleEnd::Refused(ProviderRefusal::OpensAnother))
            }
            None => AppleStep::Over(AppleEnd::Refused(ProviderRefusal::ProviderFailed)),
        };
        Some(answer.fault())
    }

    fn hear_methods(&mut self, answer: ServiceAnswer<'_>) -> Option<CallFault> {
        match SignInMethods::heard(answer) {
            Ok(methods) if methods.apple().is_some() => {
                self.step = AppleStep::Over(AppleEnd::Added);
                None
            }
            Ok(_) => {
                self.await_another();
                None
            }
            Err(fault) => {
                let why = ProviderRefusal::common(answer).unwrap_or(ProviderRefusal::NotNow);
                self.step = AppleStep::Rests(why);
                Some(fault)
            }
        }
    }

    fn hear_question(&mut self, answer: ServiceAnswer<'_>) -> Option<CallFault> {
        if let Some(opened) = answer.done(200) {
            return self.end(
                OpenedSession::parse(&opened).map(AppleEnd::SignedIn),
                answer,
            );
        }

        let refusal = match answer.status() {
            Some(429) => QuestionRefusal::TooManyCodes,
            Some(410) if answer.is_refused(410, "apple-ticket-expired") => {
                self.step = AppleStep::Over(AppleEnd::Expired);
                return Some(answer.fault());
            }
            Some(409) if answer.is_refused(409, "identity-taken") => {
                self.step = AppleStep::Over(AppleEnd::Refused(ProviderRefusal::OpensAnother));
                return Some(answer.fault());
            }
            Some(410) => QuestionRefusal::WrongCode,
            Some(404) if answer.is_refused(404, "no-account") => QuestionRefusal::NoAccount,
            Some(_) | None => {
                let why = ProviderRefusal::common(answer).unwrap_or(ProviderRefusal::NotNow);
                QuestionRefusal::Provider(why)
            }
        };
        self.step = AppleStep::AsksWhose {
            refusal: Some(refusal),
        };
        Some(answer.fault())
    }

    // The code was none of this walk's, or too late. Another app may have brought it, so the walk still waits for its own.
    fn await_another(&mut self) {
        if self.tried >= AppleWalk::MOST_CODES {
            self.step = AppleStep::Over(AppleEnd::Refused(ProviderRefusal::ProviderFailed));
            return;
        }

        self.hint = Some(WalkHint::Expired);
        self.stage = WalkStage::Away;
        self.step = AppleStep::KeepsAttempt;
    }

    fn end(&mut self, end: Option<AppleEnd>, answer: ServiceAnswer<'_>) -> Option<CallFault> {
        let fault = end.is_none().then(|| answer.fault());
        let failed = AppleEnd::Refused(ProviderRefusal::ProviderFailed);

        self.step = AppleStep::Over(end.unwrap_or(failed));
        fault
    }

    fn parse(attempt: &Secret) -> Option<AppleWalk> {
        let kept = Json::parse(attempt.as_str().as_bytes()).ok()?;
        let secret = |name: &str| kept.get(name).and_then(Json::as_str).map(Secret::new);
        let seat = match kept.get("account") {
            Some(account) => Some(AccountId::new(account.as_str()?).ok()?),
            None => None,
        };
        let stage = match (secret("code"), secret("ticket")) {
            (Some(code), _) => WalkStage::Back { code },
            (None, Some(ticket)) => WalkStage::Asking { ticket },
            (None, None) => WalkStage::Away,
        };

        let mut walk = AppleWalk {
            verifier: secret("verifier")?,
            began_at: kept.get("beganAt")?.as_number()?.safe_count()?,
            seat,
            wish: AppleWish::parse(kept.get("wish")?.as_str()?)?,
            stage,
            step: AppleStep::KeepsAttempt,
            hint: None,
            tried: kept.get("tried")?.as_number()?.safe_count()?,
            later_codes: VecDeque::new(),
            has_opened: true,
        };
        walk.step = walk.next();
        Some(walk)
    }
}

impl AppleWish {
    const ALL: [AppleWish; 11] = [
        AppleWish::KeepPages,
        AppleWish::KeepLog,
        AppleWish::KeepRoutines,
        AppleWish::PickUp,
        AppleWish::Talk,
        AppleWish::ShareRoadmap,
        AppleWish::ForkRoadmap,
        AppleWish::OpenRoadmap,
        AppleWish::BlockPerson,
        AppleWish::SignInAgain,
        AppleWish::Add,
    ];

    fn word(self) -> &'static str {
        match self {
            AppleWish::KeepPages => "keep-pages",
            AppleWish::KeepLog => "keep-log",
            AppleWish::KeepRoutines => "keep-routines",
            AppleWish::PickUp => "pick-up",
            AppleWish::Talk => "talk",
            AppleWish::ShareRoadmap => "share-roadmap",
            AppleWish::ForkRoadmap => "fork-roadmap",
            AppleWish::OpenRoadmap => "open-roadmap",
            AppleWish::BlockPerson => "block-person",
            AppleWish::SignInAgain => "sign-in-again",
            AppleWish::Add => "add",
        }
    }

    fn parse(word: &str) -> Option<AppleWish> {
        AppleWish::ALL.into_iter().find(|wish| wish.word() == word)
    }
}

// What a link back from Apple's page says.
enum WalkLink {
    Code(Secret),
    Hint(WalkHint),
}

impl WalkLink {
    const CODE_LETTERS: usize = 43;

    // The phone hands the app only links of our own address, and a code from anywhere opens nothing without its verifier, so the host is not read again.
    fn parse(link: &str) -> Option<WalkLink> {
        let (_, said) = link.split_once("/signin/apple?")?;
        let (name, value) = said.split_once('=')?;
        let is_letter = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';

        match (name, value) {
            ("code", code) => {
                let is_whole = code.len() == WalkLink::CODE_LETTERS && code.bytes().all(is_letter);
                is_whole.then(|| WalkLink::Code(Secret::new(code)))
            }
            ("error", "cancelled") => Some(WalkLink::Hint(WalkHint::Cancelled)),
            ("error", "failed") => Some(WalkLink::Hint(WalkHint::Failed)),
            ("error", "expired") => Some(WalkLink::Hint(WalkHint::Expired)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SevenOverAndOver;

    impl Entropy for SevenOverAndOver {
        fn draw(&self, count: usize) -> Option<Vec<u8>> {
            Some(vec![7; count])
        }
    }

    // A phone whose processes come and go, and whose disk stays.
    struct Phone {
        disk: Option<Secret>,
        seat: Option<AccountId>,
        now: u64,
    }

    impl Phone {
        fn new(account: Option<&str>) -> Phone {
            Phone {
                disk: None,
                seat: account.map(|account| AccountId::new(account).unwrap()),
                now: 1_000_000_000_000,
            }
        }

        fn begin(&self, wish: AppleWish) -> AppleWalk {
            AppleWalk::new(wish, self.seat.clone(), &SevenOverAndOver, self.now).unwrap()
        }

        fn resume(&self, link: Option<&str>) -> Option<AppleWalk> {
            let attempt = self.disk.as_ref()?;
            AppleWalk::resumed(attempt, self.seat.as_ref(), link, self.now)
        }

        // A walk whose person is at Apple's page.
        fn away(&mut self, wish: AppleWish) -> AppleWalk {
            let mut walk = self.begin(wish);
            self.run(&mut walk, &[]);
            walk
        }

        fn link(&self, walk: &mut AppleWalk, said: &str) -> bool {
            let link = format!("https://windmill.works/signin/apple?{said}");
            walk.hear_link(&link, self.seat.as_ref())
        }

        // Does each step until one waits for a person, or for an answer that is not among these.
        fn run(&mut self, walk: &mut AppleWalk, answers: &[Option<(u16, &str)>]) -> String {
            let mut told = Vec::new();
            let mut answers = answers.iter();

            loop {
                match walk.step().clone() {
                    AppleStep::KeepsAttempt => {
                        let attempt = walk.attempt();
                        told.push(format!(
                            "keeps {}",
                            attempt.as_str().replace(&"07".repeat(32), "V")
                        ));
                        self.disk = Some(attempt);
                        walk.hear_kept(true);
                    }
                    AppleStep::OpensBrowser { path } => {
                        told.push(format!("opens {path}"));
                        walk.hear_browser(true);
                    }
                    AppleStep::Calls(call) => {
                        let call = call.request();
                        let body = call.body().unwrap_or_default().replace(&"07".repeat(32), "V");
                        let sent = format!("{} {body}", call.path());
                        let Some(answer) = answers.next() else {
                            told.push(format!("sends {sent}"));
                            return told.join("\n");
                        };

                        let answer = answer.map(|(status, body)| (status, body.as_bytes()));
                        let fault = walk.hear_call(ServiceAnswer::new(answer));
                        let fault = fault.map_or(String::new(), |fault| format!(" {fault:?}"));
                        told.push(format!("sends {sent}{fault}"));
                    }
                    step @ (AppleStep::AwaitsLink { .. }
                    | AppleStep::AsksWhose { .. }
                    | AppleStep::Rests(_)
                    | AppleStep::Over(_)) => {
                        told.push(format!("{step:?}"));
                        return told.join("\n");
                    }
                }
            }
        }
    }

    fn last(told: &str) -> &str {
        told.lines().last().unwrap()
    }

    #[test]
    fn a_new_person_walks_to_apple_and_back_and_each_step_is_on_the_disk_before_the_next() {
        let mut phone = Phone::new(None);
        let mut walk = phone.begin(AppleWish::KeepLog);

        let mut told = vec![phone.run(&mut walk, &[])];
        assert!(phone.link(&mut walk, &format!("code={}", "a".repeat(43))));
        let ticket = r#"{"appleTicket":"a-ticket","expiresAt":900000}"#;
        told.push(phone.run(&mut walk, &[Some((200, ticket))]));
        walk.create_account();
        let opened = r#"{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"first-token","created":true}"#;
        told.push(phone.run(&mut walk, &[Some((200, opened))]));

        let code = "a".repeat(43);
        let expected = [
            r#"keeps {"beganAt":1000000000000,"tried":0,"verifier":"V","wish":"keep-log"}"#.to_owned(),
            format!(
                "opens /v1/auth/apple/browser/start?challenge={}",
                RowHash::sha256("07".repeat(32).as_bytes())
            ),
            "AwaitsLink { hint: None }".to_owned(),
            format!(r#"keeps {{"beganAt":1000000000000,"code":"{code}","tried":1,"verifier":"V","wish":"keep-log"}}"#),
            format!(r#"sends /v1/auth/apple/browser {{"returnCode":"{code}","verifier":"V"}}"#),
            r#"keeps {"beganAt":1000000000000,"ticket":"a-ticket","tried":1,"verifier":"V","wish":"keep-log"}"#.to_owned(),
            "AsksWhose { refusal: None }".to_owned(),
            r#"sends /v1/auth/apple/create {"appleTicket":"a-ticket"}"#.to_owned(),
            r#"Over(SignedIn(OpenedSession { person: Person, credential: Secret }))"#.to_owned(),
        ];
        assert_eq!(told.join("\n"), expected.join("\n"));
    }

    // The process dies after each write, and the next one has the disk alone.
    #[test]
    fn whoever_dies_on_the_way_goes_on_from_what_was_written() {
        let link = format!(
            "https://windmill.works/signin/apple?code={}",
            "a".repeat(43)
        );
        let sent = format!(
            r#"sends /v1/auth/apple/browser {{"returnCode":"{}","verifier":"V"}}"#,
            "a".repeat(43)
        );

        // At Apple's page: the link starts the next process.
        let mut phone = Phone::new(None);
        phone.away(AppleWish::PickUp);
        let mut walk = phone.resume(None).unwrap();
        assert_eq!(phone.run(&mut walk, &[]), "AwaitsLink { hint: None }");
        let mut walk = phone.resume(Some(&link)).unwrap();
        assert_eq!(walk.wish(), AppleWish::PickUp);
        assert_eq!(last(&phone.run(&mut walk, &[])), sent);

        // With the code written, sent or not: it is sent again.
        let mut walk = phone.resume(None).unwrap();
        assert_eq!(phone.run(&mut walk, &[]), sent);

        // With the answer heard and its ticket written: it is asked again whose account it is.
        phone.run(&mut walk, &[Some((200, r#"{"appleTicket":"a-ticket"}"#))]);
        let mut walk = phone.resume(None).unwrap();
        assert_eq!(phone.run(&mut walk, &[]), "AsksWhose { refusal: None }");
        assert!(!phone.link(&mut walk, &format!("code={}", "b".repeat(43))));
    }

    #[test]
    fn a_door_whose_answer_was_lost_is_added_by_the_accounts_own_word() {
        let spent = Some((410, r#"{"code":"apple-return-expired"}"#));
        let with_apple = r#"{"signInMethods":[{"kind":"email","email":"jane@example.com"},{"kind":"apple","email":"jane@example.com","relay":false}]}"#;
        let without = r#"{"signInMethods":[{"kind":"email","email":"jane@example.com"}]}"#;

        let ends = [with_apple, without].map(|me| {
            let mut phone = Phone::new(Some("Jane Doe"));
            let mut walk = phone.away(AppleWish::Add);
            phone.link(&mut walk, &format!("code={}", "a".repeat(43)));
            phone.run(&mut walk, &[]);

            let mut walk = phone.resume(None).unwrap();
            let told = phone.run(&mut walk, &[spent, Some((200, me))]);
            last(&told).to_owned()
        });

        assert_eq!(ends, ["Over(Added)", "AwaitsLink { hint: Some(Expired) }"]);
    }

    #[test]
    fn what_is_not_on_the_disk_is_not_gone_on_with_until_it_is() {
        let mut phone = Phone::new(None);
        let mut walk = phone.begin(AppleWish::KeepPages);
        walk.hear_kept(false);
        assert_eq!(walk.step(), &AppleStep::Rests(ProviderRefusal::NotNow));
        // Nobody went to Apple, so no code can be this walk's.
        assert!(!phone.link(&mut walk, &format!("code={}", "b".repeat(43))));
        walk.go_on(None);
        assert_eq!(
            last(&phone.run(&mut walk, &[])),
            "AwaitsLink { hint: None }"
        );

        phone.link(&mut walk, &format!("code={}", "a".repeat(43)));
        walk.hear_kept(false);
        assert_eq!(walk.step(), &AppleStep::Rests(ProviderRefusal::NotNow));
        walk.go_on(None);
        let told = phone.run(&mut walk, &[None]);
        assert!(told.starts_with("keeps "));
        assert_eq!(last(&told), "Rests(NoAnswer)");
    }

    // Any app can open such a link, and it knows no verifier.
    #[test]
    fn a_strangers_code_does_not_stand_in_the_way_of_the_true_one() {
        let spent = Some((410, r#"{"code":"apple-return-expired"}"#));
        let added = Some((200, r#"{"attached":true}"#));
        let mut ends = Vec::new();

        // The true one comes after the stranger's was refused, while it is on its way, and while it rests.
        for true_one_comes in ["after", "during", "at rest"] {
            let mut phone = Phone::new(Some("Jane Doe"));
            let mut walk = phone.away(AppleWish::Add);
            let true_code = format!("code={}", "a".repeat(43));
            phone.link(&mut walk, &format!("code={}", "b".repeat(43)));

            match true_one_comes {
                "after" => {
                    let me = r#"{"signInMethods":[{"kind":"email","email":"jane@example.com"}]}"#;
                    phone.run(&mut walk, &[spent, Some((200, me))]);
                    assert!(phone.link(&mut walk, &true_code));
                    ends.push(phone.run(&mut walk, &[added]));
                }
                "during" => {
                    phone.run(&mut walk, &[]);
                    assert!(phone.link(&mut walk, &true_code));
                    ends.push(phone.run(&mut walk, &[spent, added]));
                }
                _ => {
                    phone.run(&mut walk, &[None]);
                    assert!(phone.link(&mut walk, &true_code));
                    ends.push(phone.run(&mut walk, &[spent, added]));
                }
            }
        }

        let ends: Vec<&str> = ends.iter().map(|told| last(told)).collect();
        assert_eq!(ends, ["Over(Added)"; 3]);
    }

    #[test]
    fn a_stranger_with_many_codes_neither_hides_the_true_one_nor_is_asked_about_without_end() {
        let spent = Some((410, r#"{"code":"apple-return-expired"}"#));
        let added = Some((200, r#"{"attached":true}"#));
        let me = r#"{"signInMethods":[{"kind":"email","email":"jane@example.com"}]}"#;
        let codes = |letters: &str| {
            letters
                .split("")
                .filter(|letter| !letter.is_empty())
                .map(|letter| format!("code={}", letter.repeat(43)))
                .collect::<Vec<String>>()
        };
        let sent = |told: &str| told.matches("sends /v1/auth/apple/browser").count();

        // The true one stands between the stranger's, and each has its turn once, however often it comes.
        let mut phone = Phone::new(Some("Jane Doe"));
        let mut walk = phone.away(AppleWish::Add);
        let taken: Vec<bool> =
            codes("bbccadefgh").iter().map(|code| phone.link(&mut walk, code)).collect();
        assert_eq!(taken, [true; 10]);
        assert_eq!(
            codes("ij").iter().map(|code| phone.link(&mut walk, code)).collect::<Vec<bool>>(),
            [false; 2]
        );
        let told = phone.run(&mut walk, &[spent, spent, added]);
        let turns: Vec<&str> = told
            .lines()
            .filter_map(|line| line.split_once(r#"{"returnCode":""#))
            .map(|(_, code)| &code[..1])
            .collect();
        assert_eq!((turns, last(&told)), (vec!["b", "c", "a"], "Over(Added)"));

        // Eight that are all the stranger's end the walk, also where each finds another process.
        let mut phone = Phone::new(Some("Jane Doe"));
        phone.away(AppleWish::Add);
        let strangers = codes("bcdefghij");
        let ends = strangers.iter().map(|code| {
            let link = format!("https://windmill.works/signin/apple?{code}");
            let Some(mut walk) = phone.resume(Some(&link)) else {
                return "forgotten".to_owned();
            };
            let told = phone.run(&mut walk, &[spent, Some((200, me))]);
            if let AppleStep::Over(_) = walk.step() {
                phone.disk = None;
            }
            format!("{} {}", sent(&told), last(&told))
        });
        let waits = "1 AwaitsLink { hint: Some(Expired) }";
        let ended = "1 Over(Refused(ProviderFailed))";
        assert_eq!(
            ends.collect::<Vec<String>>(),
            [
                waits,
                waits,
                waits,
                waits,
                waits,
                waits,
                waits,
                ended,
                "forgotten"
            ]
        );
    }

    #[test]
    fn a_resting_walk_asks_again_for_a_new_code_and_for_no_other_link() {
        let mut phone = Phone::new(None);
        let mut walk = phone.away(AppleWish::PickUp);
        phone.link(&mut walk, &format!("code={}", "b".repeat(43)));
        phone.run(&mut walk, &[None]);

        phone.link(&mut walk, &format!("code={}", "b".repeat(43)));
        phone.link(&mut walk, "error=failed");
        assert_eq!(walk.step(), &AppleStep::Rests(ProviderRefusal::NoAnswer));

        phone.link(&mut walk, &format!("code={}", "a".repeat(43)));
        assert_eq!(walk.step(), &AppleStep::KeepsAttempt);
    }

    #[test]
    fn a_link_without_a_code_is_a_word_to_whoever_waits_and_ends_nothing() {
        let mut phone = Phone::new(None);
        let mut walk = phone.away(AppleWish::PickUp);

        let mut shown = Vec::new();
        let code = "a".repeat(43);
        for said in [
            "error=cancelled",
            "error=failed",
            "error=expired",
            "error=John Doe",
            "code=short",
            &format!("code={}+", "a".repeat(42)),
            &format!("code={code}&more=1"),
        ] {
            assert!(!phone.link(&mut walk, said));
            shown.push(format!("{:?}", walk.step()));
        }
        let waits = |hint: &str| format!("AwaitsLink {{ hint: Some({hint}) }}");
        let expected = [
            "Cancelled",
            "Failed",
            "Expired",
            "Expired",
            "Expired",
            "Expired",
            "Expired",
        ];
        assert_eq!(shown, expected.map(waits));
        assert!(!walk.hear_link("https://windmill.works/t/a-tree", None));

        // The code that comes after ends the walk, and a word after it hides nothing.
        assert!(phone.link(&mut walk, &format!("code={code}")));
        phone.run(&mut walk, &[]);
        assert!(!phone.link(&mut walk, "error=failed"));
        phone.run(&mut walk, &[Some((200, r#"{"appleTicket":"a-ticket"}"#))]);
        assert!(!phone.link(&mut walk, "error=failed"));
        assert_eq!(walk.step(), &AppleStep::AsksWhose { refusal: None });
    }

    #[test]
    fn an_attempt_nobody_came_back_for_is_cleared_away_by_a_clock_that_goes_either_way() {
        let mut phone = Phone::new(None);
        phone.away(AppleWish::PickUp);
        let began_at = phone.now;
        let link = format!(
            "https://windmill.works/signin/apple?code={}",
            "a".repeat(43)
        );

        let minutes = |count: u64| count * 60 * 1000;
        let clocks = [
            began_at + minutes(15),
            began_at + minutes(16),
            began_at - minutes(16),
        ];
        let is_there = clocks.map(|now| {
            phone.now = now;
            (
                phone.resume(None).is_some(),
                phone.resume(Some(&link)).is_some(),
            )
        });

        // Whether a code is late is for the service to say.
        assert_eq!(is_there, [(true, true), (false, true), (false, true)]);
    }

    #[test]
    fn a_walk_ends_where_somebody_else_is_signed_in_than_when_it_began() {
        let link = format!("code={}", "a".repeat(43));
        let mut phone = Phone::new(Some("Jane Doe"));
        let mut waiting = phone.away(AppleWish::Add);
        let mut resting = phone.away(AppleWish::Add);
        phone.link(&mut resting, &link);
        phone.run(&mut resting, &[None]);

        phone.seat = Some(AccountId::new("John Doe").unwrap());
        assert!(!phone.link(&mut waiting, &link));
        resting.go_on(phone.seat.as_ref());

        let dropped = AppleStep::Over(AppleEnd::Dropped);
        assert_eq!([waiting.step(), resting.step()], [&dropped, &dropped]);
        assert!(phone.resume(None).is_none());
        phone.disk = Some(Secret::new("no attempt"));
        assert!(phone.resume(None).is_none());
    }

    #[test]
    fn each_answer_to_the_code_is_told_for_what_it_is() {
        let heard = |wish: AppleWish, account: Option<&str>, status: u16, body: &str| {
            let mut phone = Phone::new(account);
            let mut walk = phone.away(wish);
            phone.link(&mut walk, &format!("code={}", "a".repeat(43)));
            let told = phone.run(&mut walk, &[Some((status, body))]);
            last(&told).to_owned()
        };
        let adding =
            |status: u16, body: &str| heard(AppleWish::Add, Some("Jane Doe"), status, body);
        let signing_in = |status: u16, body: &str| heard(AppleWish::PickUp, None, status, body);
        let session = r#"{"user":{"id":"Jane Doe"},"session":"another-token"}"#;

        assert_eq!(adding(200, r#"{"attached":true}"#), "Over(Added)");
        assert_eq!(adding(200, session), "Over(Refused(ProviderFailed))");
        assert_eq!(
            adding(200, r#"{"attached":false}"#),
            "Over(Refused(ProviderFailed))"
        );
        assert_eq!(
            adding(401, r#"{"code":"unauthenticated"}"#),
            "Rests(SignedOut)"
        );
        assert_eq!(
            adding(409, r#"{"code":"identity-taken"}"#),
            "Over(Refused(OpensAnother))"
        );
        assert_eq!(
            adding(404, r#"{"error":"John Doe"}"#),
            "Over(Refused(ProviderFailed))"
        );
        assert_eq!(
            adding(503, r#"{"code":"account-erasing"}"#),
            "Rests(NotNow)"
        );
        assert_eq!(adding(426, ""), "Rests(NewerAppAlone)");

        let expired = r#"{"code":"apple-return-expired"}"#;
        assert_eq!(
            signing_in(410, expired),
            "AwaitsLink { hint: Some(Expired) }"
        );
        assert_eq!(
            signing_in(200, r#"{"attached":true}"#),
            "Over(Refused(ProviderFailed))"
        );
        assert_eq!(
            signing_in(200, r#"{"appleTicket":""}"#),
            "Over(Refused(ProviderFailed))"
        );
        assert!(signing_in(200, session).starts_with("Over(SignedIn("));
    }

    #[test]
    fn a_question_stays_until_it_is_answered_or_its_ticket_runs_out() {
        let mut phone = Phone::new(None);
        let mut walk = phone.away(AppleWish::PickUp);
        phone.link(&mut walk, &format!("code={}", "a".repeat(43)));
        phone.run(&mut walk, &[Some((200, r#"{"appleTicket":"a-ticket"}"#))]);

        let answers = [
            Some((410, r#"{"code":"expired"}"#)),
            Some((404, r#"{"code":"no-account"}"#)),
            Some((404, "<html>")),
            Some((429, "")),
            None,
            Some((410, r#"{"code":"apple-ticket-expired"}"#)),
        ];
        let told = answers.map(|answer| {
            walk.prove_account("john@example.com", "123456");
            phone.run(&mut walk, &[answer])
        });

        let sent = r#"sends /v1/auth/verify-code {"appleTicket":"a-ticket","code":"123456","email":"john@example.com","sessionTransport":"bearer"}"#;
        let asks = |why: &str| format!("AsksWhose {{ refusal: Some({why}) }}");
        let expected = [
            format!("{sent} Refused\n{}", asks("WrongCode")),
            format!("{sent} Refused\n{}", asks("NoAccount")),
            format!("{sent} Refused\n{}", asks("Provider(NotNow)")),
            format!("{sent} Refused\n{}", asks("TooManyCodes")),
            format!("{sent} NoAnswer\n{}", asks("Provider(NoAnswer)")),
            format!("{sent} Refused\nOver(Expired)"),
        ];
        assert_eq!(told, expected);
    }

    #[test]
    fn a_code_that_was_refused_is_not_sent_by_the_next_process() {
        let mut phone = Phone::new(None);
        let mut walk = phone.away(AppleWish::PickUp);
        phone.link(&mut walk, &format!("code={}", "b".repeat(43)));
        let spent = r#"{"code":"apple-return-expired"}"#;
        phone.run(&mut walk, &[Some((410, spent))]);

        let mut walk = phone.resume(None).unwrap();
        assert_eq!(phone.run(&mut walk, &[]), "AwaitsLink { hint: None }");
    }

    #[test]
    fn a_word_that_nothing_waits_for_changes_nothing() {
        let mut phone = Phone::new(None);
        let mut walk = phone.away(AppleWish::PickUp);
        walk.hear_kept(false);
        walk.hear_browser(false);
        walk.go_on(None);
        walk.create_account();
        walk.prove_account("john@example.com", "123456");
        let fault = walk.hear_call(ServiceAnswer::new(None));
        assert_eq!(walk.step(), &AppleStep::AwaitsLink { hint: None });
        assert_eq!(fault, None);

        // Nor does a link once the walk is over, as where no browser took the address.
        let mut walk = phone.begin(AppleWish::PickUp);
        walk.hear_kept(true);
        walk.hear_browser(false);
        assert!(!phone.link(&mut walk, &format!("code={}", "a".repeat(43))));
        let missing = AppleEnd::Refused(ProviderRefusal::NotOnPhone);
        assert_eq!(walk.step(), &AppleStep::Over(missing));
    }

    #[test]
    fn an_apple_account_that_opened_another_meanwhile_ends_the_question() {
        let mut phone = Phone::new(None);
        let mut walk = phone.away(AppleWish::PickUp);
        phone.link(&mut walk, &format!("code={}", "a".repeat(43)));
        phone.run(&mut walk, &[Some((200, r#"{"appleTicket":"a-ticket"}"#))]);

        walk.create_account();
        let told = phone.run(&mut walk, &[Some((409, r#"{"code":"identity-taken"}"#))]);

        assert_eq!(last(&told), "Over(Refused(OpensAnother))");
    }
}
