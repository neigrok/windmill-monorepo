use device_kit::day::EpochMillis;
use sync_core::id::AccountId;
use sync_core::json::{Json, ObjectBuilder};

// What a person turns on before it uses an AI service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiFeature {
    Coach,
    Talk,
    Echoes,
}

impl AiFeature {
    // In the order every list of them keeps.
    pub fn all() -> [AiFeature; 3] {
        [AiFeature::Coach, AiFeature::Talk, AiFeature::Echoes]
    }

    pub fn name(self) -> &'static str {
        match self {
            AiFeature::Coach => "coach",
            AiFeature::Talk => "talk",
            AiFeature::Echoes => "echoes",
        }
    }

    fn parse(name: &Json) -> Option<AiFeature> {
        let name = name.as_str()?;

        AiFeature::all().into_iter().find(|feature| feature.name() == name)
    }
}

// Where a person put a feature, and when. One they were never asked about has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiAnswer {
    is_on: bool,
    given_at: EpochMillis,
}

impl AiAnswer {
    pub fn new(is_on: bool, given_at: EpochMillis) -> AiAnswer {
        AiAnswer { is_on, given_at }
    }

    pub fn is_on(self) -> bool {
        self.is_on
    }

    pub fn to_json(self) -> Json {
        let given_at = u64::try_from(self.given_at.millis()).unwrap_or(0);

        ObjectBuilder::new()
            .str("answer", if self.is_on { "on" } else { "off" })
            .count("answeredAt", given_at)
            .object()
    }

    // None where it says nothing this build can read, and none within where the feature is unasked.
    fn parse(answer: &Json) -> Option<Option<AiAnswer>> {
        let given_at = answer.get("answeredAt")?;
        let is_on = match (answer.get("answer")?.as_str()?, given_at) {
            ("unasked", Json::Null) => return Some(None),
            ("on", _) => true,
            ("off", _) => false,
            _ => return None,
        };

        let given_at = i64::try_from(given_at.as_number()?.safe_count()?).ok()?;
        Some(Some(AiAnswer::new(is_on, EpochMillis::new(given_at))))
    }
}

// The answer about each feature, as the account's door tells them and as a screen shows them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AiAnswers {
    coach: Option<AiAnswer>,
    talk: Option<AiAnswer>,
    echoes: Option<AiAnswer>,
}

impl AiAnswers {
    pub fn answer(&self, feature: AiFeature) -> Option<AiAnswer> {
        match feature {
            AiFeature::Coach => self.coach,
            AiFeature::Talk => self.talk,
            AiFeature::Echoes => self.echoes,
        }
    }

    pub fn is_on(&self, feature: AiFeature) -> bool {
        self.answer(feature).is_some_and(AiAnswer::is_on)
    }

    // Coach and Talk ask each time until they are on. The journal asks once, and one that was left off asks no more.
    pub fn ask(&self, usage: AiUse) -> Option<AiAsk> {
        let feature = usage.feature();
        let is_asked = match usage {
            AiUse::SendToCoach | AiUse::PressTalk => !self.is_on(feature),
            AiUse::OpenJournal => self.answer(feature).is_none(),
        };

        is_asked.then_some(AiAsk::new(usage))
    }

    // A feature that this build does not know is passed over.
    pub fn parse(answers: &Json) -> Option<AiAnswers> {
        let answer = |feature: AiFeature| AiAnswer::parse(answers.get(feature.name())?);

        Some(AiAnswers {
            coach: answer(AiFeature::Coach)?,
            talk: answer(AiFeature::Talk)?,
            echoes: answer(AiFeature::Echoes)?,
        })
    }

    pub fn to_json(&self) -> Json {
        let answers =
            AiFeature::all().into_iter().fold(ObjectBuilder::new(), |answers, feature| {
                let unasked = || {
                    ObjectBuilder::new()
                        .str("answer", "unasked")
                        .json("answeredAt", Json::Null)
                        .object()
                };
                let answer = self.answer(feature).map_or_else(unasked, AiAnswer::to_json);
                answers.json(feature.name(), answer)
            });

        answers.object()
    }
}

