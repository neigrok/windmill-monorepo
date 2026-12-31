use std::time::Instant;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::protocol::{PostedBody, RpcError, TransportRefusal};
use crate::protocol_version::ProtocolVersion;
use crate::tools::{
    CallRefusal, Caller, Catalogue, CatalogueError, DeclaredTool, Resource, ToolAnswer,
    ToolRefusal, Tools,
};
use crate::wire::WireText;

// A tool call as its line counts it: the tool, its outcome code, and a failure's detail, which holds none of a person's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Called {
    tool: Option<&'static str>,
    outcome: &'static str,
    failure: Option<String>,
}

impl Called {
    pub fn new(
        tool: Option<&'static str>,
        outcome: &'static str,
        failure: Option<String>,
    ) -> Called {
        Called {
            tool,
            outcome,
            failure,
        }
    }

    // The name the tool is counted by, none where the name sent is no tool's.
    pub fn tool(&self) -> Option<&'static str> {
        self.tool
    }

    pub fn outcome(&self) -> &'static str {
        self.outcome
    }

    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }
}

// The one line a tool call leaves, as it ends, or as it is dropped because its client has left.
struct CallLine<'a> {
    operation: &'a str,
    began: Instant,
    called: Called,
}

impl<'a> CallLine<'a> {
    fn new(operation: &'a str, tool: Option<&'static str>) -> CallLine<'a> {
        CallLine {
            operation,
            began: Instant::now(),
            called: Called::new(tool, "cut", None),
        }
    }

    fn end(mut self, answered: &Answered) {
        if let Some(called) = answered.called() {
            self.called = called.clone();
        }
    }
}

impl Drop for CallLine<'_> {
    fn drop(&mut self) {
        let tool = self.called.tool().unwrap_or("unknown_tool");

        tracing::info!(
            operation = format!("{}.{tool}", self.operation),
            outcome = self.called.outcome(),
            duration_ms = self.began.elapsed().as_millis() as u64,
            failure = self.called.failure(),
            "a tool was called"
        );
    }
}

// A request's result as its client reads it: the protocol's own, or a tool's answer.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Reply {
    Protocol(Value),
    Tool(ToolAnswer),
}

// A request's result or JSON-RPC error, with the tool call it made.
#[derive(Debug, PartialEq)]
pub struct Answered {
    result: Result<Reply, RpcError>,
    called: Option<Called>,
}

impl Answered {
    pub fn new(result: Result<Reply, RpcError>, called: Option<Called>) -> Answered {
        Answered { result, called }
    }

    // A result of the protocol's own, which called no tool.
    pub fn protocol(result: Value) -> Answered {
        Answered::new(Ok(Reply::Protocol(result)), None)
    }

    // A refusal is a result too, one that says it is an error, so that an agent reads it and mends its call.
    pub fn refused(tool: Option<&'static str>, refusal: ToolRefusal) -> Answered {
        let failure = refusal.detail().map(str::to_owned);
        let called = Called::new(tool, refusal.outcome(), failure);

        Answered::new(Ok(Reply::Protocol(refusal.into_result())), Some(called))
    }

    pub fn result(&self) -> &Result<Reply, RpcError> {
        &self.result
    }

    pub fn called(&self) -> Option<&Called> {
        self.called.as_ref()
    }

    // The answer to the request `id`, as its client reads it.
    pub fn envelope<'a>(&'a self, id: &'a Value) -> Envelope<'a> {
        Envelope {
            error: self.result.as_ref().err(),
            id,
            jsonrpc: "2.0",
            result: self.result.as_ref().ok(),
        }
    }
}

// A request's answer beside its id, its keys in the order the wire writes them.
#[derive(Debug, Serialize)]
pub struct Envelope<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'a RpcError>,
    id: &'a Value,
    jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<&'a Reply>,
}

