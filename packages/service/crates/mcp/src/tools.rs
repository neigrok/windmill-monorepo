use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;

use serde::{Serialize, Serializer};
use serde_json::{Map, Value, json};
use sync_core::id::AccountId;

use crate::arguments::Arguments;
use crate::protocol::Named;
use crate::wire::{Quoted, WireText};

// What a product puts behind the protocol: the catalogue its server lists, and the answer to each call of its tools.
pub trait Tools: Send + Sync {
    // The product's own value for each of its tools, which the endpoint hands back with a call.
    type Tool: Copy + Send + Sync;

    fn catalogue(&self) -> Result<Catalogue<Self::Tool>, CatalogueError>;

    // A call the endpoint admitted: its caller holds the tool's grant, and it sent only keys the tool declares.
    fn call(
        &self,
        tool: Self::Tool,
        arguments: &Arguments<'_>,
        caller: &Caller,
    ) -> impl Future<Output = Result<ToolAnswer, ToolRefusal>> + Send;
}

// What the agent that calls is named, empty where no one named it: a person's words, so it prints as none of them.
#[derive(Clone, PartialEq, Eq)]
pub struct AgentName(Box<str>);

impl AgentName {
    pub fn new(name: &str) -> AgentName {
        AgentName(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AgentName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AgentName(..)")
    }
}

// The platform's id of the credential a caller sent, which its revocation names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CredentialKey(Box<str>);

impl CredentialKey {
    pub fn new(id: &str) -> CredentialKey {
        CredentialKey(id.into())
    }

    // For a record of which connection asked for something, which a later call of the same one may replace.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Who calls: the account, the credential it is known by, its agent's name and its grants as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    account: AccountId,
    credential: CredentialKey,
    agent: AgentName,
    grants: Vec<String>,
}

impl Caller {
    pub fn new(
        account: AccountId,
        credential: CredentialKey,
        agent: AgentName,
        grants: Vec<String>,
    ) -> Caller {
        Caller {
            account,
            credential,
            agent,
            grants,
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn credential(&self) -> &CredentialKey {
        &self.credential
    }

    // For a record of whose work this is, as `Added by Big laptop`; a line or a report never names it.
    pub fn agent(&self) -> &AgentName {
        &self.agent
    }

    // No grant implies another: each is held by its own name, `garden:read`, or not at all.
    pub fn holds(&self, grant: &str) -> bool {
        self.grants.iter().any(|held| held == grant)
    }
}

// What a server serves: what it says of itself, the grants it takes, its tools in the order it lists them, its documents.
#[derive(Clone, Debug, PartialEq)]
pub struct Catalogue<T> {
    server: ServerCard,
    grants: Vec<&'static str>,
    tools: Vec<DeclaredTool<T>>,
    resources: Vec<Resource>,
}

impl<T: Copy> Catalogue<T> {
    // Refused where a tool could never be called, or could be called with keys it does not declare.
    pub fn new(
        server: ServerCard,
        grants: Vec<&'static str>,
        tools: Vec<DeclaredTool<T>>,
        resources: Vec<Resource>,
    ) -> Result<Self, CatalogueError> {
        let mut named = BTreeSet::new();
        for tool in &tools {
            if !grants.contains(&tool.grant) {
                return Err(CatalogueError::GrantUnpublished {
                    tool: tool.public_name.clone(),
                    grant: tool.grant,
                });
            }
            if !tool.entry.get("inputSchema").is_some_and(Value::is_object) {
                return Err(CatalogueError::NoInputSchema {
                    tool: tool.public_name.clone(),
                });
            }
            if !named.insert(tool.public_name.as_str()) {
                return Err(CatalogueError::NamedTwice {
                    tool: tool.public_name.clone(),
                });
            }
        }

        Ok(Catalogue {
            server,
            grants,
            tools,
            resources,
        })
    }

    pub fn server(&self) -> ServerCard {
        self.server
    }

    pub fn grants(&self) -> &[&'static str] {
        &self.grants
    }

    // Whether the caller holds any of its grants: one who holds none is told nothing of this server.
    pub fn opens_to(&self, caller: &Caller) -> bool {
        self.grants.iter().any(|grant| caller.holds(grant))
    }

    pub fn tools(&self) -> &[DeclaredTool<T>] {
        &self.tools
    }

    pub fn tool(&self, public_name: &str) -> Option<&DeclaredTool<T>> {
        self.tools.iter().find(|tool| tool.public_name == public_name)
    }

    pub fn resources(&self) -> &[Resource] {
        &self.resources
    }

    pub fn resource(&self, uri: &str) -> Option<&Resource> {
        self.resources.iter().find(|resource| resource.uri == uri)
    }
}

// Why a server would serve its tools wrongly, so it does not start: each names the tool to mend, as agents call it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogueError {
    // A client asks for the grants published, so none could ever call it.
    GrantUnpublished { tool: String, grant: &'static str },
    // Its undeclared keys would pass.
    NoInputSchema { tool: String },
    // The second would never be reached.
    NamedTwice { tool: String },
}

impl fmt::Display for CatalogueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GrantUnpublished { tool, grant } => write!(
                formatter,
                "{tool} needs {grant}, which is not among the grants its server publishes"
            ),
            Self::NoInputSchema { tool } => write!(
                formatter,
                "{tool} declares no inputSchema, so a key it does not take would pass"
            ),
            Self::NamedTwice { tool } => {
                write!(
                    formatter,
                    "two tools are named {tool}, and only one would be called"
                )
            }
        }
    }
}

