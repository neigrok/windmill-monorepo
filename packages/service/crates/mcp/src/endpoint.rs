use std::time::Instant;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::answers::{AnswerRoom, Answers};
use crate::protocol::{Message, Messages, RpcError, TransportHeaders, TransportRefusal};
use crate::protocol_version::ProtocolVersion;
use crate::sessions::{Holder, SessionId, Sessions};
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

// What a POST comes to: an answer, with the session `initialize` opened; notifications taken; or refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Posted {
    Answered {
        body: WireText,
        opened: Option<SessionId>,
    },
    Accepted,
    Refused(TransportRefusal),
}

impl Posted {
    // A message's answer, which opens no session: refused where there is no room to hold it.
    pub fn answered<T: Serialize>(answer: &T, room: &mut impl AnswerRoom) -> Posted {
        let mut answers = Answers::message(room);

        match answers.add(answer) {
            Ok(()) => Posted::sent(answers),
            Err(refusal) => Posted::Refused(refusal),
        }
    }

    // What was held for the client, or that there was nothing to answer.
    pub fn sent<R: AnswerRoom>(answers: Answers<'_, R>) -> Posted {
        match answers.into_body() {
            Some(body) => Posted::Answered { body, opened: None },
            None => Posted::Accepted,
        }
    }
}

// A product's MCP endpoint without its transport: streamable HTTP's messages, in and out, for one resolved caller.
pub struct Endpoint<T: Tools> {
    operation: String,
    tools: T,
    catalogue: Catalogue<T::Tool>,
    sessions: Sessions,
}

impl<T: Tools> Endpoint<T> {
    pub const MAX_BATCH: usize = 4;

    // `operation` is what a call's line names it under: `garden.mcp` makes `list_beds` the call `garden.mcp.list_beds`.
    pub fn new(operation: String, tools: T) -> Result<Endpoint<T>, CatalogueError> {
        Ok(Endpoint {
            operation,
            catalogue: tools.catalogue()?,
            tools,
            sessions: Sessions::new(),
        })
    }

    pub fn catalogue(&self) -> &Catalogue<T::Tool> {
        &self.catalogue
    }

    pub fn sessions(&self) -> &Sessions {
        &self.sessions
    }

    // Each answer is held in `room` as it is made; one that finds none there is not sent, whatever its call has done.
    pub async fn post(
        &self,
        caller: &Caller,
        headers: &TransportHeaders,
        messages: &Messages,
        room: &mut impl AnswerRoom,
        now: Instant,
    ) -> Result<Posted, getrandom::Error> {
        match messages {
            Messages::One(sent) => {
                self.post_message(caller, headers, Message::new(sent), room, now).await
            }
            Messages::Batch(batch) => Ok(self.post_batch(caller, headers, batch, room, now).await),
        }
    }

    // One message: `initialize` opens the holder's session, any other goes in a live one of the holder's.
    pub async fn post_message(
        &self,
        caller: &Caller,
        headers: &TransportHeaders,
        message: Message<'_>,
        room: &mut impl AnswerRoom,
        now: Instant,
    ) -> Result<Posted, getrandom::Error> {
        match message {
            Message::Request {
                id,
                method: "initialize",
                params,
            } => return self.initialize(caller.holder(), id, params, room, now),
            Message::Notification {
                method: "initialize",
            } => return Ok(Posted::Refused(TransportRefusal::InitializeNotified)),
            Message::Request { .. }
            | Message::Notification { .. }
            | Message::Response
            | Message::Invalid { .. } => {}
        }

        let Some(session) = headers.session() else {
            return Ok(Posted::Refused(TransportRefusal::SessionMissing));
        };
        let Some(agreed) = self.sessions.touch(session, caller.holder(), now) else {
            return Ok(Posted::Refused(TransportRefusal::SessionUnknown));
        };
        if let Err(refusal) = headers.require_agreed(agreed) {
            return Ok(Posted::Refused(refusal));
        }

        match message {
            Message::Request { id, method, params } => {
                let answered = self.answer(method, params, caller).await;

                Ok(Posted::answered(&answered.envelope(id), room))
            }
            Message::Invalid { id, error } => Ok(Posted::answered(&error.answering(id), room)),
            Message::Notification { .. } | Message::Response => Ok(Posted::Accepted),
        }
    }