// What a person does that would use an AI service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiUse {
    SendToCoach,
    PressTalk,
    OpenJournal,
}

impl AiUse {
    fn feature(self) -> AiFeature {
        match self {
            AiUse::SendToCoach => AiFeature::Coach,
            AiUse::PressTalk => AiFeature::Talk,
            AiUse::OpenJournal => AiFeature::Echoes,
        }
    }
}

// The one question that a use raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiAsk {
    usage: AiUse,
}

impl AiAsk {
    pub fn new(usage: AiUse) -> AiAsk {
        AiAsk { usage }
    }

    pub fn feature(self) -> AiFeature {
        self.usage.feature()
    }

    // The journal waits for its answer. Coach and Talk can be put off.
    pub fn is_blocking(self) -> bool {
        match self.usage {
            AiUse::SendToCoach | AiUse::PressTalk => false,
            AiUse::OpenJournal => true,
        }
    }

    // What a choice says of the feature.
    pub fn chosen(self, choice: AiChoice) -> Chosen {
        match (choice, self.is_blocking()) {
            (AiChoice::TurnOn, _) => Chosen::Answers { is_on: true },
            (AiChoice::LeaveOff, true) => Chosen::Answers { is_on: false },
            (AiChoice::NotNow | AiChoice::Dismissed, false) => Chosen::PutsOff,
            (AiChoice::LeaveOff, false) | (AiChoice::NotNow | AiChoice::Dismissed, true) => {
                Chosen::NotOffered
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiChoice {
    TurnOn,
    NotNow,
    Dismissed,
    LeaveOff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    Answers { is_on: bool },
    // Nothing is kept, and the next use asks again.
    PutsOff,
    // The question has no such choice.
    NotOffered,
}

// An answer as it goes to the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiWrite {
    feature: AiFeature,
    answer: AiAnswer,
}

impl AiWrite {
    pub fn feature(self) -> AiFeature {
        self.feature
    }

    pub fn answer(self) -> AiAnswer {
        self.answer
    }
}

// An answer on the phone, by where it comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    // As the account said it.
    Mirrored(Option<AiAnswer>),
    // Given on this phone while nobody was signed in.
    SignedOut(AiAnswer),
    // Given on this phone for an account that has not taken it yet.
    Waiting(AiAnswer),
}

impl Default for Held {
    fn default() -> Self {
        Held::Mirrored(None)
    }
}

impl Held {
    fn answer(self) -> Option<AiAnswer> {
        match self {
            Held::Mirrored(answer) => answer,
            Held::SignedOut(answer) | Held::Waiting(answer) => Some(answer),
        }
    }

    fn is_waiting(self) -> bool {
        matches!(self, Held::Waiting(_))
    }

    // What stands beside the answer that the account holds. The later one wins, and one given signed out only where the account was never asked.
    fn beside(self, account: Option<AiAnswer>) -> Held {
        let stands = match self {
            Held::Mirrored(_) => false,
            Held::SignedOut(_) => account.is_none(),
            Held::Waiting(here) => account.is_none_or(|there| here.given_at > there.given_at),
        };

        if stands {
            self
        } else {
            Held::Mirrored(account)
        }
    }
}

// The phone's answers and where each comes from, at first none. They outlive every sign-in and sign-out. All that waits, waits for one account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiPhoneCopy {
    coach: Held,
    talk: Held,
    echoes: Held,
    waits_for: Option<AccountId>,
}

// What came of an answer or of a sign-in: the copy to keep, and the features whose answer waited for somebody else and is let go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiChange {
    copy: AiPhoneCopy,
    dropped: Vec<AiFeature>,
}

impl AiChange {
    pub fn copy(&self) -> &AiPhoneCopy {
        &self.copy
    }

    pub fn dropped(&self) -> &[AiFeature] {
        &self.dropped
    }
}