impl Error for CatalogueError {}

// What a server says of itself to a client that initializes: its name, its version, and how its tools are to be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerCard {
    name: &'static str,
    version: &'static str,
    instructions: &'static str,
}

impl ServerCard {
    pub fn new(
        name: &'static str,
        version: &'static str,
        instructions: &'static str,
    ) -> ServerCard {
        ServerCard {
            name,
            version,
            instructions,
        }
    }

    pub fn name(self) -> &'static str {
        self.name
    }

    pub fn version(self) -> &'static str {
        self.version
    }

    pub fn instructions(self) -> &'static str {
        self.instructions
    }
}

// One tool as its server lists it, which its calls are held to: the grant it needs and the keys its schema declares.
#[derive(Clone, Debug, PartialEq)]
pub struct DeclaredTool<T> {
    tool: T,
    name: &'static str,
    grant: &'static str,
    public_name: String,
    entry: Map<String, Value>,
    listed: bool,
}

impl<T: Copy> DeclaredTool<T> {
    // `name` is what its lines count it by, `entry` its tools/list entry, which names it to agents.
    pub fn new(tool: T, name: &'static str, grant: &'static str, entry: Value) -> DeclaredTool<T> {
        let Value::Object(entry) = entry else {
            unreachable!("the tools/list entry of {name} is an object");
        };
        let Some(Value::String(public_name)) = entry.get("name") else {
            unreachable!("the tools/list entry of {name} names the tool");
        };

        DeclaredTool {
            tool,
            name,
            grant,
            public_name: public_name.clone(),
            entry,
            listed: true,
        }
    }

    // One not listed answers a call as any other does: a program calls it by a name it knows, and no agent is offered it.
    pub fn with_listed(self, listed: bool) -> DeclaredTool<T> {
        DeclaredTool { listed, ..self }
    }

    pub fn tool(&self) -> T {
        self.tool
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn grant(&self) -> &'static str {
        self.grant
    }

    pub fn public_name(&self) -> &str {
        &self.public_name
    }

    pub fn entry(&self) -> &Map<String, Value> {
        &self.entry
    }

    // Whether tools/list tells the caller of it.
    pub fn is_listed_to(&self, caller: &Caller) -> bool {
        self.listed && caller.holds(self.grant)
    }

