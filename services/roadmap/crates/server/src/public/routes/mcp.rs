use std::sync::Arc;
use std::time::Instant;

use actions::edits::Edits;
use actions::reads::Reads;
use axum::Extension;
use axum::extract::{Request, State};
use axum::http::header::{ALLOW, CONTENT_TYPE, RETRY_AFTER};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use mcp::protocol::{Endpoint, Messages, Posted, TransportHeaders, TransportRefusal};
use sync_core::limits::{ByteCount, TRANSIENT_RETRY};
use sync_http::errors::ShareRefusal;
use sync_http::head::Peer;
use sync_server::client::Client;

use crate::config::McpOrigins;
use crate::credentials::admission::{McpAdmission, Unadmitted};
use crate::credentials::credential::{CredentialSource, McpCredential};
use crate::errors::UnreadBody;
use crate::public::body::BodyReader;
use crate::public::cors::McpExposure;

// `/roadmap/mcp` over streamable HTTP: an admitted MCP credential's calls, in sessions bound to it.
pub struct McpRoute<R, W, S> {
    endpoint: Endpoint<R, W>,
    admission: McpAdmission<S>,
    origins: McpOrigins,
    bodies: BodyReader,
}

impl<R: Reads + 'static, W: Edits + 'static, S: CredentialSource + 'static> McpRoute<R, W, S> {
    pub const PATH: &str = "/roadmap/mcp";
    pub const SESSION: &str = "mcp-session-id";
    pub const VERSION: &str = "mcp-protocol-version";
    // Many times the longest call an agent writes: parsed, the densest JSON takes a hundred times its length.
    pub const BODY_BYTES: ByteCount = ByteCount::new(1024 * 1024);

    pub fn new(
        endpoint: Endpoint<R, W>,
        admission: McpAdmission<S>,
        origins: McpOrigins,
        bodies: BodyReader,
    ) -> Self {
        Self {
            endpoint,
            admission,
            origins,
            bodies,
        }
    }

    pub fn endpoint(&self) -> &Endpoint<R, W> {
        &self.endpoint
    }

    // Who asks and in which session, all from the head: the origin, then the credential, then the transport's headers.
    pub async fn admit(
        &self,
        exposure: &McpExposure,
        headers: &HeaderMap,
    ) -> Result<(McpCredential, TransportHeaders), Refused> {
        if exposure.refuses(headers) {
            return Err(TransportRefusal::OriginRefused.into());
        }
        let credential = self.admission.admit(headers).await?;
        let transport = Self::transport(headers)?;

        Ok((credential, transport))
    }

    pub fn transport(headers: &HeaderMap) -> Result<TransportHeaders, TransportRefusal> {
        TransportHeaders::new(
            headers.get(Self::SESSION).map(HeaderValue::as_bytes),
            headers.get(Self::VERSION).map(HeaderValue::as_bytes),
        )
    }

    // The body is read once its caller is admitted; a refused request's is discarded, so its client reads the refusal.
    pub async fn post(
        State(route): State<Arc<Self>>,
        Extension(peer): Extension<Peer>,
        request: Request,
    ) -> Response {
        let (head, body) = request.into_parts();
        let mut body = body.into_data_stream();
        let exposure = McpExposure::new(&route.origins, &head.headers);

        let answered: Result<Response, Refused> = async {
            let (credential, transport) = route.admit(&exposure, &head.headers).await?;

            let client = Client::Account(credential.account().clone());
            let sent = route.bodies.read(client, &mut body).await;
            let sent = sent.inspect_err(|unread| {
                let outcome = unread.outcome();
                tracing::info!(operation = "roadmap.mcp.body", outcome, "a call is not read: {unread}");
            })?;
            let messages = Messages::new(sent.bytes())?;

            let started = Instant::now();
            let holder = credential.holder();
            let caller = credential.caller();
            let posted =
                route.endpoint.post(&holder, &caller, &transport, &messages, started).await;
            // Its exchange ends here and not before: an account has so many requests in hand at once.
            drop(sent);

            match posted {
                Err(error) => {
                    tracing::error!(operation = "roadmap.mcp", %error, "no session id could be minted");
                    Ok(StatusCode::SERVICE_UNAVAILABLE.into_response())
                }
                Ok(Posted::Accepted) => Ok(StatusCode::ACCEPTED.into_response()),
                Ok(Posted::Refused(refusal)) => Err(refusal.into()),
                Ok(Posted::Answered {
                    body,
                    opened,
                    calls,
                }) => {
                    for called in calls {
                        let tool = called.tool().map_or("unknown_tool", |tool| tool.name());
                        tracing::info!(
                            operation = format!("roadmap.mcp.{tool}"),
                            outcome = called.outcome(),
                            duration_ms = started.elapsed().as_millis() as u64,
                            failure = called.failure(),
                            "a tool was called"
                        );
                    }

                    let mut response =
                        ([(CONTENT_TYPE, "application/json")], body.into_string()).into_response();
                    if let Some(opened) =
                        opened.and_then(|id| HeaderValue::from_str(id.as_str()).ok())
                    {
                        response.headers_mut().insert(Self::SESSION, opened);
                    }
                    Ok(response)
                }
            }
        }
        .await;

        let response = match answered {
            Ok(response) => response,
            Err(refused) => {
                route.bodies.discard(peer, &head.headers, &mut body).await;
                refused.into_response()
            }
        };
        exposure.dressed(response)
    }

    // No stream is offered from the server's side, though the transport's headers are read as on every method.
    pub async fn get(State(route): State<Arc<Self>>, headers: HeaderMap) -> Response {
        let exposure = McpExposure::new(&route.origins, &headers);

        let response = match Self::transport(&headers) {
            Ok(_) => (StatusCode::METHOD_NOT_ALLOWED, [(ALLOW, "POST, DELETE")]).into_response(),
            Err(refusal) => Refused::from(refusal).into_response(),
        };
        exposure.dressed(response)
    }

    // Ends the caller's own session: another's, or one gone, is unknown to them.
    pub async fn delete(State(route): State<Arc<Self>>, headers: HeaderMap) -> Response {
        let exposure = McpExposure::new(&route.origins, &headers);

        let ended: Result<(), Refused> = async {
            let (credential, transport) = route.admit(&exposure, &headers).await?;

            route.endpoint.delete(&credential.holder(), &transport)?;
            Ok(())
        }
        .await;

        let response = match ended {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(refused) => refused.into_response(),
        };
        exposure.dressed(response)
    }

    pub async fn preflight(State(route): State<Arc<Self>>, headers: HeaderMap) -> Response {
        McpExposure::new(&route.origins, &headers).preflight()
    }
}