impl AiPhoneCopy {
    pub fn answers(&self) -> AiAnswers {
        AiAnswers {
            coach: self.coach.answer(),
            talk: self.talk.answer(),
            echoes: self.echoes.answer(),
        }
    }

    // What the account is still to be told, as it stands now.
    pub fn writes(&self, account: &AccountId) -> Vec<AiWrite> {
        if self.waits_for.as_ref() != Some(account) {
            return Vec::new();
        }

        let waiting = AiFeature::all().into_iter().filter_map(|feature| match self.held(feature) {
            Held::Waiting(answer) => Some(AiWrite { feature, answer }),
            Held::Mirrored(_) | Held::SignedOut(_) => None,
        });
        waiting.collect()
    }

    // A person's answer. It is later than the one it replaces, also where the phone's clock was set back.
    pub fn answered(
        &self,
        feature: AiFeature,
        is_on: bool,
        now: EpochMillis,
        account: Option<&AccountId>,
    ) -> AiChange {
        let before = self.held(feature).answer().map(|before| before.given_at.millis() + 1);
        let given_at = before.map_or(now, |least| now.max(EpochMillis::new(least)));
        let answer = AiAnswer::new(is_on, given_at);

        let Some(account) = account else {
            let copy = self.map(self.waits_for.as_ref(), |other, held| {
                if other == feature {
                    Held::SignedOut(answer)
                } else {
                    held
                }
            });
            return AiChange {
                copy,
                dropped: Vec::new(),
            };
        };

        let dropped = self.waiting_for_others(account);
        let copy = self.map(Some(account), |other, held| match held {
            _ if other == feature => Held::Waiting(answer),
            Held::Waiting(_) if dropped.contains(&other) => Held::Mirrored(held.answer()),
            Held::Mirrored(_) | Held::SignedOut(_) | Held::Waiting(_) => held,
        });
        AiChange { copy, dropped }
    }

    // An account signed in and its answers are not read yet. Those mirrored from another decide nothing for it.
    pub fn signed_in(&self, account: &AccountId) -> AiChange {
        let dropped = self.waiting_for_others(account);
        let copy = self.map(Some(account), |feature, held| match held {
            Held::Mirrored(_) => Held::Mirrored(None),
            Held::Waiting(_) if dropped.contains(&feature) => Held::Mirrored(None),
            Held::SignedOut(_) | Held::Waiting(_) => held,
        });

        AiChange { copy, dropped }
    }

    // The account's answers were read. What was given signed out and stands is the account's from now on, and waits for it.
    pub fn merged(&self, held: &AiAnswers, account: &AccountId) -> AiChange {
        let signed_in = self.signed_in(account);
        let copy = signed_in.copy.map(Some(account), |feature, here| {
            match here.beside(held.answer(feature)) {
                Held::SignedOut(answer) => Held::Waiting(answer),
                stands @ (Held::Mirrored(_) | Held::Waiting(_)) => stands,
            }
        });

        AiChange {
            copy,
            dropped: signed_in.dropped,
        }
    }

    // The account's reply to a write. The feature waits no more, unless it was answered again meanwhile.
    pub fn told(&self, reply: &AiAnswers, written: AiWrite, account: &AccountId) -> AiPhoneCopy {
        if self.waits_for.as_ref().is_some_and(|other| other != account) {
            return self.clone();
        }

        self.map(Some(account), |feature, here| {
            let has_landed = feature == written.feature && here == Held::Waiting(written.answer);
            let here = if has_landed {
                Held::Mirrored(None)
            } else {
                here
            };
            here.beside(reply.answer(feature))
        })
    }