    // What every call passes before its tool reads it: the grant first, then only keys the schema declares.
    pub fn admit<'a>(
        &self,
        caller: &Caller,
        sent: &'a Value,
    ) -> Result<Arguments<'a>, ToolRefusal> {
        if !caller.holds(self.grant) {
            let refusal = CallRefusal::NotGranted { grant: self.grant };
            return Err(refusal.named(&self.public_name));
        }

        let schema = self.entry.get("inputSchema").unwrap_or(&Value::Null);
        Arguments::declared(schema, sent)
            .and_then(|()| Arguments::new(sent))
            .map_err(|refusal| refusal.named(&self.public_name))
    }

    // What every answer passes before it is sent: one past the cap is refused by what its call has done.
    pub fn fit(&self, answer: ToolAnswer) -> Result<ToolAnswer, ToolRefusal> {
        if answer.bytes <= ToolAnswer::MOST_BYTES {
            return Ok(answer);
        }

        let refusal = match answer.effect {
            Effect::Read => CallRefusal::ReadTooLong {
                bytes: answer.bytes,
                less: self.less(),
            },
            Effect::Change { shown_by } => CallRefusal::ReplyTooLong { shown_by },
        };
        Err(refusal.named(&self.public_name))
    }

    // What a call of it may ask less by, in words: only what its schema takes, so a tool may have none.
    pub fn less(&self) -> Option<&'static str> {
        let schema = self.entry.get("inputSchema");
        let properties = schema.and_then(|schema| schema.get("properties"));
        let takes = |key: &str| properties.is_some_and(|keys| keys.get(key).is_some());

        match (takes("fields"), takes("limit")) {
            (true, true) => Some("fewer fields or a smaller limit"),
            (true, false) => Some("fewer fields"),
            (false, true) => Some("a smaller limit"),
            (false, false) => None,
        }
    }
}

// A document the endpoint serves beside its tools, which costs an agent no tool slot.
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    uri: String,
    entry: Map<String, Value>,
    text: &'static str,
}

impl Resource {
    // `entry` is its resources/list entry, which names the uri it is read by.
    pub fn new(entry: Value, text: &'static str) -> Resource {
        let Value::Object(entry) = entry else {
            unreachable!("a document's resources/list entry is an object");
        };
        let Some(Value::String(uri)) = entry.get("uri") else {
            unreachable!("a document's resources/list entry names its uri");
        };

        Resource {
            uri: uri.clone(),
            entry,
            text,
        }
    }

    pub fn uri(&self) -> &str {
        &self.uri
    }

    pub fn entry(&self) -> &Map<String, Value> {
        &self.entry
    }

    // The resources/read contents.
    pub fn contents(&self) -> Value {
        json!({"uri": self.uri, "mimeType": self.entry.get("mimeType"), "text": self.text})
    }
}

// What a call has done by the time its answer is known, which one too long to send must still say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Read,
    // What the call changed is read with the tool named here.
    Change { shown_by: &'static str },
}

// A tool's answer as its client reads it, its JSON as text and as `structuredContent`, with what its call has done.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolAnswer {
    answer: Value,
    effect: Effect,
    bytes: usize,
}

impl ToolAnswer {
    // The most the endpoint sends: over a product's longest page, within the least room a service gives its agents.
    pub const MOST_BYTES: usize = 16 * 1024 * 1024;

    pub fn new(answer: Value, effect: Effect) -> ToolAnswer {
        let bytes = WireText::length(&ToolResult::new(&answer));
        ToolAnswer {
            answer,
            effect,
            bytes,
        }
    }

    // What the answer takes on the wire, for a tool that holds its answers to a budget of its own.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

impl Serialize for ToolAnswer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ToolResult::new(&self.answer).serialize(serializer)
    }
}

// The tools/call result an answer is sent as, its keys in the order the wire writes them.
#[derive(Serialize)]
struct ToolResult<'a> {
    content: [TextContent<'a>; 1],
    #[serde(rename = "isError")]
    is_error: bool,
    #[serde(rename = "structuredContent")]
    structured_content: &'a Value,
}

impl<'a> ToolResult<'a> {
    fn new(answer: &'a Value) -> ToolResult<'a> {
        let text = TextContent {
            text: Quoted::new(answer),
            kind: "text",
        };

        ToolResult {
            content: [text],
            is_error: false,
            structured_content: answer,
        }
    }
}

#[derive(Serialize)]
struct TextContent<'a> {
    text: Quoted<'a, Value>,
    #[serde(rename = "type")]
    kind: &'static str,
}

