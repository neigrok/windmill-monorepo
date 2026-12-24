use std::sync::Arc;

use axum::Router;
use axum::body::BodyDataStream;
use axum::extract::{Request, State};
use axum::http::header::{CONTENT_TYPE, RETRY_AFTER};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use service_mcp::endpoint::{Endpoint, Posted};
use service_mcp::protocol::{PostedBody, TransportRefusal};
use service_mcp::tools::Tools;
use sync_core::limits::TRANSIENT_RETRY;
use sync_http::errors::ShareRefusal;
use sync_server::client::Client;

use crate::credentials::credential::CredentialSource;
use crate::errors::UnreadBody;
use crate::internal::mcp::admission::{Inadmissible, McpAdmission};
use crate::internal::mcp::answer::AnswerShare;
use crate::product::Product;
use crate::public::body::BodyReader;

// A product's MCP endpoint, which the agents' gateway sends messages on to, each judged here by its caller's own bearer.
pub struct McpRoute<T: Tools, S> {
    product: Product,
    endpoint: Endpoint<T>,
    admission: McpAdmission<S>,
    bodies: BodyReader,
}

impl<T: Tools + 'static, S: CredentialSource + 'static> McpRoute<T, S> {
    pub const PATH: &str = "/mcp";

    pub fn new(
        product: Product,
        endpoint: Endpoint<T>,
        admission: McpAdmission<S>,
        bodies: BodyReader,
    ) -> Self {
        Self {
            product,
            endpoint,
            admission,
            bodies,
        }
    }

    pub fn router(self) -> Router {
        Router::new().route(Self::PATH, post(Self::post)).with_state(Arc::new(self))
    }

    // The rest of a refused request's body is let arrive, so that its client reads the refusal.
    pub async fn post(State(route): State<Arc<Self>>, request: Request) -> Response {
        let (head, body) = request.into_parts();
        let mut body = body.into_data_stream();

        match route.answer(&head.headers, &mut body).await {
            Ok(response) => response,
            Err(refused) => {
                route.bodies.drain(&mut body).await;
                refused.into_response()
            }
        }
    }

    // The body is read once its caller is admitted.
    pub async fn answer(
        &self,
        headers: &HeaderMap,
        body: &mut BodyDataStream,
    ) -> Result<Response, Refused> {
        let credential = self.admission.admit(headers).await?;

        let client = Client::Account(credential.account().clone());
        let sent = self.bodies.read(client, body).await;
        let sent = sent.inspect_err(|unread| {
            let operation = self.product.operation("mcp.body");
            let outcome = unread.outcome();
            tracing::info!(operation, outcome, "a call is not read: {unread}");
        })?;
        let (bytes, share) = sent.into_parts();
        let message = PostedBody::new(&bytes)?;
        drop(bytes);

        let mut answer_share = AnswerShare::new(self.product, share);
        let posted = self.endpoint.post(&credential.caller(), &message, &mut answer_share).await;

        match posted {
            Posted::Answered(answer) => {
                let body = answer_share.body(answer);
                Ok(([(CONTENT_TYPE, "application/json")], body).into_response())
            }
            Posted::Accepted => Ok(StatusCode::ACCEPTED.into_response()),
            Posted::Refused(refusal) => Err(refusal.into()),
        }
    }
}

// Why a request is answered before any message of it is: its caller, its transport or its body is refused.
#[derive(Debug)]
pub enum Refused {
    Inadmissible(Inadmissible),
    Transport(TransportRefusal),
    BrokenOff(axum::Error),
}

impl From<Inadmissible> for Refused {
    fn from(inadmissible: Inadmissible) -> Self {
        Self::Inadmissible(inadmissible)
    }
}

impl From<TransportRefusal> for Refused {
    fn from(refusal: TransportRefusal) -> Self {
        Self::Transport(refusal)
    }
}