    // A batch, which 2025-03-26 alone sends: up to `MAX_BATCH` messages in order, their answers in one array.
    pub async fn post_batch(
        &self,
        caller: &Caller,
        headers: &TransportHeaders,
        batch: &[Value],
        room: &mut impl AnswerRoom,
        now: Instant,
    ) -> Posted {
        let Some(session) = headers.session() else {
            return Posted::Refused(TransportRefusal::SessionMissing);
        };
        let Some(agreed) = self.sessions.touch(session, caller.holder(), now) else {
            return Posted::Refused(TransportRefusal::SessionUnknown);
        };
        if let Err(refusal) = headers.require_agreed(agreed) {
            return Posted::Refused(refusal);
        }
        if !agreed.receives_batches() {
            return Posted::Refused(TransportRefusal::BatchUnsupported(agreed));
        }
        if batch.is_empty() {
            return Posted::Refused(TransportRefusal::BatchEmpty);
        }
        if batch.len() > Self::MAX_BATCH {
            return Posted::Refused(TransportRefusal::BatchTooLong {
                cap: Self::MAX_BATCH,
                sent: batch.len(),
            });
        }

        // An `initialize` notification is refused as it is alone, as an element: it names no id to answer.
        let mut answers = Answers::batch(room);
        for sent in batch {
            let held = match Message::new(sent) {
                Message::Request { id, method, params } => {
                    let answered = self.answer(method, params, caller).await;
                    answers.add(&answered.envelope(id))
                }
                Message::Notification {
                    method: "initialize",
                } => {
                    let refused = TransportRefusal::InitializeNotified.error();
                    answers.add(&refused.answering(&Value::Null))
                }
                Message::Invalid { id, error } => answers.add(&error.answering(id)),
                Message::Notification { .. } | Message::Response => Ok(()),
            };

            if let Err(refusal) = held {
                return Posted::Refused(refusal);
            }
        }

        Posted::sent(answers)
    }

    // `initialize` opens a session for the holder in the version agreed, its id sent beside the answer.
    pub fn initialize(
        &self,
        holder: &Holder,
        id: &Value,
        params: &Value,
        room: &mut impl AnswerRoom,
        now: Instant,
    ) -> Result<Posted, getrandom::Error> {
        if !params.is_null() && !params.is_object() {
            let refused = RpcError::new(-32602, "\"params\" must be an object".to_owned());
            return Ok(Posted::answered(&refused.answering(id), room));
        }
        let asked = &params["protocolVersion"];
        if !asked.is_null() && !asked.is_string() {
            let refused = RpcError::new(-32602, "\"protocolVersion\" must be a string".to_owned());
            return Ok(Posted::answered(&refused.answering(id), room));
        }

        let version = ProtocolVersion::agreed(asked.as_str());
        let server = self.catalogue.server();
        let result = json!({
            "protocolVersion": version.name(),
            "capabilities": {
                "tools": {"listChanged": false},
                "resources": {"subscribe": false, "listChanged": false},
            },
            "serverInfo": {"name": server.name(), "version": server.version()},
            "instructions": server.instructions(),
        });

        // Opened once its answer is held, so no session is left whose id no one was sent.
        match Posted::answered(&Answered::protocol(result).envelope(id), room) {
            Posted::Answered { body, .. } => Ok(Posted::Answered {
                body,
                opened: Some(self.sessions.open(holder.clone(), version, now)?),
            }),
            unheld @ (Posted::Accepted | Posted::Refused(_)) => Ok(unheld),
        }
    }

    // Ends the holder's own session in the version it agreed; another's, or one gone, is unknown to them.
    pub fn delete(
        &self,
        holder: &Holder,
        headers: &TransportHeaders,
    ) -> Result<(), TransportRefusal> {
        let Some(session) = headers.session() else {
            return Err(TransportRefusal::SessionMissing);
        };
        let Some(agreed) = self.sessions.agreed(session, holder) else {
            return Err(TransportRefusal::SessionUnknown);
        };
        headers.require_agreed(agreed)?;

        if !self.sessions.end(session, holder) {
            return Err(TransportRefusal::SessionUnknown);
        }
        Ok(())
    }