    // None where it says nothing this build can read.
    pub fn parse(copy: &Json) -> Option<AiPhoneCopy> {
        let answers = AiAnswers::parse(copy.get("answers")?)?;
        let features = |list: &Json| -> Option<Vec<AiFeature>> {
            list.as_array()?.iter().map(AiFeature::parse).collect()
        };
        let signed_out = features(copy.get("givenSignedOut")?)?;
        let pending = copy.get("pending")?;
        let account = pending.get("account").and_then(Json::as_str);
        let account = account.and_then(|account| AccountId::new(account).ok());
        let waiting = match (&account, pending) {
            (None, Json::Null) => Vec::new(),
            (None, _) => return None,
            (Some(_), waiting) => features(waiting.get("features")?)?,
        };

        let held = |feature: AiFeature| {
            let answer = answers.answer(feature);
            match (signed_out.contains(&feature), waiting.contains(&feature)) {
                (false, false) => Some(Held::Mirrored(answer)),
                (true, false) => answer.map(Held::SignedOut),
                (false, true) => answer.map(Held::Waiting),
                (true, true) => None,
            }
        };
        let read = AiPhoneCopy {
            coach: held(AiFeature::Coach)?,
            talk: held(AiFeature::Talk)?,
            echoes: held(AiFeature::Echoes)?,
            waits_for: None,
        };
        Some(read.map(account.as_ref(), |_, held| held))
    }

    pub fn to_json(&self) -> Json {
        let names = |is_listed: fn(Held) -> bool| {
            let listed =
                AiFeature::all().into_iter().filter(|feature| is_listed(self.held(*feature)));
            Json::Array(listed.map(|feature| Json::String(feature.name().into())).collect())
        };
        let pending = self.waits_for.as_ref().map_or(Json::Null, |account| {
            ObjectBuilder::new()
                .str("account", account.as_str())
                .json("features", names(Held::is_waiting))
                .object()
        });

        ObjectBuilder::new()
            .json("answers", self.answers().to_json())
            .json(
                "givenSignedOut",
                names(|held| matches!(held, Held::SignedOut(_))),
            )
            .json("pending", pending)
            .object()
    }

    fn held(&self, feature: AiFeature) -> Held {
        match feature {
            AiFeature::Coach => self.coach,
            AiFeature::Talk => self.talk,
            AiFeature::Echoes => self.echoes,
        }
    }

    fn waiting_for_others(&self, account: &AccountId) -> Vec<AiFeature> {
        if self.waits_for.as_ref() == Some(account) {
            return Vec::new();
        }

        AiFeature::all().into_iter().filter(|feature| self.held(*feature).is_waiting()).collect()
    }

