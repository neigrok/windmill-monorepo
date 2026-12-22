use std::sync::Arc;
use std::time::Instant;

use actions::edits::Edits;
use actions::reads::Reads;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::header::{ALLOW, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use mcp::protocol::{Endpoint, Posted, TransportHeaders, TransportRefusal};

use crate::config::McpOrigins;
use crate::credentials::admission::McpAdmission;
use crate::credentials::credential::CredentialSource;
use crate::public::cors::McpExposure;

// `/roadmap/mcp` over streamable HTTP: an admitted MCP credential's calls, in sessions bound to it.
pub struct McpRoute<R, W, S> {
    endpoint: Endpoint<R, W>,
    admission: McpAdmission<S>,
    origins: McpOrigins,
}

impl<R: Reads + 'static, W: Edits + 'static, S: CredentialSource + 'static> McpRoute<R, W, S> {
    pub const PATH: &str = "/roadmap/mcp";
    pub const SESSION: &str = "mcp-session-id";
    pub const VERSION: &str = "mcp-protocol-version";
    // C++'s body limit, which an import's description cap sits under, so its refusal is answered by name.
    pub const BODY_BYTES: usize = 8 * 1024 * 1024;

    pub fn new(endpoint: Endpoint<R, W>, admission: McpAdmission<S>, origins: McpOrigins) -> Self {
        Self {
            endpoint,
            admission,
            origins,
        }
    }

    pub fn endpoint(&self) -> &Endpoint<R, W> {
        &self.endpoint
    }

    pub async fn post(State(route): State<Arc<Self>>, headers: HeaderMap, body: Bytes) -> Response {
        let exposure = McpExposure::new(&route.origins, &headers);
        if exposure.refuses(&headers) {
            return exposure.dressed(Refused::new(TransportRefusal::OriginRefused).into_response());
        }
        let credential = match route.admission.admit(&headers).await {
            Ok(credential) => credential,
            Err(unadmitted) => return exposure.dressed(unadmitted.into_response()),
        };
        let sent = TransportHeaders::new(
            headers.get(Self::SESSION).map(HeaderValue::as_bytes),
            headers.get(Self::VERSION).map(HeaderValue::as_bytes),
        );
        let transport = match sent {
            Ok(transport) => transport,
            Err(refusal) => return exposure.dressed(Refused::new(refusal).into_response()),
        };

        let started = Instant::now();
        let holder = credential.holder();
        let caller = credential.caller();
        let posted = route.endpoint.post(&holder, &caller, &transport, &body, started).await;

        let response = match posted {
            Err(error) => {
                tracing::error!(operation = "roadmap.mcp", %error, "no session id could be minted");
                StatusCode::SERVICE_UNAVAILABLE.into_response()
            }
            Ok(Posted::Accepted) => StatusCode::ACCEPTED.into_response(),
            Ok(Posted::Refused(refusal)) => Refused::new(refusal).into_response(),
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
                if let Some(opened) = opened.and_then(|id| HeaderValue::from_str(id.as_str()).ok())
                {
                    response.headers_mut().insert(Self::SESSION, opened);
                }
                response
            }
        };
        exposure.dressed(response)
    }

    // No stream is offered from the server's side, though the transport's headers are read as on every method.
    pub async fn get(State(route): State<Arc<Self>>, headers: HeaderMap) -> Response {
        let exposure = McpExposure::new(&route.origins, &headers);
        let sent = TransportHeaders::new(
            headers.get(Self::SESSION).map(HeaderValue::as_bytes),
            headers.get(Self::VERSION).map(HeaderValue::as_bytes),
        );
        if let Err(refusal) = sent {
            return exposure.dressed(Refused::new(refusal).into_response());
        }

        let response = (StatusCode::METHOD_NOT_ALLOWED, [(ALLOW, "POST, DELETE")]).into_response();
        exposure.dressed(response)
    }

    // Ends the caller's own session: another's, or one gone, is unknown to them.
    pub async fn delete(State(route): State<Arc<Self>>, headers: HeaderMap) -> Response {
        let exposure = McpExposure::new(&route.origins, &headers);
        if exposure.refuses(&headers) {
            return exposure.dressed(Refused::new(TransportRefusal::OriginRefused).into_response());
        }
        let credential = match route.admission.admit(&headers).await {
            Ok(credential) => credential,
            Err(unadmitted) => return exposure.dressed(unadmitted.into_response()),
        };
        let sent = TransportHeaders::new(
            headers.get(Self::SESSION).map(HeaderValue::as_bytes),
            headers.get(Self::VERSION).map(HeaderValue::as_bytes),
        );
        let transport = match sent {
            Ok(transport) => transport,
            Err(refusal) => return exposure.dressed(Refused::new(refusal).into_response()),
        };

        let response = match route.endpoint.delete(&credential.holder(), &transport) {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(refusal) => Refused::new(refusal).into_response(),
        };
        exposure.dressed(response)
    }

    pub async fn preflight(State(route): State<Arc<Self>>, headers: HeaderMap) -> Response {
        McpExposure::new(&route.origins, &headers).preflight()
    }
}

// A transport refusal as HTTP answers it: a status of its own, and its null-id JSON-RPC error.
pub struct Refused(TransportRefusal);