// Why a tool answered no JSON: the sentence its caller reads, the code it is counted under, and what the log alone keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolRefusal {
    sentence: String,
    outcome: &'static str,
    detail: Option<String>,
}

impl ToolRefusal {
    // The sentence whole, opening with the tool's public name, the name the call sent.
    pub fn new(sentence: String, outcome: &'static str) -> ToolRefusal {
        ToolRefusal {
            sentence,
            outcome,
            detail: None,
        }
    }

    // What failed inside the server, which the caller is not told; it holds none of a person's words.
    pub fn with_detail(self, detail: String) -> ToolRefusal {
        ToolRefusal {
            detail: Some(detail),
            ..self
        }
    }

    pub fn sentence(&self) -> &str {
        &self.sentence
    }

    pub fn outcome(&self) -> &'static str {
        self.outcome
    }

    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    pub fn into_result(self) -> Value {
        json!({"content": [{"type": "text", "text": self.sentence}], "isError": true})
    }
}

// Why a call of any product's is answered no JSON whatever its tool: unread, not begun, answered past the cap, or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallRefusal {
    NoSuchTool,
    NotGranted {
        grant: &'static str,
    },
    Busy,
    // `less` is what the tool's calls may ask less by, none where its schema takes nothing of the kind.
    ReadTooLong {
        bytes: usize,
        less: Option<&'static str>,
    },
    ReplyTooLong {
        shown_by: &'static str,
    },
    Failed,
}

impl CallRefusal {
    // The refusal of the tool called `public_name`, or of a name no tool has, which is said back in part where it is long.
    pub fn named(self, public_name: &str) -> ToolRefusal {
        let sentence = format!("{}: {self}", Named::new(public_name));
        ToolRefusal::new(sentence, self.outcome())
    }

    pub fn outcome(self) -> &'static str {
        match self {
            CallRefusal::NoSuchTool => "no-such-tool",
            CallRefusal::NotGranted { .. } => "not-granted",
            CallRefusal::Busy => "busy",
            CallRefusal::ReadTooLong { .. } | CallRefusal::ReplyTooLong { .. } => "answer-too-long",
            CallRefusal::Failed => "failed",
        }
    }
}