    // An account is named only while something waits for it.
    fn map(
        &self,
        account: Option<&AccountId>,
        held: impl Fn(AiFeature, Held) -> Held,
    ) -> AiPhoneCopy {
        let coach = held(AiFeature::Coach, self.coach);
        let talk = held(AiFeature::Talk, self.talk);
        let echoes = held(AiFeature::Echoes, self.echoes);
        let is_waiting = [coach, talk, echoes].into_iter().any(Held::is_waiting);

        AiPhoneCopy {
            coach,
            talk,
            echoes,
            waits_for: account.filter(|_| is_waiting).cloned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_core::jcs::Canonical;

    use super::*;

    // Each case of a file, by its name, its input and what is expected of it.
    fn cases(file: &str) -> Vec<(String, Json, Json)> {
        let file = Json::parse(file.as_bytes()).unwrap();
        let case = |case: &Json| {
            let name = case.get("name").unwrap().as_str().unwrap().to_owned();
            (
                name,
                case.get("input").unwrap().clone(),
                case.get("expect").unwrap().clone(),
            )
        };
        file.as_array().unwrap().iter().map(case).collect()
    }

    fn copy(input: &Json) -> AiPhoneCopy {
        AiPhoneCopy::parse(input.get("device").unwrap()).unwrap()
    }

    fn feature(input: &Json) -> AiFeature {
        AiFeature::parse(input.get("feature").unwrap()).unwrap()
    }

    fn ask(asked: &Json) -> AiAsk {
        let usage = match feature(asked) {
            AiFeature::Coach => AiUse::SendToCoach,
            AiFeature::Talk => AiUse::PressTalk,
            AiFeature::Echoes => AiUse::OpenJournal,
        };
        AiAsk::new(usage)
    }

    fn write(write: &AiWrite) -> Json {
        let answer = write.answer().to_json();
        answer
            .as_object()
            .map(|answer| {
                Json::Object(
                    answer.with_member("feature", Json::String(write.feature().name().into())),
                )
            })
            .unwrap()
    }

    fn names(features: &[AiFeature]) -> Json {
        Json::Array(features.iter().map(|feature| Json::String(feature.name().into())).collect())
    }

    fn text(json: &Json) -> String {
        Canonical::new(json).into_string()
    }

    #[test]
    fn every_case_of_an_answer_holds() {
        let file = include_str!("../../../../api-contract/ai-services/answering.json");
        let cases = cases(file);
        assert_eq!(cases.len(), 9);

        for (name, input, expected) in cases {
            let account = input.get("account").unwrap().as_str();
            let account = account.map(|account| AccountId::new(account).unwrap());
            let is_on = input.get("answer").unwrap().as_str() == Some("on");
            let at = input.get("at").unwrap().as_number().unwrap().safe_count().unwrap();
            let at = EpochMillis::new(i64::try_from(at).unwrap());

            let change = copy(&input).answered(feature(&input), is_on, at, account.as_ref());
            let writes = account.map_or(Vec::new(), |account| change.copy.writes(&account));
            let sent = writes.iter().find(|write| write.feature() == feature(&input));
            let told = ObjectBuilder::new()
                .json("device", change.copy.to_json())
                .json("write", sent.map_or(Json::Null, write))
                .json("dropped", names(&change.dropped))
                .object();
            assert_eq!(text(&told), text(&expected), "{name}");
        }
    }

    #[test]
    fn every_case_of_a_sign_in_holds() {
        let file = include_str!("../../../../api-contract/ai-services/sign-in-merge.json");
        let cases = cases(file);
        assert_eq!(cases.len(), 15);

        for (name, input, expected) in cases {
            let account = input.get("account").unwrap();
            let id = AccountId::new(account.get("id").unwrap().as_str().unwrap()).unwrap();

            let read = AiAnswers::parse(account.get("answers").unwrap());
            let (change, writes) = match read {
                None => (copy(&input).signed_in(&id), Vec::new()),
                Some(read) => {
                    let change = copy(&input).merged(&read, &id);
                    let writes = change.copy.writes(&id);
                    (change, writes)
                }
            };
            let told = ObjectBuilder::new()
                .json("device", change.copy.to_json())
                .json("writes", Json::Array(writes.iter().map(write).collect()))
                .json("dropped", names(&change.dropped))
                .object();
            assert_eq!(text(&told), text(&expected), "{name}");
        }
    }

    #[test]
    fn every_case_of_a_reply_holds() {
        let file = include_str!("../../../../api-contract/ai-services/put-replies.json");
        let cases = cases(file);
        assert_eq!(cases.len(), 9);

        for (name, input, expected) in cases {
            let account = AccountId::new(input.get("account").unwrap().as_str().unwrap()).unwrap();
            let sent = input.get("written").unwrap();
            let written = AiWrite {
                feature: feature(sent),
                answer: AiAnswer::parse(sent).unwrap().unwrap(),
            };
            let reply = AiAnswers::parse(input.get("reply").unwrap()).unwrap();

            let told = copy(&input).told(&reply, written, &account);
            let told = ObjectBuilder::new().json("device", told.to_json()).object();
            assert_eq!(text(&told), text(&expected), "{name}");
        }
    }

    #[test]
    fn every_case_of_an_ask_and_of_its_choices_holds() {
        let asks = cases(include_str!(
            "../../../../api-contract/ai-services/asks.json"
        ));
        assert_eq!(asks.len(), 9);
        for (name, input, expected) in asks {
            let usage = match input.get("use").unwrap().as_str().unwrap() {
                "send-to-coach" => AiUse::SendToCoach,
                "press-talk" => AiUse::PressTalk,
                "open-journal" => AiUse::OpenJournal,
                other => panic!("no use is {other}"),
            };
            let answers = AiAnswers::parse(input.get("answers").unwrap()).unwrap();
            let raised = answers.ask(usage).map_or(Json::Null, |ask| {
                ObjectBuilder::new()
                    .str("feature", ask.feature().name())
                    .str("kind", if ask.is_blocking() { "blocking" } else { "ask" })
                    .object()
            });
            let told = ObjectBuilder::new().json("ask", raised).object();
            assert_eq!(text(&told), text(&expected), "{name}");
        }

        let choices = cases(include_str!(
            "../../../../api-contract/ai-services/choices.json"
        ));
        assert_eq!(choices.len(), 8);
        for (name, input, expected) in choices {
            let choice = match input.get("choice").unwrap().as_str().unwrap() {
                "turn_on" => AiChoice::TurnOn,
                "not_now" => AiChoice::NotNow,
                "dismissed" => AiChoice::Dismissed,
                "leave_off" => AiChoice::LeaveOff,
                other => panic!("no choice is {other}"),
            };
            let told = match ask(input.get("ask").unwrap()).chosen(choice) {
                Chosen::Answers { is_on } => {
                    ObjectBuilder::new().str("answer", if is_on { "on" } else { "off" })
                }
                Chosen::PutsOff => ObjectBuilder::new().json("answer", Json::Null),
                Chosen::NotOffered => ObjectBuilder::new().bool("error", true),
            };
            assert_eq!(text(&told.object()), text(&expected), "{name}");
        }
    }

    #[test]
    fn every_case_of_the_switches_holds() {
        let cases = cases(include_str!(
            "../../../../api-contract/ai-services/settings.json"
        ));
        assert_eq!(cases.len(), 4);

        for (name, input, expected) in cases {
            let answers = AiAnswers::parse(input.get("answers").unwrap()).unwrap();
            let switches = AiFeature::all().map(|feature| {
                ObjectBuilder::new()
                    .str("feature", feature.name())
                    .bool("on", answers.is_on(feature))
                    .object()
            });
            let told = ObjectBuilder::new().json("switches", Json::Array(switches.into())).object();
            assert_eq!(text(&told), text(&expected), "{name}");
        }
    }

    #[test]
    fn what_waits_for_one_account_is_written_to_no_other() {
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let at = EpochMillis::new(10);
        let change = AiPhoneCopy::default().answered(AiFeature::Coach, true, at, Some(&john));

        let feature = AiFeature::Coach;
        let answer = AiAnswer::new(true, at);
        assert_eq!(change.copy.writes(&john), [AiWrite { feature, answer }]);
        assert_eq!(change.copy.writes(&jane), []);
    }

    #[test]
    fn a_copy_that_contradicts_itself_is_read_as_none() {
        let coach = r#""coach":{"answer":"on","answeredAt":1}"#;
        let unasked = r#"{"answer":"unasked","answeredAt":null}"#;
        let copy = |signed_out: &str, pending: &str| {
            let answers = format!(r#"{{{coach},"talk":{unasked},"echoes":{unasked}}}"#);
            let text = format!(
                r#"{{"answers":{answers},"givenSignedOut":{signed_out},"pending":{pending}}}"#
            );
            AiPhoneCopy::parse(&Json::parse(text.as_bytes()).unwrap()).is_some()
        };
        let waits = r#"{"account":"John Doe","features":["coach"]}"#;
        let unasked_waits = r#"{"account":"John Doe","features":["talk"]}"#;

        assert!(copy(r#"["coach"]"#, "null"));
        assert!(copy("[]", waits));
        assert!(!copy(r#"["coach"]"#, waits));
        assert!(!copy(r#"["talk"]"#, "null"));
        assert!(!copy("[]", unasked_waits));
        assert!(!copy(r#"["dreams"]"#, "null"));
    }
}