    // One request's result or error, and the tool call it made; `initialize` is answered where it opens its session.
    pub async fn answer(&self, method: &str, params: &Value, caller: &Caller) -> Answered {
        if !params.is_null() && !params.is_object() {
            let refused = RpcError::new(-32602, "\"params\" must be an object".to_owned());
            return Answered::new(Err(refused), None);
        }

        match method {
            "initialize" => {
                let refused = RpcError::new(
                    -32600,
                    "initialize is sent alone: it opens a session".to_owned(),
                );
                Answered::new(Err(refused), None)
            }
            "ping" => Answered::protocol(json!({})),
            "tools/list" => {
                let tools: Vec<&Map<String, Value>> = self
                    .catalogue
                    .tools()
                    .iter()
                    .filter(|tool| caller.holds(tool.grant()))
                    .map(DeclaredTool::entry)
                    .collect();
                Answered::protocol(json!({"tools": tools}))
            }
            "resources/list" => {
                let resources: Vec<&Map<String, Value>> =
                    self.catalogue.resources().iter().map(Resource::entry).collect();
                Answered::protocol(json!({"resources": resources}))
            }
            "resources/read" => {
                let uri = &params["uri"];
                if !uri.is_null() && !uri.is_string() {
                    let refused = RpcError::new(-32602, "\"uri\" must be a string".to_owned());
                    return Answered::new(Err(refused), None);
                }
                let uri = uri.as_str().unwrap_or_default();
                match self.catalogue.resource(uri) {
                    Some(resource) => {
                        Answered::protocol(json!({"contents": [resource.contents()]}))
                    }
                    None => {
                        let message =
                            format!("no such resource: \"{uri}\" \u{2014} call resources/list");
                        Answered::new(Err(RpcError::new(-32002, message)), None)
                    }
                }
            }
            "resources/templates/list" => Answered::protocol(json!({"resourceTemplates": []})),
            "tools/call" => {
                let name = &params["name"];
                if !name.is_null() && !name.is_string() {
                    let refused = RpcError::new(-32602, "\"name\" must be a string".to_owned());
                    return Answered::new(Err(refused), None);
                }
                let Some(name) = name.as_str().filter(|name| !name.is_empty()) else {
                    let refused =
                        RpcError::new(-32602, "tools/call requires a \"name\"".to_owned());
                    return Answered::new(Err(refused), None);
                };

                let none_sent = json!({});
                let arguments = params.get("arguments").unwrap_or(&none_sent);
                self.call(name, arguments, caller).await
            }
            unknown => {
                let refused = RpcError::new(-32601, format!("unknown method: {unknown}"));
                Answered::new(Err(refused), None)
            }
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
    use crate::sessions::CredentialKey;
    use crate::tools::{AgentName, Effect, ServerCard};

    #[derive(Clone, Copy)]
    enum GardenTool {
        ListBeds,
        WaterBed,
    }

    // A made-up product of two tools and one document. It waters its lawn at length, and no other bed has a pump.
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
            let almanac =
                json!({"uri": "garden://almanac", "name": "almanac", "mimeType": "text/plain"});

            Catalogue::new(
                server,
                vec!["garden:read", "garden:write"],
                vec![
                    DeclaredTool::new(GardenTool::ListBeds, "list_beds", "garden:read", list_beds),
                    DeclaredTool::new(GardenTool::WaterBed, "water_bed", "garden:write", water_bed),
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

    fn caller(credential: &str) -> Caller {
        let account = AccountId::new("ann").unwrap();
        let holder = Holder::new(account, CredentialKey::new(credential));

        Caller::new(
            holder,
            AgentName::new("Big laptop"),
            vec!["garden:read".to_owned()],
        )
    }

    // A session the caller opens in the version asked, which most tests post through.
    async fn opened(
        endpoint: &Endpoint<Garden>,
        caller: &Caller,
        version: &str,
    ) -> TransportHeaders {
        let initialize = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": version}});
        let headers = TransportHeaders::new(None, None).unwrap();
        let messages = Messages::One(initialize);
        let mut room = Room { free: usize::MAX };
        let posted =
            endpoint.post(caller, &headers, &messages, &mut room, Instant::now()).await.unwrap();
        let Posted::Answered {
            opened: Some(session),
            ..
        } = posted
        else {
            panic!("initialize opened no session: {posted:?}");
        };
        TransportHeaders::new(Some(session.as_str().as_bytes()), Some(version.as_bytes())).unwrap()
    }

    #[tokio::test]
    async fn initialize_opens_a_session_in_the_version_agreed_and_refuses_what_it_cannot_read() {
        let endpoint = garden();
        let ann = caller("k-ann");
        let no_headers = TransportHeaders::new(None, None).unwrap();
        let mut room = Room { free: usize::MAX };
        let now = Instant::now();

        let asked = [
            br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#.as_slice(),
            br#"{"jsonrpc":"2.0","method":"initialize","params":{}}"#,
            br#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":7}}"#,
        ];
        let [agreed, notified, unread] = asked.map(|body| Messages::new(body).unwrap());
        let agreed = endpoint.post(&ann, &no_headers, &agreed, &mut room, now).await.unwrap();
        let notified = endpoint.post(&ann, &no_headers, &notified, &mut room, now).await.unwrap();
        let unread = endpoint.post(&ann, &no_headers, &unread, &mut room, now).await.unwrap();

        let Posted::Answered {
            body,
            opened: Some(_),
        } = agreed
        else {
            panic!("initialize opened no session: {agreed:?}");
        };
        let initialized: Value = serde_json::from_str(body.as_str()).unwrap();
        assert_eq!(
            initialized,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {
                        "tools": {"listChanged": false},
                        "resources": {"subscribe": false, "listChanged": false},
                    },
                    "serverInfo": {"name": "windmill-garden", "version": "1.0.0"},
                    "instructions": "Water a bed when it is dry.",
                },
            })
        );
        assert_eq!(
            notified,
            Posted::Refused(TransportRefusal::InitializeNotified)
        );
        assert_eq!(
            unread,
            answered(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "error": {"code": -32602, "message": "\"protocolVersion\" must be a string"},
            }))
        );
    }

    #[tokio::test]
    async fn a_message_is_answered_taken_in_silence_or_refused_by_what_it_is_and_whose_session_it_names()
     {
        let endpoint = garden();
        let ann = caller("k-ann");
        let another_key = caller("k-ann-laptop");
        let in_session = opened(&endpoint, &ann, "2025-06-18").await;
        let no_headers = TransportHeaders::new(None, None).unwrap();
        let mut room = Room { free: usize::MAX };
        let now = Instant::now();

        let sent: [(&Caller, &TransportHeaders, &[u8]); 6] = [
            (
                &ann,
                &in_session,
                br#"{"jsonrpc":"2.0","id":5,"result":{}}"#,
            ),
            (
                &ann,
                &in_session,
                br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            ),
            (
                &ann,
                &no_headers,
                br#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
            ),
            (
                &another_key,
                &in_session,
                br#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#,
            ),
            (
                &ann,
                &in_session,
                br#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":7}}"#,
            ),
            (&ann, &in_session, br#"{"jsonrpc":"2.0","id":6}"#),
        ];
        let mut posted = Vec::new();
        for (caller, headers, body) in sent {
            let messages = Messages::new(body).unwrap();
            posted.push(endpoint.post(caller, headers, &messages, &mut room, now).await.unwrap());
        }

        assert_eq!(
            posted,
            [
                Posted::Accepted,
                Posted::Accepted,
                Posted::Refused(TransportRefusal::SessionMissing),
                Posted::Refused(TransportRefusal::SessionUnknown),
                answered(&json!({
                    "jsonrpc": "2.0",
                    "id": 4,
                    "error": {"code": -32602, "message": "\"name\" must be a string"},
                })),
                answered(&json!({
                    "jsonrpc": "2.0",
                    "id": 6,
                    "error": {"code": -32600, "message": "\"method\" must be a string"},
                })),
            ]
        );
    }

    #[tokio::test]
    async fn a_batch_is_answered_in_one_array_on_a_session_that_speaks_2025_03_26_alone() {
        let endpoint = garden();
        let ann = caller("k-ann");
        let in_march = opened(&endpoint, &ann, "2025-03-26").await;
        let in_june = opened(&endpoint, &ann, "2025-06-18").await;
        let mut room = Room { free: usize::MAX };
        let now = Instant::now();

        let batch = br#"[
            {"jsonrpc":"2.0","id":1,"method":"ping"},
            7,
            {"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"garden_list_beds","arguments":{}}},
            {"jsonrpc":"2.0","id":9,"result":{}}
        ]"#;
        let opening = br#"[
            {"jsonrpc":"2.0","id":3,"method":"initialize","params":{}},
            {"jsonrpc":"2.0","method":"initialize","params":{}}
        ]"#;
        let silent = br#"[{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":9,"result":{}}]"#;
        let batch = Messages::new(batch).unwrap();
        let opening = Messages::new(opening).unwrap();
        let silent = Messages::new(silent).unwrap();
        let empty = Messages::Batch(vec![]);
        let posted = [
            endpoint.post(&ann, &in_march, &batch, &mut room, now).await.unwrap(),
            endpoint.post(&ann, &in_march, &opening, &mut room, now).await.unwrap(),
            endpoint.post(&ann, &in_march, &silent, &mut room, now).await.unwrap(),
            endpoint.post(&ann, &in_march, &empty, &mut room, now).await.unwrap(),
            endpoint.post(&ann, &in_june, &batch, &mut room, now).await.unwrap(),
        ];

        let beds = r#"{"beds":["Roses"]}"#;
        let answers = json!([
            {"jsonrpc": "2.0", "id": 1, "result": {}},
            {
                "jsonrpc": "2.0",
                "id": null,
                "error": {"code": -32600, "message": "invalid request: a message is a JSON object, got number"},
            },
            {
                "jsonrpc": "2.0",
                "id": 2,
                "result": {
                    "content": [{"type": "text", "text": beds}],
                    "structuredContent": {"beds": ["Roses"]},
                    "isError": false,
                },
            },
        ]);
        let unopened = json!([
            {
                "jsonrpc": "2.0",
                "id": 3,
                "error": {"code": -32600, "message": "initialize is sent alone: it opens a session"},
            },
            {
                "jsonrpc": "2.0",
                "id": null,
                "error": {
                    "code": -32600,
                    "message": "initialize must be a request with an id: its answer carries the session",
                },
            },
        ]);
        assert_eq!(
            posted,
            [
                answered(&answers),
                answered(&unopened),
                Posted::Accepted,
                Posted::Refused(TransportRefusal::BatchEmpty),
                Posted::Refused(TransportRefusal::BatchUnsupported(
                    ProtocolVersion::V2025_06_18
                )),
            ]
        );
    }

    #[tokio::test]
    async fn a_holder_ends_its_own_session_once_and_no_one_elses() {
        let endpoint = garden();
        let ann = caller("k-ann");
        let another_key = caller("k-ann-laptop");
        let in_session = opened(&endpoint, &ann, "2025-06-18").await;
        let no_headers = TransportHeaders::new(None, None).unwrap();

        let ended = [
            endpoint.delete(ann.holder(), &no_headers),
            endpoint.delete(another_key.holder(), &in_session),
            endpoint.delete(ann.holder(), &in_session),
            endpoint.delete(ann.holder(), &in_session),
        ];

        assert_eq!(
            ended,
            [
                Err(TransportRefusal::SessionMissing),
                Err(TransportRefusal::SessionUnknown),
                Ok(()),
                Err(TransportRefusal::SessionUnknown),
            ]
        );
    }

    #[tokio::test]
    async fn a_batch_past_its_cap_is_refused_whole_before_any_of_its_messages_runs() {
        let endpoint = garden();
        let ann = caller("k-ann");
        let in_march = opened(&endpoint, &ann, "2025-03-26").await;
        let mut room = Room { free: usize::MAX };
        let now = Instant::now();

        let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "garden_list_beds"}});
        let longest = Messages::Batch(vec![call.clone(); 4]);
        let past = Messages::Batch(vec![call; 5]);
        let posted = [
            endpoint.post(&ann, &in_march, &longest, &mut room, now).await.unwrap(),
            endpoint.post(&ann, &in_march, &past, &mut room, now).await.unwrap(),
        ];

        let ran: Vec<String> = posted
            .iter()
            .map(|posted| match posted {
                Posted::Answered { body, .. } => {
                    let answers: Vec<Value> = serde_json::from_str(body.as_str()).unwrap();
                    format!("{} tools called", answers.len())
                }
                Posted::Accepted => "accepted".to_owned(),
                Posted::Refused(refusal) => refusal.body().into_string(),
            })
            .collect();
        assert_eq!(
            ran,
            [
                "4 tools called",
                r#"{"error":{"code":-32600,"message":"a batch holds at most 4 messages, got 5"},"id":null,"jsonrpc":"2.0"}"#,
            ]
        );
    }

    #[tokio::test]
    async fn a_batch_s_answers_are_held_together_and_it_ends_at_the_first_that_finds_no_room() {
        let endpoint = garden();
        let ann = caller("k-ann");
        let in_march = opened(&endpoint, &ann, "2025-03-26").await;
        let now = Instant::now();

        let ping = |id: u64| json!({"jsonrpc": "2.0", "id": id, "method": "ping"});
        let two = Messages::Batch(vec![ping(1), ping(2)]);
        let both = r#"[{"id":1,"jsonrpc":"2.0","result":{}},{"id":2,"jsonrpc":"2.0","result":{}}]"#;

        let mut posted = Vec::new();
        for free in [both.len(), both.len() - 1] {
            let mut room = Room { free };
            posted.push(endpoint.post(&ann, &in_march, &two, &mut room, now).await.unwrap());
        }

        assert_eq!(
            posted,
            [
                answered(&serde_json::from_str(both).unwrap()),
                Posted::Refused(TransportRefusal::NoAnswerRoom),
            ]
        );
    }

    #[tokio::test]
    async fn a_session_is_spoken_to_in_the_version_it_agreed_or_none_named() {
        let endpoint = garden();
        let ann = caller("k-ann");
        let in_march = opened(&endpoint, &ann, "2025-03-26").await;
        let session = in_march.session().unwrap().as_str().as_bytes();
        let mut room = Room { free: usize::MAX };
        let now = Instant::now();

        let naming = |version: &[u8]| TransportHeaders::new(Some(session), Some(version)).unwrap();
        let in_june = naming(b"2025-06-18");
        let ping = Messages::One(json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}));
        let empty = Messages::Batch(vec![]);
        let pinged = [
            endpoint.post(&ann, &in_june, &ping, &mut room, now).await.unwrap(),
            endpoint.post(&ann, &in_june, &empty, &mut room, now).await.unwrap(),
            endpoint.post(&ann, &naming(b"2025-03-26"), &ping, &mut room, now).await.unwrap(),
            endpoint.post(&ann, &in_march, &ping, &mut room, now).await.unwrap(),
        ];
        let ended = [
            endpoint.delete(ann.holder(), &in_june),
            endpoint.delete(ann.holder(), &in_march),
        ];

        let not_agreed = TransportRefusal::VersionNotAgreed {
            sent: ProtocolVersion::V2025_06_18,
            agreed: ProtocolVersion::V2025_03_26,
        };
        let pong = || answered(&json!({"jsonrpc": "2.0", "id": 1, "result": {}}));
        assert_eq!(
            pinged,
            [
                Posted::Refused(not_agreed.clone()),
                Posted::Refused(not_agreed.clone()),
                pong(),
                pong(),
            ]
        );
        assert_eq!(ended, [Err(not_agreed), Ok(())]);
    }

    #[tokio::test]
    async fn a_caller_lists_and_calls_the_tools_its_grants_reach_and_a_failures_detail_stays_in_the_log()
     {
        let endpoint = garden();
        let reader = caller("k-ann");
        let both = vec!["garden:read".to_owned(), "garden:write".to_owned()];
        let gardener = Caller::new(reader.holder().clone(), reader.agent().clone(), both);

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
                         Reconnect and approve that level."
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
    async fn a_products_documents_are_listed_and_read_by_their_uri() {
        let endpoint = garden();
        let reader = caller("k-ann");

        let asked = [
            ("resources/list", json!({})),
            ("resources/read", json!({"uri": "garden://almanac"})),
            ("resources/read", json!({"uri": "garden://map"})),
        ];
        let mut answers = Vec::new();
        for (method, params) in asked {
            let answered = endpoint.answer(method, &params, &reader).await;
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
            ]
        );
    }
}