// Why a request is answered before any message of it is: its caller, its transport or its body is refused.
#[derive(Debug)]
pub enum Refused {
    Unadmitted(Unadmitted),
    Transport(TransportRefusal),
    BrokenOff(axum::Error),
}

impl From<Unadmitted> for Refused {
    fn from(unadmitted: Unadmitted) -> Self {
        Self::Unadmitted(unadmitted)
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
            Self::Unadmitted(unadmitted) => return unadmitted.into_response(),
            Self::BrokenOff(error) => {
                let told = format!("Failed to buffer the request body: {error}");
                return (StatusCode::BAD_REQUEST, told).into_response();
            }
            Self::Transport(refusal) => refusal,
        };
        let status = match refusal {
            TransportRefusal::OriginRefused => StatusCode::FORBIDDEN,
            TransportRefusal::SessionUnknown => StatusCode::NOT_FOUND,
            TransportRefusal::TooLong { .. } => StatusCode::PAYLOAD_TOO_LARGE,
            TransportRefusal::HeaderUnreadable(_)
            | TransportRefusal::VersionUnsupported(_)
            | TransportRefusal::VersionNotAgreed { .. }
            | TransportRefusal::Unparsable
            | TransportRefusal::NotAMessage(_)
            | TransportRefusal::InitializeNotified
            | TransportRefusal::SessionMissing
            | TransportRefusal::BatchUnsupported(_)
            | TransportRefusal::BatchEmpty
            | TransportRefusal::BatchTooLong { .. } => StatusCode::BAD_REQUEST,
            TransportRefusal::CallerExchanges { .. }
            | TransportRefusal::CallerHeld { .. }
            | TransportRefusal::NoRoom
            | TransportRefusal::Stopping => StatusCode::SERVICE_UNAVAILABLE,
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
    use std::collections::BTreeMap;
    use std::net::SocketAddr;
    use std::num::NonZeroUsize;
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;

    use actions::create_subtree::SubtreeAnswer;
    use actions::edits::{AccountEdit, AccountReplies, Replies, Sending, TreeEdit};
    use actions::errors::{EditFailure, ReadFailure, Resend};
    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::HeaderName;
    use axum::routing::post;
    use binding::binding::RoadmapBinding;
    use binding::codec::RoadmapType;
    use binding::errors::{CodecError, StoredAccountError};
    use domain::account::Account;
    use domain::addresses::AppOrigin;
    use domain::ids::{AccountId, FracKey, StepId, TreeId, TreeSeq};
    use domain::plans::create_subtree::NewSubtree;
    use domain::plans::create_tree::{NewTree, TreeCreated};
    use domain::plans::planned::{Caller, Grant};
    use domain::reads::head::Around;
    use domain::reads::reading::TreeRead;
    use domain::reads::summaries::TreeSummaries;
    use domain::records::{Meta, Step, Tree};
    use domain::roadmap::Roadmap;
    use domain::time::RecordStamp;
    use futures_util::stream;
    use serde_json::Value;
    use sync_core::id::{AccountId as EngineAccount, RecordId, RecordKey};
    use sync_core::json::Json;
    use sync_http::allowance::{Allowance, Share};
    use sync_http::connections::{ConnectionLimits, Connections};
    use sync_http::head::AddressSource;
    use sync_server::client::ClientAddress;
    use sync_server::errors::{AdapterReport, CredentialsFault, StoreFault, TransientCause};
    use sync_server::ports::principal::SessionToken;
    use sync_server::ports::store::RowAddress;
    use sync_server::threads::EngineThreads;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::time::{sleep, timeout};
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::credentials::credential::{
        Audience, Credential, CredentialId, McpCredential, McpKind,
    };
    use crate::telemetry::CapturedLines;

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
                EngineAccount::new(name).unwrap(),
                None,
                vec![Grant::Read],
            );
            Ok(Some(Credential::Mcp(key)))
        }
    }

    // No tree to edit: every edit answers as one of a tree the store does not hold.
    struct NoTrees;

    impl Edits for NoTrees {
        async fn edit<E: TreeEdit, P: Replies<E::Receipt>>(
            &self,
            _caller: &Caller,
            _sending: &Sending,
            edit: &E,
            _replies: &P,
        ) -> Result<String, EditFailure> {
            Err(EditFailure::NoSuchTree(edit.tree()))
        }

        async fn edit_account<E: AccountEdit, P: AccountReplies<E::Receipt>>(
            &self,
            _caller: &Caller,
            _sending: &Sending,
            _edit: &E,
            _replies: &P,
        ) -> Result<String, EditFailure> {
            Err(EditFailure::Busy(Resend::Same))
        }

        async fn create_tree(
            &self,
            _caller: &Caller,
            _sending: &Sending,
            _tree: &NewTree,
        ) -> Result<TreeCreated, EditFailure> {
            Err(EditFailure::Busy(Resend::Same))
        }

        async fn create_subtree(
            &self,
            _caller: &Caller,
            _sending: &Sending,
            holder: TreeId,
            _subtree: &NewSubtree,
        ) -> Result<SubtreeAnswer, EditFailure> {
            Err(EditFailure::NoSuchTree(holder))
        }
    }

    // A roadmap whose texts identify its owner, one whose title the codec cannot read, and one no connection is free for.
    struct SecretReads;

    impl Reads for SecretReads {
        async fn read_tree(
            &self,
            caller: &Caller,
            tree: TreeId,
            _: Around,
        ) -> Result<TreeRead, ReadFailure> {
            let readable = TreeId::new("t_0000000000000001").unwrap();
            if tree == TreeId::new("t_0000000000000003").unwrap() {
                let pool = AdapterReport::new("postgres", "no connection is free");
                let busy = StoreFault::Transient(TransientCause::Pool(pool));
                return Err(ReadFailure::Store(busy));
            }
            if tree != readable {
                let codec = Arc::clone(RoadmapBinding::new().unwrap().codec());
                let meta = RecordKey::new(
                    codec.type_decl(RoadmapType::Meta).id(),
                    RecordId::named("meta"),
                );
                let address = RowAddress::new(codec.tree_scope(tree), meta);
                let title = Json::String("John Doe's secret title".into());
                let unread = CodecError::new(address, "title", Some(&title));
                return Err(ReadFailure::Account(StoredAccountError::Codec(unread)));
            }

            let meta = Meta::new("John Doe's secret title".to_owned())
                .with_guide("John Doe's secret guide".to_owned());
            let step = Step::new(StepId::new("big-task").unwrap(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_label("John Doe's secret label".to_owned())
                .with_description("John Doe's secret description".to_owned());
            let roadmap = Roadmap::new(
                readable,
                Some(meta),
                vec![step],
                vec![],
                vec![],
                vec![],
                vec![],
            )
            .unwrap();
            let account = Account::new(
                AccountId::new("john-doe"),
                vec![Tree::new(readable, None)],
                vec![roadmap],
            )
            .unwrap();

            Ok(TreeRead::new(account, caller, readable, TreeSeq::new(1)).unwrap())
        }

        async fn list_trees(&self, caller: &Caller) -> Result<TreeSummaries, ReadFailure> {
            let account = Account::new(caller.account().clone(), Vec::new(), Vec::new()).unwrap();
            Ok(TreeSummaries::new(&account, &BTreeMap::new()))
        }
    }

    // The route over the reads given, its bodies held in `room` until `engine` closes.
    fn mcp_route<R: Reads + 'static>(
        reads: R,
        origins: McpOrigins,
        room: &Arc<Allowance>,
        engine: &Arc<EngineThreads>,
    ) -> Arc<McpRoute<R, NoTrees, ReadKeys>> {
        let endpoint = Endpoint::new(reads, NoTrees, AppOrigin::new("https://windmill.works"));
        let admission =
            McpAdmission::new(Arc::new(ReadKeys), "https://api.windmill.works/metadata");
        let addresses = AddressSource::Edge(HeaderName::from_static("cf-connecting-ip"));
        let bodies = BodyReader::new(
            Arc::clone(room),
            Arc::clone(engine),
            addresses,
            McpRoute::<R, NoTrees, ReadKeys>::BODY_BYTES,
        );

        Arc::new(McpRoute::new(endpoint, admission, origins, bodies))
    }

    fn request(headers: &HeaderMap, body: &'static str) -> Request {
        let mut request = Request::new(Body::from(body));
        *request.headers_mut() = headers.clone();
        request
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

    // The route on a listener of the service's own kind, its connections the library's.
    struct ServedRoute {
        address: SocketAddr,
        stop: CancellationToken,
    }

    impl ServedRoute {
        async fn start(room: &Arc<Allowance>, limits: ConnectionLimits) -> Self {
            let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
            let route = mcp_route(SecretReads, McpOrigins::Any, room, &engine);
            let router =
                Router::new().route("/roadmap/mcp", post(McpRoute::post)).with_state(route);

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let stop = CancellationToken::new();
            let connections = Connections::new(engine).with_limits(limits);
            tokio::spawn(connections.serve(listener, router, stop.clone()));
            Self { address, stop }
        }

        // A post whose head is sent, from the address and under the bearer given, of a body `length` bytes long.
        async fn post(&self, address: &str, bearer: &str, length: usize) -> SentPost {
            let mut stream = TcpStream::connect(self.address).await.unwrap();
            let head = format!(
                "POST /roadmap/mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                 CF-Connecting-IP: {address}\r\nAuthorization: Bearer {bearer}\r\n\
                 Content-Length: {length}\r\n\r\n"
            );
            stream.write_all(head.as_bytes()).await.unwrap();
            SentPost(stream)
        }
    }

    // A post on a connection of its own, its body sent and its answer read by hand.
    struct SentPost(TcpStream);

    impl SentPost {
        async fn send(&mut self, body: &[u8]) {
            self.0.write_all(body).await.unwrap();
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
    async fn a_tool_s_line_names_its_tool_outcome_and_duration_but_no_text_of_the_roadmap() {
        let room = Arc::new(Allowance::new(ByteCount::new(1_000_000), 2));
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let route = mcp_route(SecretReads, McpOrigins::Listed(vec![]), &room, &engine);

        let captured = CapturedLines::new();
        let _installed = captured.install();

        let mut headers = HeaderMap::new();
        headers.insert(
            "authorization",
            HeaderValue::from_static("Bearer john-doe-key"),
        );
        let initialize = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        let opened = McpRoute::post(
            State(Arc::clone(&route)),
            Extension(Peer::new("192.0.2.10".parse().unwrap())),
            request(&headers, initialize),
        )
        .await;
        headers.insert(
            McpRoute::<SecretReads, NoTrees, ReadKeys>::SESSION,
            opened.headers()["mcp-session-id"].clone(),
        );

        let calls = [
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"roadmap_get_tree","arguments":{"treeId":"t_0000000000000001","fields":["id","label","description"]}}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"roadmap_find_nodes","arguments":{"treeId":"t_0000000000000001","query":"John Doe's secret"}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"roadmap_get_tree","arguments":{"treeId":"t_0000000000000002"}}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"roadmap_get_tree","arguments":{"treeId":"t_0000000000000003"}}}"#,
        ];
        let mut answers = Vec::new();
        for call in calls {
            let answered = McpRoute::post(
                State(Arc::clone(&route)),
                Extension(Peer::new("192.0.2.10".parse().unwrap())),
                request(&headers, call),
            )
            .await;
            let body = to_bytes(answered.into_body(), 1 << 20).await.unwrap();
            answers.push(String::from_utf8(body.to_vec()).unwrap());
        }

        let lines = captured.lines();
        let logged: Vec<Value> =
            lines.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let counted: Vec<(&str, &str, bool)> = logged
            .iter()
            .map(|line| {
                let operation = line["operation"].as_str().unwrap();
                let outcome = line["outcome"].as_str().unwrap();
                (operation, outcome, line["duration_ms"].is_u64())
            })
            .collect();
        let answered_secret = answers.iter().filter(|answer| answer.contains("secret")).count();
        assert_eq!(
            counted,
            [
                ("roadmap.mcp.get_tree", "ok", true),
                ("roadmap.mcp.find_nodes", "ok", true),
                ("roadmap.mcp.get_tree", "failed", true),
                ("roadmap.mcp.get_tree", "busy", true),
            ]
        );
        assert_eq!(
            answers[3],
            r#"{"id":5,"jsonrpc":"2.0","result":{"content":[{"text":"roadmap_get_tree: the roadmap is busy just now and this send wrote nothing. Send the same call again in a moment.","type":"text"}],"isError":true}}"#
        );
        assert_eq!(answered_secret, 2);
        assert_eq!(lines.matches("secret").count(), 0);
    }

    #[tokio::test]
    async fn a_tool_s_duration_begins_once_its_message_has_arrived_however_long_that_took() {
        let room = Arc::new(Allowance::new(ByteCount::new(1_000_000), 2));
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let route = mcp_route(SecretReads, McpOrigins::Any, &room, &engine);
        let captured = CapturedLines::new();
        let _installed = captured.install();

        let mut headers = HeaderMap::new();
        headers.insert(
            "authorization",
            HeaderValue::from_static("Bearer john-doe-key"),
        );
        let initialize = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        let peer = Extension(Peer::new("192.0.2.10".parse().unwrap()));
        let opened = McpRoute::post(
            State(Arc::clone(&route)),
            peer,
            request(&headers, initialize),
        )
        .await;
        headers.insert(
            McpRoute::<SecretReads, NoTrees, ReadKeys>::SESSION,
            opened.headers()["mcp-session-id"].clone(),
        );

        let arrived = Arc::new(OnceLock::new());
        let arriving = Arc::clone(&arrived);
        let slow = stream::once(async move {
            sleep(Duration::from_millis(500)).await;
            arriving.set(Instant::now()).unwrap();
            let listing = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"roadmap_list_trees"}}"#;
            Ok::<_, axum::Error>(listing)
        });
        let mut sent = request(&headers, "");
        *sent.body_mut() = Body::from_stream(slow);
        let answered = McpRoute::post(State(route), peer, sent).await;
        let since_it_arrived = arrived.get().unwrap().elapsed();

        let logged: Value = serde_json::from_str(captured.lines().trim()).unwrap();
        let told = Duration::from_millis(logged["duration_ms"].as_u64().unwrap());
        assert_eq!(answered.status(), StatusCode::OK);
        assert_eq!(logged["operation"], "roadmap.mcp.list_trees");
        assert!(
            told <= since_it_arrived,
            "{told:?} is told of a call whose message arrived {since_it_arrived:?} ago"
        );
    }

    #[tokio::test]
    async fn every_method_refuses_the_origin_then_the_credential_then_the_transport_each_in_its_own_words()
     {
        let _installed = CapturedLines::new().install();
        let room = Arc::new(Allowance::new(ByteCount::new(1_000_000), 2));
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let origins = McpOrigins::Listed(vec![HeaderValue::from_static("https://claude.ai")]);
        let route = mcp_route(SecretReads, origins, &room, &engine);

        let mut with_bearer = HeaderMap::new();
        with_bearer.insert(
            "authorization",
            HeaderValue::from_static("Bearer john-doe-key"),
        );
        let mut old_version = HeaderMap::new();
        old_version.insert(
            "mcp-protocol-version",
            HeaderValue::from_static("2023-01-01"),
        );
        let mut refused_origin = old_version.clone();
        refused_origin.insert(
            "origin",
            HeaderValue::from_static("https://john-doe.example"),
        );
        let mut unreadable_session = with_bearer.clone();
        unreadable_session.insert(
            "mcp-session-id",
            HeaderValue::from_bytes(b"caf\xc3\xa9").unwrap(),
        );

        let peer = Peer::new("192.0.2.10".parse().unwrap());
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let responses = [
            McpRoute::post(
                State(Arc::clone(&route)),
                Extension(peer),
                request(&refused_origin, ping),
            )
            .await,
            McpRoute::delete(State(Arc::clone(&route)), refused_origin).await,
            McpRoute::post(
                State(Arc::clone(&route)),
                Extension(peer),
                request(&old_version, ping),
            )
            .await,
            McpRoute::get(State(Arc::clone(&route)), old_version).await,
            McpRoute::get(State(Arc::clone(&route)), HeaderMap::new()).await,
            McpRoute::post(
                State(Arc::clone(&route)),
                Extension(peer),
                request(&unreadable_session, ping),
            )
            .await,
            McpRoute::delete(State(Arc::clone(&route)), unreadable_session).await,
            McpRoute::delete(State(Arc::clone(&route)), with_bearer).await,
        ];
        let mut answered = Vec::new();
        for response in responses {
            let status = response.status().as_u16();
            let allowed =
                response.headers().get(ALLOW).map(|value| value.to_str().unwrap().to_owned());
            let body = to_bytes(response.into_body(), 1_024).await.unwrap();
            answered.push((status, allowed, String::from_utf8(body.to_vec()).unwrap()));
        }

        let unreadable = r#"{"error":{"code":-32600,"message":"Mcp-Session-Id must be one or more visible ASCII characters"},"id":null,"jsonrpc":"2.0"}"#;
        let refused_origin =
            r#"{"error":{"code":-32600,"message":"origin not allowed"},"id":null,"jsonrpc":"2.0"}"#;
        let expected = [
            (403, None, refused_origin),
            (403, None, refused_origin),
            (
                401,
                None,
                r#"{"error":{"code":-32001,"message":"authorization required: send a personal MCP key or an OAuth token as an Authorization bearer"},"id":null,"jsonrpc":"2.0"}"#,
            ),
            (
                400,
                None,
                r#"{"error":{"code":-32600,"message":"MCP-Protocol-Version \"2023-01-01\" is not one this server speaks: 2025-06-18, 2025-03-26, 2024-11-05"},"id":null,"jsonrpc":"2.0"}"#,
            ),
            (405, Some("POST, DELETE".to_owned()), ""),
            (400, None, unreadable),
            (400, None, unreadable),
            (
                400,
                None,
                r#"{"error":{"code":-32600,"message":"Mcp-Session-Id header required"},"id":null,"jsonrpc":"2.0"}"#,
            ),
        ]
        .map(|(status, allowed, body)| (status, allowed, body.to_owned()));
        assert_eq!(answered, expected);
    }

    #[tokio::test]
    async fn posts_no_credential_admits_hold_no_room_while_they_arrive_and_read_their_refusal() {
        let _installed = CapturedLines::new().install();
        let whole_room = 2 * 1024 * 1024;
        let room = Arc::new(Allowance::new(ByteCount::new(whole_room), 2));
        let served = ServedRoute::start(&room, ConnectionLimits::new()).await;

        let longest = 1024 * 1024;
        let unfinished = vec![b' '; longest - 1];
        let mut posts = Vec::new();
        for post in 0..20 {
            let address = format!("192.0.2.{}", post % 2);
            let mut sent = served.post(&address, "no-ones", longest).await;
            sent.send(&unfinished).await;
            posts.push(sent);
        }

        let nearby = Client::Address(ClientAddress::new("192.0.2.1".parse().unwrap()));
        until(|| exchanges(&room, &nearby) == 10).await;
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
        let served = ServedRoute::start(&room, ConnectionLimits::new()).await;

        let mut body = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#.to_vec();
        body.resize(longest, b' ');
        let (unfinished, last) = body.split_at(longest - 1);

        let mut held = Vec::new();
        for caller in 1..=4 {
            let bearer = format!("caller-{caller}-key");
            let mut post = served.post("192.0.2.10", &bearer, longest).await;
            post.send(unfinished).await;
            until(|| !is_free(&room, (4 - caller) * longest + 1)).await;
            held.push(post);
        }

        let mut past = Vec::new();
        for caller in 5..=8 {
            let bearer = format!("caller-{caller}-key");
            let mut post = served.post("192.0.2.10", &bearer, longest).await;
            post.send(&body).await;
            past.push(post.answer().await);
        }
        let mut read = Vec::new();
        for mut post in held {
            post.send(last).await;
            read.push(post.answer().await);
        }
        until(|| is_free(&room, 4 * longest)).await;

        let mut longer = served.post("192.0.2.10", "caller-9-key", longest + 1).await;
        longer.send(&body).await;
        longer.send(b" ").await;
        let longer = longer.answer().await;

        let no_room = r#"503 retry-after: 1 {"error":{"code":-32001,"message":"the server has no room for this request just now; retry shortly"},"id":null,"jsonrpc":"2.0"}"#;
        assert_eq!(past, [no_room; 4]);
        let no_session = r#"400 {"error":{"code":-32600,"message":"Mcp-Session-Id header required"},"id":null,"jsonrpc":"2.0"}"#;
        assert_eq!(read, [no_session; 4]);
        let too_long = r#"413 {"error":{"code":-32600,"message":"a message is at most 1048576 bytes, and this one is longer: send the work in several calls, a long import a part at a time"},"id":null,"jsonrpc":"2.0"}"#;
        assert_eq!(longer, too_long);
    }

    #[tokio::test]
    async fn a_body_that_stops_arriving_is_waited_for_until_the_service_stops_or_its_deadline_passes()
     {
        let _installed = CapturedLines::new().install();
        let room = Arc::new(Allowance::new(ByteCount::new(1_000_000), 2));
        let john = Client::Account(EngineAccount::new("john-doe").unwrap());
        let nearby = Client::Address(ClientAddress::new("192.0.2.10".parse().unwrap()));

        let patient = ServedRoute::start(&room, ConnectionLimits::new()).await;
        let mut admitted = patient.post("192.0.2.10", "john-doe-key", 1_000).await;
        admitted.send(b"[1, ").await;
        let mut refused = patient.post("192.0.2.10", "no-ones", 1_000).await;
        refused.send(b"[1, ").await;
        until(|| exchanges(&room, &john) == 1 && exchanges(&room, &nearby) == 1).await;
        patient.stop.cancel();
        let stopped = [admitted.answer().await, refused.answer().await];

        let limits = ConnectionLimits::new().with_exchange(Duration::from_millis(300));
        let hasty = ServedRoute::start(&room, limits).await;
        let mut late = hasty.post("192.0.2.10", "john-doe-key", 1_000).await;
        late.send(b"[1, ").await;
        let late = late.answer().await;
        until(|| exchanges(&room, &john) == 0).await;

        assert_eq!(
            stopped,
            [
                r#"503 retry-after: 1 {"error":{"code":-32001,"message":"the server is restarting; retry shortly"},"id":null,"jsonrpc":"2.0"}"#,
                r#"401 {"error":{"code":-32001,"message":"the bearer is unknown, expired or revoked"},"id":null,"jsonrpc":"2.0"}"#,
            ]
        );
        assert_eq!(late, "");
        assert!(is_free(&room, 1_000_000));
    }

    // Reads that tell, as each is asked, how many exchanges John has under way and whether all the room is free.
    struct WatchedReads {
        room: Arc<Allowance>,
        seen: Arc<Mutex<Vec<(usize, bool)>>>,
    }

    impl Reads for WatchedReads {
        async fn read_tree(
            &self,
            _caller: &Caller,
            tree: TreeId,
            _: Around,
        ) -> Result<TreeRead, ReadFailure> {
            Err(ReadFailure::NoSuchTree(tree))
        }

        async fn list_trees(&self, caller: &Caller) -> Result<TreeSummaries, ReadFailure> {
            let john = Client::Account(EngineAccount::new("john-doe").unwrap());
            let seen = (exchanges(&self.room, &john), is_free(&self.room, 1_000));
            self.seen.lock().unwrap().push(seen);
            SecretReads.list_trees(caller).await
        }
    }

    #[tokio::test]
    async fn a_request_keeps_its_exchange_until_its_calls_are_answered() {
        let _installed = CapturedLines::new().install();
        let room = Arc::new(Allowance::new(ByteCount::new(1_000), 2));
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reads = WatchedReads {
            room: Arc::clone(&room),
            seen: Arc::clone(&seen),
        };
        let route = mcp_route(reads, McpOrigins::Any, &room, &engine);
        let peer = Peer::new("192.0.2.10".parse().unwrap());

        let mut headers = HeaderMap::new();
        headers.insert(
            "authorization",
            HeaderValue::from_static("Bearer john-doe-key"),
        );
        let initialize = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#;
        let opening = request(&headers, initialize);
        let opened = McpRoute::post(State(Arc::clone(&route)), Extension(peer), opening).await;
        headers.insert("mcp-session-id", opened.headers()["mcp-session-id"].clone());

        let calls = r#"[
            {"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"roadmap_list_trees"}},
            {"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"roadmap_list_trees","arguments":{}}}
        ]"#;
        let answered =
            McpRoute::post(State(route), Extension(peer), request(&headers, calls)).await;

        assert_eq!(answered.status(), StatusCode::OK);
        assert_eq!(*seen.lock().unwrap(), [(1, false), (1, false)]);
        let john = Client::Account(EngineAccount::new("john-doe").unwrap());
        assert_eq!(exchanges(&room, &john), 0);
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
                        "this account's requests under way would hold 80000000 bytes, past the 16777216 they may; retry shortly"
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