impl fmt::Display for CallRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallRefusal::NoSuchTool => write!(
                formatter,
                "no such tool on this server — call tools/list for the whole surface."
            ),
            CallRefusal::NotGranted { grant } => write!(
                formatter,
                "this connection was not granted {grant}, so it cannot run this tool. Reconnect and allow it."
            ),
            CallRefusal::Busy => write!(
                formatter,
                "the tools are busy, so this call did not begin and wrote nothing. Send the same call again."
            ),
            CallRefusal::ReadTooLong { bytes, less } => {
                write!(
                    formatter,
                    "the answer is {bytes} bytes long, and the most one call is answered with is {}",
                    ToolAnswer::MOST_BYTES
                )?;
                match less {
                    Some(less) => write!(formatter, ": ask for {less}."),
                    None => formatter.write_str("."),
                }
            }
            CallRefusal::ReplyTooLong { shown_by } => write!(
                formatter,
                "the call is done and what it changed is kept, but its answer is longer than {} bytes, the most one \
                 call is answered with, so it is not sent. Read what changed with {shown_by}.",
                ToolAnswer::MOST_BYTES
            ),
            CallRefusal::Failed => write!(
                formatter,
                "that call failed inside the server. The outcome may be uncertain; read the affected records \
                 before retrying. The detail is in the server log."
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, grant: &'static str, entry: Value) -> DeclaredTool<()> {
        let mut entry = entry;
        entry["name"] = json!(name);
        DeclaredTool::new((), "big_tool", grant, entry)
    }

    #[test]
    fn a_catalogue_refuses_a_tool_no_one_could_call_one_with_no_schema_and_two_of_one_name() {
        let card = ServerCard::new("windmill-garden", "1.0.0", "Water a bed when it is dry.");
        let schema = json!({"inputSchema": {"type": "object"}});
        let list_beds = || tool("garden_list_beds", "garden:read", schema.clone());
        let water_bed = || tool("garden_water_bed", "garden:write", schema.clone());
        let bare = tool("garden_dig", "garden:read", json!({}));

        let listed = [
            vec![list_beds()],
            vec![list_beds(), water_bed()],
            vec![list_beds(), bare],
            vec![list_beds(), list_beds()],
        ];
        let refused = listed.map(|tools| {
            let catalogue = Catalogue::new(card, vec!["garden:read"], tools, vec![]);
            catalogue.err().map(|error| error.to_string())
        });

        let refused = refused.each_ref().map(Option::as_deref);
        assert_eq!(
            refused,
            [
                None,
                Some(
                    "garden_water_bed needs garden:write, which is not among the grants its server publishes"
                ),
                Some("garden_dig declares no inputSchema, so a key it does not take would pass"),
                Some("two tools are named garden_list_beds, and only one would be called"),
            ]
        );
    }

    #[test]
    fn an_answer_is_its_json_twice_and_past_the_cap_it_is_refused_in_words_true_of_its_tool() {
        let answer = json!({"beds": ["Caf\u{e9} \"Roses\""]});
        let shown = ToolAnswer::new(answer, Effect::Read);
        let sent = WireText::new(&shown);

        // Each `x` is written twice, and the rest of this answer takes 82 bytes.
        let long = |bytes: usize| json!("x".repeat((bytes - 82) / 2));
        let taking = |name: &str, properties: Value| {
            let schema = json!({"inputSchema": {"type": "object", "properties": properties}});
            tool(name, "garden:read", schema)
        };
        let list_paths = taking("garden_list_paths", json!({"folder": {}}));
        let longest = list_paths.fit(ToolAnswer::new(long(16_777_216), Effect::Read)).unwrap();

        let watered = Effect::Change {
            shown_by: "garden_list_beds",
        };
        let past = [
            (
                taking("garden_list_beds", json!({"fields": {}, "limit": {}})),
                Effect::Read,
            ),
            (
                taking("garden_get_bed", json!({"fields": {}})),
                Effect::Read,
            ),
            (
                taking("garden_find_beds", json!({"limit": {}})),
                Effect::Read,
            ),
            (list_paths, Effect::Read),
            (
                taking("garden_water_bed", json!({"fields": {}, "limit": {}})),
                watered,
            ),
        ]
        .map(|(tool, effect)| {
            let refusal = tool.fit(ToolAnswer::new(long(16_777_218), effect)).unwrap_err();
            (refusal.sentence().to_owned(), refusal.outcome())
        });

        assert_eq!(
            sent.as_str(),
            r#"{"content":[{"text":"{\"beds\":[\"Caf\\u00e9 \\\"Roses\\\"\"]}","type":"text"}],"isError":false,"structuredContent":{"beds":["Caf\u00e9 \"Roses\""]}}"#
        );
        assert_eq!(
            [shown.bytes(), longest.bytes()],
            [sent.as_str().len(), 16_777_216]
        );
        let refused = [
            "garden_list_beds: the answer is 16777218 bytes long, and the most one call is answered with is \
             16777216: ask for fewer fields or a smaller limit.",
            "garden_get_bed: the answer is 16777218 bytes long, and the most one call is answered with is \
             16777216: ask for fewer fields.",
            "garden_find_beds: the answer is 16777218 bytes long, and the most one call is answered with is \
             16777216: ask for a smaller limit.",
            "garden_list_paths: the answer is 16777218 bytes long, and the most one call is answered with is \
             16777216.",
            "garden_water_bed: the call is done and what it changed is kept, but its answer is longer than 16777216 \
             bytes, the most one call is answered with, so it is not sent. Read what changed with garden_list_beds.",
        ];
        assert_eq!(
            past,
            refused.map(|sentence| (sentence.to_owned(), "answer-too-long"))
        );
    }
}