// Where a request's answer is held, from when it is made until its client has read the last of it.
pub trait AnswerRoom: Send {
    // Holds `bytes` in place of what it held, or says why it has no room; asked before so much is written.
    fn hold(&mut self, bytes: usize) -> Result<(), TransportRefusal>;
}

// What a POST comes to: an answer, a message that has none taken, or refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Posted {
    Answered(WireText),
    Accepted,
    Refused(TransportRefusal),
}

impl Posted {
    // Written once there is room to hold it: one that finds none is not sent, whatever its call has done.
    pub fn answered<T: Serialize>(answer: &T, room: &mut impl AnswerRoom) -> Posted {
        match room.hold(WireText::length(answer)) {
            Ok(()) => Posted::Answered(WireText::new(answer)),
            Err(refusal) => Posted::Refused(refusal),
        }
    }
}

// A product's MCP endpoint without its transport: one resolved caller's message in, what it comes to out, and nothing kept between two.
pub struct Endpoint<T: Tools> {
    operation: String,
    tools: T,
    catalogue: Catalogue<T::Tool>,
}

impl<T: Tools> Endpoint<T> {
    // `operation` is what a call's line names it under: `garden.mcp` makes `list_beds` the call `garden.mcp.list_beds`.
    pub fn new(operation: String, tools: T) -> Result<Endpoint<T>, CatalogueError> {
        Ok(Endpoint {
            operation,
            catalogue: tools.catalogue()?,
            tools,
        })
    }

    pub async fn post(
        &self,
        caller: &Caller,
        body: &PostedBody,
        room: &mut impl AnswerRoom,
    ) -> Posted {
        match body {
            PostedBody::Request { id, method, params } => {
                let answered = self.answer(method, params, caller).await;

                Posted::answered(&answered.envelope(id), room)
            }
            PostedBody::Invalid { id, error } => Posted::answered(&error.answering(id), room),
            PostedBody::Unanswered => Posted::Accepted,
        }
    }

    // The version agreed, and what the server says of itself: of its tools, only to a caller it opens to.
    pub fn initialize(&self, params: &Value, caller: &Caller) -> Answered {
        let asked = &params["protocolVersion"];
        if !asked.is_null() && !asked.is_string() {
            return Answered::new(Err(RpcError::not_a_string("protocolVersion")), None);
        }

        let server = self.catalogue.server();
        let mut result = json!({
            "protocolVersion": ProtocolVersion::agreed(asked.as_str()).name(),
            "capabilities": {
                "tools": {"listChanged": false},
                "resources": {"subscribe": false, "listChanged": false},
            },
            "serverInfo": {"name": server.name(), "version": server.version()},
        });
        if self.catalogue.opens_to(caller) {
            result["instructions"] = json!(server.instructions());
        }

        Answered::protocol(result)
    }

    // One request's result or error, and the tool call it made.
    pub async fn answer(&self, method: &str, params: &Value, caller: &Caller) -> Answered {
        if !params.is_null() && !params.is_object() {
            return Answered::new(Err(RpcError::params_no_object()), None);
        }

        match method {
            "initialize" => self.initialize(params, caller),
            "ping" => Answered::protocol(json!({})),
            "tools/list" => {
                let tools: Vec<&Map<String, Value>> = self
                    .catalogue
                    .tools()
                    .iter()
                    .filter(|tool| tool.is_listed_to(caller))
                    .map(DeclaredTool::entry)
                    .collect();
                Answered::protocol(json!({"tools": tools}))
            }
            "resources/list" => {
                let resources: Vec<&Map<String, Value>> = self
                    .catalogue
                    .resources()
                    .iter()
                    .filter(|_| self.catalogue.opens_to(caller))
                    .map(Resource::entry)
                    .collect();
                Answered::protocol(json!({"resources": resources}))
            }
            "resources/read" => {
                let uri = &params["uri"];
                if !uri.is_null() && !uri.is_string() {
                    return Answered::new(Err(RpcError::not_a_string("uri")), None);
                }
                let uri = uri.as_str().unwrap_or_default();
                let told = self.catalogue.opens_to(caller);
                match self.catalogue.resource(uri).filter(|_| told) {
                    Some(resource) => {
                        Answered::protocol(json!({"contents": [resource.contents()]}))
                    }
                    None => Answered::new(Err(RpcError::no_such_resource(uri)), None),
                }
            }
            "resources/templates/list" => Answered::protocol(json!({"resourceTemplates": []})),
            "tools/call" => {
                let name = &params["name"];
                if !name.is_null() && !name.is_string() {
                    return Answered::new(Err(RpcError::not_a_string("name")), None);
                }
                let Some(name) = name.as_str().filter(|name| !name.is_empty()) else {
                    return Answered::new(Err(RpcError::no_tool_named()), None);
                };

                let none_sent = json!({});
                let arguments = params.get("arguments").unwrap_or(&none_sent);
                self.call(name, arguments, caller).await
            }
            unknown => Answered::new(Err(RpcError::unknown_method(unknown)), None),
        }
    }

