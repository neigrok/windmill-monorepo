use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use sync_core::json::{Json, ObjectBuilder};

use crate::call::AbilityRefusal;

// What a product's Coach is: its prompt, its abilities, its limits and its sentences. Plain data, which the product ships.
pub struct Profile {
    name: Box<str>,
    version: u64,
    label: Box<str>,
    system: Json,
    model: Json,
    effort: Json,
    output: Json,
    first_content: FirstContent,
    tools: Vec<Tool>,
    groups: Vec<Group>,
    limits: Limits,
    refusals: BTreeMap<Box<str>, Box<str>>,
}

pub struct Tool {
    name: Box<str>,
    wire: Json,
    is_a_write: bool,
}

// Abilities that may succeed only so many times in a turn, counted together.
pub struct Group {
    tools: Vec<Box<str>>,
    most: u64,
    code: Box<str>,
}

#[derive(Clone, Copy)]
pub struct Limits {
    model_calls: u64,
    ability_calls: u64,
    writes: u64,
}

pub struct FirstContent {
    history_prefix: Box<str>,
    context_prefix: Box<str>,
    question_prefix: Box<str>,
    empty_question: Box<str>,
}

// A profile the engine cannot run, by the first member that is wrong. It is ours, and a test of the product finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileFault(&'static str);

impl fmt::Display for ProfileFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "a Coach profile's `{}` is not one", self.0)
    }
}

impl std::error::Error for ProfileFault {}

impl Profile {
    pub const PRODUCT_REFUSED: &'static str = "product-refused";