impl From<UnreadBody> for Refused {
    fn from(unread: UnreadBody) -> Self {
        match unread {
            UnreadBody::TooLong { most } => {
                Self::Transport(TransportRefusal::TooLong { most: most.get() })
            }
            UnreadBody::BrokenOff(error) => Self::BrokenOff(error),
            UnreadBody::NoRoom(ShareRefusal::ClientExchanges { most }) => {
                Self::Transport(TransportRefusal::CallerExchanges { most })
            }
            UnreadBody::NoRoom(ShareRefusal::ClientHeld { asked, bound }) => {
                Self::Transport(TransportRefusal::CallerHeld {
                    asked: asked.get(),
                    most: bound.get(),
                })
            }
            UnreadBody::NoRoom(ShareRefusal::DoorsHeld { .. }) => {
                Self::Transport(TransportRefusal::NoRoom)
            }
            UnreadBody::Stopping => Self::Transport(TransportRefusal::Stopping),
        }
    }
}

// A transport refusal is a null-id JSON-RPC error, a `503` with when to send it again; a body cut short is told in text.
impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let refusal = match self {
            Self::Inadmissible(inadmissible) => return inadmissible.into_response(),
            Self::BrokenOff(error) => {
                let told = format!("Failed to buffer the request body: {error}");
                return (StatusCode::BAD_REQUEST, told).into_response();
            }
            Self::Transport(refusal) => refusal,
        };
        let Ok(status) = StatusCode::from_u16(refusal.status()) else {
            unreachable!("a refusal is answered with a status of HTTP's: {refusal:?}");
        };

        let body = refusal.body().into_string();
        let mut response = (status, [(CONTENT_TYPE, "application/json")], body).into_response();
        if status == StatusCode::SERVICE_UNAVAILABLE {
            let again = HeaderValue::from(TRANSIENT_RETRY.as_secs());
            response.headers_mut().insert(RETRY_AFTER, again);
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::num::NonZeroUsize;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use axum::body::{Body, to_bytes};
    use axum::http::Method;
    use axum::http::header::ALLOW;
    use futures_util::stream;
    use serde_json::{Value, json};
    use service_mcp::arguments::Arguments;
    use service_mcp::tools::{
        AgentName, Caller, Catalogue, CatalogueError, DeclaredTool, Effect, ServerCard, ToolAnswer,
        ToolRefusal,
    };
    use service_process::telemetry::CapturedLines;
    use sync_core::id::AccountId;
    use sync_core::limits::ByteCount;
    use sync_http::allowance::{Allowance, Share};
    use sync_http::head::AddressSource;
    use sync_server::client::ClientAddress;
    use sync_server::errors::CredentialsFault;
    use sync_server::ports::principal::SessionToken;
    use sync_server::threads::EngineThreads;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::time::{sleep, timeout};
    use tokio_util::sync::CancellationToken;
    use tower::ServiceExt;

    use super::*;
    use crate::credentials::credential::{
        Audience, Credential, CredentialId, McpCredential, McpKind,
    };
    use crate::running::Running;

    // A read key of whoever its token names: `john-doe-key` is John Doe's, and any other token no one's.
    struct ReadKeys;

    impl CredentialSource for ReadKeys {
        async fn resolve(
            &self,
            token: &SessionToken,
            _audience: Audience,
        ) -> Result<Option<Credential>, CredentialsFault> {
            let Some(name) = token.as_str().strip_suffix("-key") else {
                return Ok(None);
            };

            let key = McpCredential::new(
                McpKind::Key,
                CredentialId::new(name),
                AccountId::new(name).unwrap(),
                AgentName::new("Big laptop"),
                None,
                vec!["garden:read".to_owned()],
            );
            Ok(Some(Credential::Mcp(key)))
        }
    }

    // One tool, which notes at each call how many exchanges John has under way and whether all the room is free.
    struct Garden {
        room: Arc<Allowance>,
        bed: String,
        takes: Duration,
        seen: Arc<Mutex<Vec<(usize, bool)>>>,
    }

    impl Garden {
        fn new(room: &Arc<Allowance>) -> Self {
            Self {
                room: Arc::clone(room),
                bed: "Roses".to_owned(),
                takes: Duration::ZERO,
                seen: Arc::default(),
            }
        }

        // Its one bed's name is so long that an answer, which tells it twice, takes over `bytes`.
        fn with_answers_of(self, bytes: usize) -> Self {
            Self {
                bed: "r".repeat(bytes / 2),
                ..self
            }
        }

        fn with_calls_of(self, takes: Duration) -> Self {
            Self { takes, ..self }
        }
    }

    impl Tools for Garden {
        type Tool = ();

        fn catalogue(&self) -> Result<Catalogue<()>, CatalogueError> {
            let card = ServerCard::new("windmill-garden", "1.0.0", "List the beds.");
            let entry = json!({"name": "garden_list_beds", "inputSchema": {"type": "object"}});
            let list_beds = DeclaredTool::new((), "list_beds", "garden:read", entry);

            Catalogue::new(card, vec!["garden:read"], vec![list_beds], vec![])
        }

        async fn call(
            &self,
            (): (),
            _arguments: &Arguments<'_>,
            _caller: &Caller,
        ) -> Result<ToolAnswer, ToolRefusal> {
            let john = Client::Account(AccountId::new("john-doe").unwrap());
            let seen = (exchanges(&self.room, &john), is_free(&self.room, 1_000));
            self.seen.lock().unwrap().push(seen);
            sleep(self.takes).await;

            Ok(ToolAnswer::new(json!({"beds": [self.bed]}), Effect::Read))
        }
    }

    // The route over the garden, its bodies held in `room` until `engine` closes.
    fn mcp_route(
        garden: Garden,
        room: &Arc<Allowance>,
        engine: &Arc<EngineThreads>,
    ) -> McpRoute<Garden, ReadKeys> {
        let product = Product::new("garden", 9000, 9001);
        let bodies = BodyReader::new(
            Arc::clone(room),
            Arc::clone(engine),
            AddressSource::Peer,
            ByteCount::new(PostedBody::MOST_BYTES),
        );

        let endpoint = Endpoint::new(product.operation("mcp"), garden).unwrap();
        McpRoute::new(
            product,
            endpoint,
            McpAdmission::new(product, Arc::new(ReadKeys)),
            bodies,
        )
    }

    fn johns(body: Body) -> Request {
        Request::post("/mcp").header("authorization", "Bearer john-doe-key").body(body).unwrap()
    }

    // How many exchanges the client has under way: as many as it may, less what it is let begin.
    fn exchanges(room: &Arc<Allowance>, client: &Client) -> usize {
        let begun: Vec<Share> = (0..Allowance::CLIENT_EXCHANGES)
            .map_while(|_| room.share(client.clone()).ok())
            .collect();
        Allowance::CLIENT_EXCHANGES - begun.len()
    }

    // Whether `bytes` are free: a client that holds nothing is let hold them.
    fn is_free(room: &Arc<Allowance>, bytes: usize) -> bool {
        let nobody = Client::Address(ClientAddress::new("203.0.113.1".parse().unwrap()));
        room.share(nobody).unwrap().hold(bytes).is_ok()
    }

    async fn until(mut reached: impl FnMut() -> bool) {
        let polling = async {
            while !reached() {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(Duration::from_secs(60), polling).await.unwrap();
    }

    // The route on a listener of the service's own kind.
    struct ServedRoute {
        address: SocketAddr,
        engine: Arc<EngineThreads>,
        stop: CancellationToken,
    }

    impl ServedRoute {
        async fn start(garden: Garden) -> Self {
            let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
            let room = Arc::clone(&garden.room);
            let route = mcp_route(garden, &room, &engine);

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let stop = CancellationToken::new();
            tokio::spawn(Running::serve_internal(
                listener,
                route.router(),
                stop.clone(),
            ));
            Self {
                address,
                engine,
                stop,
            }
        }

        // As the service stops: its public listener closes the engine beside this one.
        fn stop(&self) {
            self.stop.cancel();
            self.engine.close();
        }

        // A post whose head is sent, under the bearer given, of a body `length` bytes long.
        async fn post(&self, bearer: &str, length: usize) -> SentPost {
            let mut stream = TcpStream::connect(self.address).await.unwrap();
            let head = format!(
                "POST /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                 Authorization: Bearer {bearer}\r\nContent-Length: {length}\r\n\r\n"
            );
            stream.write_all(head.as_bytes()).await.unwrap();
            SentPost(stream)
        }

        // A call of the one tool, sent whole, its answer yet to be read.
        async fn call(&self, bearer: &str) -> SentPost {
            let body = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"garden_list_beds"}}"#;
            let mut call = self.post(bearer, body.len()).await;
            call.send(body.as_bytes()).await;
            call
        }
    }

    // A post on a connection of its own, its body sent and its answer read by hand.
    struct SentPost(TcpStream);

    impl SentPost {
        async fn send(&mut self, body: &[u8]) {
            self.0.write_all(body).await.unwrap();
        }

        // The answer's head alone, its body still to come.
        async fn head(&mut self) -> String {
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(self.0.read_u8().await.unwrap());
            }
            String::from_utf8(head).unwrap()
        }

        // The status, `Retry-After` where there is one, and the body; nothing where the connection ended unanswered.
        async fn answer(&mut self) -> String {
            let mut answer = String::new();
            self.0.read_to_string(&mut answer).await.unwrap();
            let Some((head, body)) = answer.split_once("\r\n\r\n") else {
                return answer;
            };

            let status = &head[9..12];
            let retry = head.lines().find(|line| line.starts_with("retry-after"));
            match retry {
                Some(retry) => format!("{status} {retry} {body}"),
                None => format!("{status} {body}"),
            }
        }
    }

    #[tokio::test]
    async fn a_tool_s_duration_begins_once_its_message_has_arrived_however_long_that_took() {
        let room = Arc::new(Allowance::new(ByteCount::new(1_000_000), 2));
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let route = mcp_route(Garden::new(&room), &room, &engine).router();
        let captured = CapturedLines::new();
        let _installed = captured.install();

        let arrived = Arc::new(OnceLock::new());
        let arriving = Arc::clone(&arrived);
        let slow = stream::once(async move {
            sleep(Duration::from_millis(500)).await;
            arriving.set(Instant::now()).unwrap();
            let listing = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"garden_list_beds"}}"#;
            Ok::<_, axum::Error>(listing)
        });
        let answered = route.oneshot(johns(Body::from_stream(slow))).await.unwrap();
        let since_it_arrived = arrived.get().unwrap().elapsed();

        let mut logged: Value = serde_json::from_str(captured.lines().trim()).unwrap();
        logged["timestamp"].take();
        let told = Duration::from_millis(logged["duration_ms"].take().as_u64().unwrap());
        assert_eq!(answered.status(), StatusCode::OK);
        assert_eq!(
            logged,
            json!({
                "timestamp": null,
                "level": "INFO",
                "message": "a tool was called",
                "operation": "garden.mcp.list_beds",
                "outcome": "ok",
                "duration_ms": null,
            })
        );
        assert!(
            told <= since_it_arrived,
            "{told:?} is told of a call whose message arrived {since_it_arrived:?} ago"
        );
    }

    #[tokio::test]
    async fn a_post_under_a_bearer_is_answered_whatever_session_it_names_and_nothing_else_is() {
        let _installed = CapturedLines::new().install();
        let room = Arc::new(Allowance::new(ByteCount::new(1_000_000), 2));
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let route = mcp_route(Garden::new(&room), &room, &engine).router();

        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let mut in_a_session_of_old = johns(Body::from(ping));
        in_a_session_of_old
            .headers_mut()
            .insert("mcp-session-id", HeaderValue::from_static("0123abcd"));
        let [mut get, mut delete] = [johns(Body::empty()), johns(Body::empty())];
        *get.method_mut() = Method::GET;
        *delete.method_mut() = Method::DELETE;
        let sent = [
            in_a_session_of_old,
            Request::post("/mcp").body(Body::from(ping)).unwrap(),
            johns(Body::from(format!("[{ping}]"))),
            get,
            delete,
        ];

        let mut answered = Vec::new();
        for request in sent {
            let response = route.clone().oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let allowed =
                response.headers().get(ALLOW).map(|value| value.to_str().unwrap().to_owned());
            let body = to_bytes(response.into_body(), 1_024).await.unwrap();
            answered.push((status, allowed, String::from_utf8(body.to_vec()).unwrap()));
        }

        let expected = [
            (200, None, r#"{"id":1,"jsonrpc":"2.0","result":{}}"#),
            (
                401,
                None,
                r#"{"error":{"code":-32001,"message":"authorization required: send a personal MCP key or an OAuth token as an Authorization bearer"},"id":null,"jsonrpc":"2.0"}"#,
            ),
            (
                400,
                None,
                r#"{"error":{"code":-32600,"message":"batches are not supported: send one message a request"},"id":null,"jsonrpc":"2.0"}"#,
            ),
            (405, Some("POST".to_owned()), ""),
            (405, Some("POST".to_owned()), ""),
        ]
        .map(|(status, allowed, body)| (status, allowed, body.to_owned()));
        assert_eq!(answered, expected);
    }

    #[tokio::test]
    async fn posts_no_credential_admits_hold_no_room_while_they_arrive_and_read_their_refusal() {
        let _installed = CapturedLines::new().install();
        let whole_room = 2 * 1024 * 1024;
        let room = Arc::new(Allowance::new(ByteCount::new(whole_room), 2));
        let served = ServedRoute::start(Garden::new(&room)).await;

        let longest = 1024 * 1024;
        let unfinished = vec![b' '; longest - 1];
        let mut posts = Vec::new();
        for _ in 0..20 {
            let mut sent = served.post("no-ones", longest).await;
            sent.send(&unfinished).await;
            posts.push(sent);
        }

        assert!(is_free(&room, whole_room));
        let mut refusals = Vec::new();
        for mut post in posts {
            post.send(b" ").await;
            refusals.push(post.answer().await);
        }
        let refusal = r#"401 {"error":{"code":-32001,"message":"the bearer is unknown, expired or revoked"},"id":null,"jsonrpc":"2.0"}"#;
        assert_eq!(refusals, vec![refusal; 20]);
    }

    #[tokio::test]
    async fn admitted_bodies_fill_the_agents_room_and_no_more_and_the_next_are_asked_for_again() {
        let _installed = CapturedLines::new().install();
        let longest = 1024 * 1024;
        let room = Arc::new(Allowance::new(ByteCount::new(4 * longest), 2));
        let served = ServedRoute::start(Garden::new(&room)).await;

        let mut body = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#.to_vec();
        body.resize(longest, b' ');
        let (unfinished, last) = body.split_at(longest - 1);

        let mut held = Vec::new();
        for caller in 1..=4 {
            let bearer = format!("caller-{caller}-key");
            let mut post = served.post(&bearer, longest).await;
            post.send(unfinished).await;
            until(|| !is_free(&room, (4 - caller) * longest + 1)).await;
            held.push(post);
        }

        let mut past = Vec::new();
        for caller in 5..=8 {
            let bearer = format!("caller-{caller}-key");
            let mut post = served.post(&bearer, longest).await;
            post.send(&body).await;
            past.push(post.answer().await);
        }
        let mut read = Vec::new();
        for mut post in held {
            post.send(last).await;
            read.push(post.answer().await);
        }
        until(|| is_free(&room, 4 * longest)).await;

        let mut longer = served.post("caller-9-key", longest + 1).await;
        longer.send(&body).await;
        longer.send(b" ").await;
        let longer = longer.answer().await;

        let no_room = r#"503 retry-after: 1 {"error":{"code":-32001,"message":"the server has no room for this request just now; retry shortly"},"id":null,"jsonrpc":"2.0"}"#;
        assert_eq!(past, [no_room; 4]);
        assert_eq!(read, [r#"200 {"id":1,"jsonrpc":"2.0","result":{}}"#; 4]);
        let too_long = r#"413 {"error":{"code":-32600,"message":"a message is at most 1048576 bytes, and this one is longer: send the work in several calls, a long import a part at a time"},"id":null,"jsonrpc":"2.0"}"#;
        assert_eq!(longer, too_long);
    }

    #[tokio::test]
    async fn a_body_that_stops_arriving_is_waited_for_until_the_service_stops() {
        let _installed = CapturedLines::new().install();
        let room = Arc::new(Allowance::new(ByteCount::new(1_000_000), 2));
        let john = Client::Account(AccountId::new("john-doe").unwrap());

        let served = ServedRoute::start(Garden::new(&room)).await;
        let mut refused = served.post("no-ones", 1_000).await;
        refused.send(b"[1, ").await;
        let mut admitted = served.post("john-doe-key", 1_000).await;
        admitted.send(b"[1, ").await;
        until(|| exchanges(&room, &john) == 1).await;
        served.stop();
        let stopped = [admitted.answer().await, refused.answer().await];

        assert_eq!(
            stopped,
            [
                r#"503 retry-after: 1 {"error":{"code":-32001,"message":"the server is restarting; retry shortly"},"id":null,"jsonrpc":"2.0"}"#,
                r#"401 {"error":{"code":-32001,"message":"the bearer is unknown, expired or revoked"},"id":null,"jsonrpc":"2.0"}"#,
            ]
        );
        assert!(is_free(&room, 1_000_000));
    }

    #[tokio::test]
    async fn a_request_keeps_its_exchange_until_its_answer_is_read() {
        let _installed = CapturedLines::new().install();
        let room = Arc::new(Allowance::new(ByteCount::new(1_000), 2));
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let garden = Garden::new(&room);
        let seen = Arc::clone(&garden.seen);
        let route = mcp_route(garden, &room, &engine).router();

        let call = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"garden_list_beds"}}"#;
        let answered = route.oneshot(johns(Body::from(call))).await.unwrap();

        assert_eq!(answered.status(), StatusCode::OK);
        assert_eq!(*seen.lock().unwrap(), [(1, false)]);
        let john = Client::Account(AccountId::new("john-doe").unwrap());
        assert_eq!((exchanges(&room, &john), is_free(&room, 1_000)), (1, false));

        let read = to_bytes(answered.into_body(), 1_000).await.unwrap();
        drop(read);
        assert_eq!((exchanges(&room, &john), is_free(&room, 1_000)), (0, true));
    }

    #[tokio::test]
    async fn an_account_that_reads_no_answer_is_refused_past_its_part_while_another_is_answered() {
        let captured = CapturedLines::new();
        let _installed = captured.install();
        let mebibyte = 1024 * 1024;
        let doors = Allowance::new(ByteCount::new(100 * mebibyte), 2);
        let room = Arc::new(doors.beside(
            ByteCount::new(48 * mebibyte),
            ByteCount::new(24 * mebibyte),
            4,
        ));
        let garden = Garden::new(&room).with_answers_of(10 * mebibyte);
        let served = ServedRoute::start(garden).await;

        let mut unread = Vec::new();
        for held in [10, 20] {
            let mut call = served.call("john-doe-key").await;
            call.head().await;
            assert!(!is_free(&room, (48 - held) * mebibyte));
            unread.push(call);
        }

        let refused = served.call("john-doe-key").await.answer().await;
        let read = served.call("jane-doe-key").await.answer().await;
        drop(unread);
        until(|| is_free(&room, 48 * mebibyte)).await;
        let again = served.call("john-doe-key").await.answer().await;

        assert_eq!(
            refused,
            r#"503 retry-after: 1 {"error":{"code":-32001,"message":"this account's requests and unread answers would hold 31457700 bytes with this answer, past the 25165824 they may. What was called has run: read the answers under way, then retry with the same request id and body"},"id":null,"jsonrpc":"2.0"}"#
        );
        assert_eq!([&read[..3], &again[..3]], ["200", "200"]);
        assert_eq!([read.len(), again.len()], [10_485_904; 2]);

        let told: Vec<Value> = captured
            .lines()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|line| line["operation"] == "garden.mcp.answer")
            .map(|line| json!([line["level"], line["outcome"]]))
            .collect();
        assert_eq!(told, [json!(["INFO", "client-held"])]);
    }

    #[tokio::test]
    async fn each_call_leaves_a_line_with_its_own_time_as_it_ends_and_one_whose_client_left_says_cut()
     {
        let captured = CapturedLines::new();
        let _installed = captured.install();
        let calls = || -> Vec<Value> {
            let lines = captured.lines();
            let lines = lines.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
            lines.filter(|line| line["operation"] == "garden.mcp.list_beds").collect()
        };
        let room = Arc::new(Allowance::new(Allowance::CLIENT_HELD, 2));

        let slow = Garden::new(&room).with_calls_of(Duration::from_millis(50));
        let served = ServedRoute::start(slow).await;
        let began = Instant::now();
        served.call("john-doe-key").await.answer().await;
        let took = began.elapsed().as_millis() as u64;

        let endless = Garden::new(&room).with_calls_of(Duration::from_secs(3_600));
        let seen = Arc::clone(&endless.seen);
        let served = ServedRoute::start(endless).await;
        let call = served.call("john-doe-key").await;
        until(|| seen.lock().unwrap().len() == 1).await;
        drop(call);
        until(|| calls().len() == 2).await;

        let lines = calls();
        let outcomes: Vec<&Value> = lines.iter().map(|line| &line["outcome"]).collect();
        assert_eq!(outcomes, ["ok", "cut"]);

        let told = lines[0]["duration_ms"].as_u64().unwrap();
        assert!((50..=took).contains(&told), "{told} ms of {took}");
    }

    #[tokio::test]
    async fn each_way_a_body_goes_unread_is_told_apart_and_a_503_says_when_to_send_it_again() {
        let unread = [
            UnreadBody::NoRoom(ShareRefusal::ClientExchanges { most: 4 }),
            UnreadBody::NoRoom(ShareRefusal::ClientHeld {
                asked: ByteCount::new(80_000_000),
                bound: ByteCount::new(16_777_216),
            }),
            UnreadBody::NoRoom(ShareRefusal::DoorsHeld {
                asked: ByteCount::new(200_000_000),
                bound: ByteCount::new(100_000_000),
            }),
            UnreadBody::Stopping,
            UnreadBody::TooLong {
                most: ByteCount::new(1_000),
            },
            UnreadBody::BrokenOff(axum::Error::new("Big break")),
        ];

        let mut answered = Vec::new();
        for unread in unread {
            let response = Refused::from(unread).into_response();
            let status = response.status().as_u16();
            let retry =
                response.headers().get(RETRY_AFTER).map(|value| value.to_str().unwrap().to_owned());
            let body = to_bytes(response.into_body(), 1_024).await.unwrap();
            answered.push((status, retry, String::from_utf8(body.to_vec()).unwrap()));
        }

        let told = |message: &str| {
            format!(
                r#"{{"error":{{"code":-32001,"message":"{message}"}},"id":null,"jsonrpc":"2.0"}}"#
            )
        };
        let again = Some("1".to_owned());
        assert_eq!(
            answered,
            [
                (
                    503,
                    again.clone(),
                    told("this account has 4 requests under way, the most it may; retry shortly")
                ),
                (
                    503,
                    again.clone(),
                    told(
                        "this account's requests and unread answers would hold 80000000 bytes, past the 16777216 they may: read the answers under way, then retry"
                    )
                ),
                (
                    503,
                    again.clone(),
                    told("the server has no room for this request just now; retry shortly")
                ),
                (503, again, told("the server is restarting; retry shortly")),
                (
                    413,
                    None,
                    r#"{"error":{"code":-32600,"message":"a message is at most 1000 bytes, and this one is longer: send the work in several calls, a long import a part at a time"},"id":null,"jsonrpc":"2.0"}"#.to_owned()
                ),
                (
                    400,
                    None,
                    "Failed to buffer the request body: Big break".to_owned()
                ),
            ]
        );
    }
}