    // One tool call: the gate, then the tool, each refusal opening with the name the call sent.
    pub async fn call(&self, name: &str, arguments: &Value, caller: &Caller) -> Answered {
        let declared = self.catalogue.tool(name);
        let tool = declared.map(DeclaredTool::name);
        let line = CallLine::new(&self.operation, tool);

        let answer = match declared {
            Some(declared) => match declared.admit(caller, arguments) {
                Ok(arguments) => {
                    let answered = self.tools.call(declared.tool(), &arguments, caller).await;
                    answered.and_then(|answer| declared.fit(answer))
                }
                Err(refusal) => Err(refusal),
            },
            None => Err(CallRefusal::NoSuchTool.named(name)),
        };
        let answered = match answer {
            Ok(answer) => {
                let called = Called::new(tool, "ok", None);
                Answered::new(Ok(Reply::Tool(answer)), Some(called))
            }
            Err(refusal) => Answered::refused(tool, refusal),
        };

        line.end(&answered);
        answered
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::AccountId;

    use super::*;
    use crate::arguments::Arguments;
    use crate::tools::{AgentName, CredentialKey, Effect, ServerCard};

    #[derive(Clone, Copy)]
    enum GardenTool {
        ListBeds,
        WaterBed,
        ReadGauge,
    }

    // A made-up product of two tools, one more its pump alone calls, and one document. It waters its lawn at length, and no other bed has a pump.
    struct Garden;

    impl Tools for Garden {
        type Tool = GardenTool;

        fn catalogue(&self) -> Result<Catalogue<GardenTool>, CatalogueError> {
            let server = ServerCard::new("windmill-garden", "1.0.0", "Water a bed when it is dry.");
            let list_beds = json!({
                "name": "garden_list_beds",
                "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            });
            let water_bed = json!({
                "name": "garden_water_bed",
                "inputSchema": {
                    "type": "object",
                    "properties": {"bed": {"type": "string"}},
                    "required": ["bed"],
                    "additionalProperties": false,
                },
            });
            let read_gauge = json!({
                "name": "garden_read_gauge",
                "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            });
            let almanac =
                json!({"uri": "garden://almanac", "name": "almanac", "mimeType": "text/plain"});

            Catalogue::new(
                server,
                vec!["garden:read", "garden:write"],
                vec![
                    DeclaredTool::new(GardenTool::ListBeds, "list_beds", "garden:read", list_beds),
                    DeclaredTool::new(GardenTool::WaterBed, "water_bed", "garden:write", water_bed),
                    DeclaredTool::new(
                        GardenTool::ReadGauge,
                        "read_gauge",
                        "garden:read",
                        read_gauge,
                    )
                    .with_listed(false),
                ],
                vec![Resource::new(almanac, "Water at dawn.")],
            )
        }

        async fn call(
            &self,
            tool: GardenTool,
            arguments: &Arguments<'_>,
            caller: &Caller,
        ) -> Result<ToolAnswer, ToolRefusal> {
            match tool {
                GardenTool::ReadGauge => {
                    Ok(ToolAnswer::new(json!({"millimetres": 12}), Effect::Read))
                }
                GardenTool::ListBeds => {
                    Ok(ToolAnswer::new(json!({"beds": ["Roses"]}), Effect::Read))
                }
                GardenTool::WaterBed => {
                    let bed = arguments
                        .required_string("bed", Some(16))
                        .map_err(|refusal| refusal.named("garden_water_bed"))?;
                    if bed == "Big lawn" {
                        let watered = Effect::Change {
                            shown_by: "garden_list_beds",
                        };
                        return Ok(ToolAnswer::new(json!("x".repeat(8_388_608)), watered));
                    }

                    let detail = format!("no pump for {}", caller.account().as_str());
                    Err(CallRefusal::Failed.named("garden_water_bed").with_detail(detail))
                }
            }
        }
    }

    // As many bytes as are free, whatever is held.
    struct Room {
        free: usize,
    }

    impl AnswerRoom for Room {
        fn hold(&mut self, bytes: usize) -> Result<(), TransportRefusal> {
            match bytes > self.free {
                true => Err(TransportRefusal::NoAnswerRoom),
                false => Ok(()),
            }
        }
    }

    fn garden() -> Endpoint<Garden> {
        Endpoint::new("garden.mcp".to_owned(), Garden).unwrap()
    }

    // A message's answer as it is posted, in a room with place for any.
    fn answered(answer: &Value) -> Posted {
        Posted::answered(answer, &mut Room { free: usize::MAX })
    }

    fn caller(grants: &[&str]) -> Caller {
        Caller::new(
            AccountId::new("ann").unwrap(),
            CredentialKey::new("k-ann"),
            AgentName::new("Big laptop"),
            grants.iter().map(|grant| (*grant).to_owned()).collect(),
        )
    }

    #[tokio::test]
    async fn initialize_agrees_a_version_and_tells_of_its_tools_only_a_caller_it_opens_to() {
        let endpoint = garden();
        let reader = caller(&["garden:read"]);
        let stranger = caller(&["orchard:read"]);
        let march = json!({"protocolVersion": "2025-03-26"});
        let asked = [
            (&reader, &march),
            (&stranger, &march),
            (&reader, &json!({"protocolVersion": 7})),
        ];

        let answers = asked.map(|(caller, params)| {
            let answered = endpoint.initialize(params, caller);
            json!(answered.envelope(&json!(1)))
        });

        let initialized = |instructions: Value| {
            let mut result = json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {
                    "tools": {"listChanged": false},
                    "resources": {"subscribe": false, "listChanged": false},
                },
                "serverInfo": {"name": "windmill-garden", "version": "1.0.0"},
            });
            if !instructions.is_null() {
                result["instructions"] = instructions;
            }
            json!({"jsonrpc": "2.0", "id": 1, "result": result})
        };
        assert_eq!(
            answers,
            [
                initialized(json!("Water a bed when it is dry.")),
                initialized(Value::Null),
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "error": {"code": -32602, "message": "\"protocolVersion\" must be a string"},
                }),
            ]
        );
    }

    #[tokio::test]
    async fn a_message_is_answered_or_taken_in_silence_by_what_it_is() {
        let endpoint = garden();
        let reader = caller(&["garden:read"]);
        let sent: [&[u8]; 5] = [
            br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
            br#"{"jsonrpc":"2.0","id":2,"result":{}}"#,
            br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            br#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":7}}"#,
            br#"{"jsonrpc":"2.0","id":5}"#,
        ];

        let mut posted = Vec::new();
        for body in sent {
            let body = PostedBody::new(body).unwrap();
            let mut room = Room { free: usize::MAX };
            posted.push(endpoint.post(&reader, &body, &mut room).await);
        }

        assert_eq!(
            posted,
            [
                answered(&json!({"jsonrpc": "2.0", "id": 1, "result": {}})),
                Posted::Accepted,
                Posted::Accepted,
                answered(&json!({
                    "jsonrpc": "2.0",
                    "id": 4,
                    "error": {"code": -32602, "message": "\"name\" must be a string"},
                })),
                answered(&json!({
                    "jsonrpc": "2.0",
                    "id": 5,
                    "error": {"code": -32600, "message": "\"method\" must be a string"},
                })),
            ]
        );
    }

    #[tokio::test]
    async fn an_answer_is_held_at_its_whole_length_or_not_sent() {
        let endpoint = garden();
        let reader = caller(&["garden:read"]);
        let ping = PostedBody::new(br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#).unwrap();
        let pong = r#"{"id":1,"jsonrpc":"2.0","result":{}}"#;

        let mut posted = Vec::new();
        for free in [pong.len(), pong.len() - 1] {
            posted.push(endpoint.post(&reader, &ping, &mut Room { free }).await);
        }

        assert_eq!(
            posted,
            [
                answered(&serde_json::from_str(pong).unwrap()),
                Posted::Refused(TransportRefusal::NoAnswerRoom),
            ]
        );
    }

    #[tokio::test]
    async fn a_caller_lists_and_calls_the_tools_its_grants_reach_and_a_failures_detail_stays_in_the_log()
     {
        let endpoint = garden();
        let reader = caller(&["garden:read"]);
        let gardener = caller(&["garden:read", "garden:write"]);

        let mut listed = Vec::new();
        for caller in [&reader, &gardener] {
            let answered = endpoint.answer("tools/list", &Value::Null, caller).await;
            let tools = json!(answered.envelope(&json!(1)))["result"]["tools"].take();
            let tools = tools.as_array().unwrap();
            listed.push(tools.iter().map(|tool| tool["name"].clone()).collect::<Vec<Value>>());
        }
        let calls = [
            ("garden_dig", json!({}), &gardener),
            ("garden_water_bed", json!({"pot": "Roses"}), &reader),
            ("garden_water_bed", json!({"pot": "Roses"}), &gardener),
            ("garden_water_bed", json!("Roses"), &gardener),
            ("garden_water_bed", json!({"bed": ""}), &gardener),
            ("garden_water_bed", json!({"bed": "Roses"}), &gardener),
            ("garden_water_bed", json!({"bed": "Big lawn"}), &gardener),
        ];
        let mut answers = Vec::new();
        for (name, arguments, caller) in calls {
            let answered = endpoint.call(name, &arguments, caller).await;
            let text = json!(answered.envelope(&json!(1)))["result"]["content"][0]["text"].take();
            answers.push((text, answered.called().unwrap().clone()));
        }

        assert_eq!(
            listed,
            [
                vec!["garden_list_beds"],
                vec!["garden_list_beds", "garden_water_bed"]
            ]
        );
        assert_eq!(
            answers,
            [
                (
                    json!(
                        "garden_dig: no such tool on this server — call tools/list for the whole surface."
                    ),
                    Called::new(None, "no-such-tool", None)
                ),
                (
                    json!(
                        "garden_water_bed: this connection was not granted garden:write, so it cannot run this tool. \
                         Reconnect and allow it."
                    ),
                    Called::new(Some("water_bed"), "not-granted", None)
                ),
                (
                    json!("garden_water_bed: unknown argument \"pot\". This tool takes: bed."),
                    Called::new(Some("water_bed"), "invalid-arguments", None)
                ),
                (
                    json!(
                        "garden_water_bed: arguments must be a JSON object of this tool's named arguments, got string"
                    ),
                    Called::new(Some("water_bed"), "invalid-arguments", None)
                ),
                (
                    json!(
                        "garden_water_bed: argument \"bed\" must be a non-empty string, got \"\""
                    ),
                    Called::new(Some("water_bed"), "invalid-arguments", None)
                ),
                (
                    json!(
                        "garden_water_bed: that call failed inside the server. The outcome may be uncertain; read the \
                         affected records before retrying. The detail is in the server log."
                    ),
                    Called::new(
                        Some("water_bed"),
                        "failed",
                        Some("no pump for ann".to_owned())
                    )
                ),
                (
                    json!(
                        "garden_water_bed: the call is done and what it changed is kept, but its answer is longer than \
                         16777216 bytes, the most one call is answered with, so it is not sent. Read what changed \
                         with garden_list_beds."
                    ),
                    Called::new(Some("water_bed"), "answer-too-long", None)
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_tool_that_is_not_listed_is_named_to_no_caller_and_answers_a_call_behind_the_same_gate()
     {
        let endpoint = garden();
        let reader = caller(&["garden:read"]);
        let writer = caller(&["garden:write"]);
        let named = json!({"name": "garden_read_gauge"});

        let listed = endpoint.answer("tools/list", &Value::Null, &reader).await;
        let read = endpoint.answer("tools/call", &named, &reader).await;
        let refused = endpoint.answer("tools/call", &named, &writer).await;

        let listed = json!(listed.envelope(&json!(1)));
        let names: Vec<&Value> = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| &tool["name"])
            .collect();
        assert_eq!(names, ["garden_list_beds"]);
        assert_eq!(
            [&read, &refused].map(|answered| json!(answered.envelope(&json!(1)))["result"].take()),
            [
                json!({
                    "content": [{"type": "text", "text": "{\"millimetres\":12}"}],
                    "isError": false,
                    "structuredContent": {"millimetres": 12},
                }),
                json!({
                    "content": [{
                        "type": "text",
                        "text": "garden_read_gauge: this connection was not granted garden:read, so it cannot run this \
                                 tool. Reconnect and allow it.",
                    }],
                    "isError": true,
                }),
            ]
        );
        assert_eq!(
            [&read, &refused].map(|answered| answered.called().unwrap().clone()),
            [
                Called::new(Some("read_gauge"), "ok", None),
                Called::new(Some("read_gauge"), "not-granted", None),
            ]
        );
    }

    #[tokio::test]
    async fn a_products_documents_are_listed_to_a_caller_it_opens_to_and_read_by_their_uri() {
        let endpoint = garden();
        let reader = caller(&["garden:read"]);
        let stranger = caller(&["orchard:read"]);

        let asked = [
            (&reader, "resources/list", json!({})),
            (&stranger, "resources/list", json!({})),
            (
                &reader,
                "resources/read",
                json!({"uri": "garden://almanac"}),
            ),
            (&reader, "resources/read", json!({"uri": "garden://map"})),
            (
                &stranger,
                "resources/read",
                json!({"uri": "garden://almanac"}),
            ),
        ];
        let mut answers = Vec::new();
        for (caller, method, params) in asked {
            let answered = endpoint.answer(method, &params, caller).await;
            answers.push(json!(answered.envelope(&json!(1))));
        }

        assert_eq!(
            answers,
            [
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "result": {
                        "resources": [
                            {"uri": "garden://almanac", "name": "almanac", "mimeType": "text/plain"},
                        ],
                    },
                }),
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "result": {"resources": []},
                }),
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "result": {
                        "contents": [
                            {"uri": "garden://almanac", "mimeType": "text/plain", "text": "Water at dawn."},
                        ],
                    },
                }),
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "error": {
                        "code": -32002,
                        "message": "no such resource: \"garden://map\" — call resources/list",
                    },
                }),
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "error": {
                        "code": -32002,
                        "message": "no such resource: \"garden://almanac\" — call resources/list",
                    },
                }),
            ]
        );
    }
}