    pub fn new(profile: &Json) -> Result<Profile, ProfileFault> {
        let version = Profile::count(profile, "version")?;
        let system = Profile::member(profile, "system")?;
        let is_prompt = |prompt: &[Json]| prompt.iter().all(|part| part.as_str().is_some());
        if version == 0 {
            return Err(ProfileFault("version"));
        }
        if !system.as_array().is_some_and(is_prompt) {
            return Err(ProfileFault("system"));
        }
        Profile::text(profile, "model")?;
        Profile::text(profile, "effort")?;

        let tools = Profile::list(profile, "tools")?.iter().map(Tool::new);
        let tools = tools.collect::<Result<Vec<Tool>, ProfileFault>>()?;
        let names: BTreeSet<&str> = tools.iter().map(Tool::name).collect();
        if names.len() != tools.len() {
            return Err(ProfileFault("tools"));
        }

        let groups = Profile::list(profile, "groups")?.iter().map(Group::new);
        let groups = groups.collect::<Result<Vec<Group>, ProfileFault>>()?;
        let mut grouped = groups.iter().flat_map(|group| &group.tools);
        if !grouped.all(|tool| names.contains(&**tool)) {
            return Err(ProfileFault("groups"));
        }

        Ok(Profile {
            name: Profile::label_text(profile, "name")?,
            version,
            label: Profile::label_text(profile, "label")?,
            system: system.clone(),
            model: Profile::member(profile, "model")?.clone(),
            effort: Profile::member(profile, "effort")?.clone(),
            output: Profile::output(profile)?,
            first_content: FirstContent::new(Profile::member(profile, "firstContent")?)?,
            limits: Limits::new(Profile::member(profile, "limits")?)?,
            refusals: Profile::refusals(profile)?,
            tools,
            groups,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn first_content(&self) -> &FirstContent {
        &self.first_content
    }

    pub fn tool(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|tool| &*tool.name == name)
    }

    // The code itself where the profile has a sentence for it. Any other is no word of the profile's, so nobody hears it.
    pub fn refusal_code(&self, code: &str) -> &str {
        match self.refusals.get_key_value(code) {
            Some((known, _)) => known,
            None => Profile::PRODUCT_REFUSED,
        }
    }

    // What the model reads of a refusal. One whose code is none of the profile's says nothing more.
    pub fn refusal(&self, refusal: &AbilityRefusal) -> Json {
        let code = self.refusal_code(refusal.code());
        let sentence = self.refusals.get(code).map_or(code, |sentence| sentence);
        let told = ObjectBuilder::new().str("code", code).str("message", sentence);
        if code != refusal.code() {
            return told.object();
        }

        let told = match refusal.about() {
            Some(about) => told.str("id", about),
            None => told,
        };
        match refusal.at() {
            Some(at) => told.count("at", u64::try_from(at).unwrap_or(u64::MAX)).object(),
            None => told.object(),
        }
    }

    // Everything of a request but its messages, which are the turn's.
    pub fn request(&self, messages: Vec<Json>) -> Json {
        let tools = self.tools.iter().map(|tool| tool.wire.clone()).collect();

        ObjectBuilder::new()
            .json("model", self.model.clone())
            .json("system", self.system.clone())
            .json("tools", Json::Array(tools))
            .json("messages", Json::Array(messages.into()))
            .json("effort", self.effort.clone())
            .bool("cache", true)
            .json("output", self.output.clone())
            .object()
    }

    fn output(profile: &Json) -> Result<Json, ProfileFault> {
        let output = Profile::member(profile, "output")?;
        let most = Profile::count(output, "maxTokens")?;
        let least = Profile::member(output, "minTokens")?;
        let is_a_floor = match least {
            Json::Null => true,
            Json::Bool(_)
            | Json::Number(_)
            | Json::String(_)
            | Json::Array(_)
            | Json::Object(_) => Profile::count(output, "minTokens")? <= most,
        };
        if most == 0 || !is_a_floor {
            return Err(ProfileFault("output"));
        }

        Ok(ObjectBuilder::new()
            .count("maxTokens", most)
            .json("minTokens", least.clone())
            .json("schema", Json::Null)
            .object())
    }

    fn refusals(profile: &Json) -> Result<BTreeMap<Box<str>, Box<str>>, ProfileFault> {
        let fault = ProfileFault("refusals");
        let refusals = Profile::member(profile, "refusals")?.as_object().ok_or(fault)?;

        let sentences = refusals.members().iter().map(|(code, sentence)| {
            let sentence = sentence.as_str().filter(|_| Profile::is_label(code)).ok_or(fault)?;
            Ok((code.clone(), sentence.into()))
        });
        sentences.collect()
    }

    fn member<'a>(value: &'a Json, name: &'static str) -> Result<&'a Json, ProfileFault> {
        value.get(name).ok_or(ProfileFault(name))
    }

    fn text(value: &Json, name: &'static str) -> Result<Box<str>, ProfileFault> {
        let text = Profile::member(value, name)?.as_str();
        text.map(Box::from).ok_or(ProfileFault(name))
    }

    fn label_text(value: &Json, name: &'static str) -> Result<Box<str>, ProfileFault> {
        let text = Profile::text(value, name)?;
        Profile::is_label(&text).then_some(text).ok_or(ProfileFault(name))
    }

    fn count(value: &Json, name: &'static str) -> Result<u64, ProfileFault> {
        let count = Profile::member(value, name)?.as_number();
        count.and_then(|count| count.safe_count()).ok_or(ProfileFault(name))
    }

    fn list<'a>(value: &'a Json, name: &'static str) -> Result<&'a [Json], ProfileFault> {
        Profile::member(value, name)?.as_array().ok_or(ProfileFault(name))
    }

    fn is_label(text: &str) -> bool {
        let is_plain =
            |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_');
        (1..=64).contains(&text.len()) && text.bytes().all(is_plain)
    }
}

impl Tool {
    fn new(tool: &Json) -> Result<Tool, ProfileFault> {
        let name = Profile::label_text(tool, "name")?;
        let mut wire = ObjectBuilder::new()
            .str("name", &name)
            .str("description", &Profile::text(tool, "description")?)
            .json("input", Profile::member(tool, "input")?.clone());
        // Whether the provider holds the call to its schema. A tool that does not say leaves it to the service.
        if let Some(strict) = tool.get("strict") {
            wire = wire.bool("strict", strict.as_bool().ok_or(ProfileFault("strict"))?);
        }

        let is_a_write = Profile::member(tool, "countsAsWrite")?.as_bool();
        Ok(Tool {
            name,
            wire: wire.object(),
            is_a_write: is_a_write.ok_or(ProfileFault("countsAsWrite"))?,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_a_write(&self) -> bool {
        self.is_a_write
    }
}

impl Group {
    fn new(group: &Json) -> Result<Group, ProfileFault> {
        let tools = Profile::list(group, "tools")?.iter();
        let tools = tools.map(|tool| tool.as_str().map(Box::from).ok_or(ProfileFault("groups")));

        Ok(Group {
            tools: tools.collect::<Result<Vec<Box<str>>, ProfileFault>>()?,
            most: Profile::count(group, "maxSuccesses")?,
            code: Profile::label_text(group, "code")?,
        })
    }

    pub fn holds(&self, tool: &str) -> bool {
        self.tools.iter().any(|name| &**name == tool)
    }

    pub fn most(&self) -> u64 {
        self.most
    }

    pub fn code(&self) -> &str {
        &self.code
    }
}

impl Limits {
    fn new(limits: &Json) -> Result<Limits, ProfileFault> {
        let model_calls = Profile::count(limits, "modelCalls")?;
        if model_calls == 0 {
            return Err(ProfileFault("modelCalls"));
        }

        Ok(Limits {
            model_calls,
            ability_calls: Profile::count(limits, "abilityCalls")?,
            writes: Profile::count(limits, "writes")?,
        })
    }

    pub fn model_calls(self) -> u64 {
        self.model_calls
    }

    pub fn ability_calls(self) -> u64 {
        self.ability_calls
    }

    pub fn writes(self) -> u64 {
        self.writes
    }
}

impl FirstContent {
    fn new(content: &Json) -> Result<FirstContent, ProfileFault> {
        Ok(FirstContent {
            history_prefix: Profile::text(content, "historyPrefix")?,
            context_prefix: Profile::text(content, "contextPrefix")?,
            question_prefix: Profile::text(content, "questionPrefix")?,
            empty_question: Profile::text(content, "emptyQuestion")?,
        })
    }

    pub fn history(&self, history: &str) -> String {
        format!("{}{history}", self.history_prefix)
    }

    pub fn context(&self, context: &str) -> String {
        format!("{}{context}", self.context_prefix)
    }

    // A question may be a picture alone.
    pub fn question(&self, question: &str) -> String {
        if question.is_empty() {
            return self.empty_question.to_string();
        }
        format!("{}{question}", self.question_prefix)
    }
}