impl Refused {
    pub fn new(refusal: TransportRefusal) -> Self {
        Self(refusal)
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let status = match self.0 {
            TransportRefusal::OriginRefused => StatusCode::FORBIDDEN,
            TransportRefusal::SessionUnknown => StatusCode::NOT_FOUND,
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
        };

        let body = self.0.body().into_string();
        (status, [(CONTENT_TYPE, "application/json")], body).into_response()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use actions::create_subtree::SubtreeAnswer;
    use actions::edits::{AccountEdit, AccountReplies, Replies, Sending, TreeEdit};
    use actions::errors::{EditFailure, ReadFailure, Resend};
    use axum::body::to_bytes;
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
    use serde_json::Value;
    use sync_core::id::{AccountId as EngineAccount, RecordId, RecordKey};
    use sync_core::json::Json;
    use sync_server::errors::CredentialsFault;
    use sync_server::ports::principal::SessionToken;
    use sync_server::ports::store::RowAddress;

    use super::*;
    use crate::credentials::credential::{
        Audience, Credential, CredentialId, McpCredential, McpKind,
    };
    use crate::telemetry::CapturedLines;

    // John Doe's read key, whatever bearer is sent.
    struct ReadKey;

    impl CredentialSource for ReadKey {
        async fn resolve(
            &self,
            _token: &SessionToken,
            _audience: Audience,
        ) -> Result<Option<Credential>, CredentialsFault> {
            let account = EngineAccount::new("john-doe").unwrap();
            let key = McpCredential::new(
                McpKind::Key,
                CredentialId::new("k-john"),
                account,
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

    // A roadmap whose every text identifies its owner, and a second whose stored title the codec cannot read.
    struct SecretReads;

    impl Reads for SecretReads {
        async fn read_tree(
            &self,
            caller: &Caller,
            tree: TreeId,
            _: Around,
        ) -> Result<TreeRead, ReadFailure> {
            let readable = TreeId::new("t_0000000000000001").unwrap();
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

    #[tokio::test]
    async fn a_tool_s_line_names_its_tool_outcome_and_duration_but_no_text_of_the_roadmap() {
        let endpoint = Endpoint::new(
            SecretReads,
            NoTrees,
            AppOrigin::new("https://windmill.works"),
        );
        let admission = McpAdmission::new(Arc::new(ReadKey), "https://api.windmill.works/metadata");
        let route = Arc::new(McpRoute::new(
            endpoint,
            admission,
            McpOrigins::Listed(Vec::new()),
        ));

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
            headers.clone(),
            Bytes::from(initialize),
        )
        .await;
        headers.insert(
            McpRoute::<SecretReads, NoTrees, ReadKey>::SESSION,
            opened.headers()["mcp-session-id"].clone(),
        );

        let calls = [
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"roadmap_get_tree","arguments":{"treeId":"t_0000000000000001","fields":["id","label","description"]}}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"roadmap_find_nodes","arguments":{"treeId":"t_0000000000000001","query":"John Doe's secret"}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"roadmap_get_tree","arguments":{"treeId":"t_0000000000000002"}}}"#,
        ];
        let mut answers = Vec::new();
        for call in calls {
            let answered = McpRoute::post(
                State(Arc::clone(&route)),
                headers.clone(),
                Bytes::from(call),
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
            ]
        );
        assert_eq!(answered_secret, 2);
        assert_eq!(lines.matches("secret").count(), 0);
    }

    #[tokio::test]
    async fn every_method_refuses_its_transport_in_a_status_and_a_sentence_of_its_own() {
        let _installed = CapturedLines::new().install();
        let endpoint = Endpoint::new(
            SecretReads,
            NoTrees,
            AppOrigin::new("https://windmill.works"),
        );
        let admission = McpAdmission::new(Arc::new(ReadKey), "https://api.windmill.works/metadata");
        let origins = McpOrigins::Listed(vec![HeaderValue::from_static("https://claude.ai")]);
        let route = Arc::new(McpRoute::new(endpoint, admission, origins));

        let mut with_bearer = HeaderMap::new();
        with_bearer.insert(
            "authorization",
            HeaderValue::from_static("Bearer john-doe-key"),
        );
        let mut refused_origin = with_bearer.clone();
        refused_origin.insert(
            "origin",
            HeaderValue::from_static("https://john-doe.example"),
        );
        let mut old_version = HeaderMap::new();
        old_version.insert(
            "mcp-protocol-version",
            HeaderValue::from_static("2023-01-01"),
        );
        let mut unreadable_session = with_bearer.clone();
        unreadable_session.insert(
            "mcp-session-id",
            HeaderValue::from_bytes(b"caf\xc3\xa9").unwrap(),
        );

        let ping = Bytes::from(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
        let responses = [
            McpRoute::post(
                State(Arc::clone(&route)),
                refused_origin.clone(),
                ping.clone(),
            )
            .await,
            McpRoute::delete(State(Arc::clone(&route)), refused_origin).await,
            McpRoute::get(State(Arc::clone(&route)), old_version).await,
            McpRoute::get(State(Arc::clone(&route)), HeaderMap::new()).await,
            McpRoute::post(State(Arc::clone(&route)), unreadable_session.clone(), ping).await,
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
}
