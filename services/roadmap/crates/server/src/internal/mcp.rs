use std::sync::Arc;

use actions::create_subtree::CreateSubtree;
use actions::create_tree::CreateTree;
use actions::edit_account::EditAccount;
use actions::edit_tree::EditTree;
use actions::edits::StoreEdits;
use actions::reads::StoreReads;
use actions::take_node::TakeNode;
use binding::codec::RecordCodec;
use mcp::roadmap_tools::RoadmapTools;
use product_roadmap::addresses::AppOrigin;
use service_shell::clock::OsEntropy;
use service_shell::errors::StartError;
use storage::agents::PgAgents;
use storage::assignments::PgAssignments;
use storage::batch::PgBatchWriter;
use sync_postgres::store::PgStore;

use crate::engine_calls::{EngineCalls, ServedCalls};
use crate::service::RoadmapHost;

// The roadmap's tools as the service serves them: reads over its store, edits as the engine's calls, agents in its table.
pub type ServedTools = RoadmapTools<
    StoreReads<PgStore>,
    StoreEdits<PgStore, ServedCalls>,
    TakeNode<PgStore, PgAgents, PgAssignments, PgBatchWriter>,
>;

pub fn served_tools(
    host: &RoadmapHost<'_>,
    codec: &Arc<RecordCodec>,
    origin: AppOrigin,
) -> Result<ServedTools, StartError> {
    let store = host.store();
    let calls = || -> Result<ServedCalls, StartError> {
        Ok(EngineCalls::new(
            host.agent_turns()?,
            Arc::clone(host.engine()),
            Arc::clone(codec),
        ))
    };
    // Foundings and plantings run under their own ceiling, as forks do; ids sent with no requestId are the host's.
    let planting_ceiling = host.ceiling();

    let reads = StoreReads::new(Arc::clone(&store), Arc::clone(codec));
    let edits = StoreEdits::new(
        EditTree::new(Arc::clone(&store), calls()?, Arc::clone(codec)),
        EditAccount::new(
            Arc::clone(&store),
            calls()?,
            Arc::clone(codec),
            Arc::new(OsEntropy),
        ),
        CreateTree::new(
            Arc::clone(&store),
            calls()?,
            Arc::clone(codec),
            Arc::new(OsEntropy),
            Arc::clone(&planting_ceiling),
        ),
        CreateSubtree::new(
            Arc::clone(&store),
            calls()?,
            Arc::clone(codec),
            Arc::new(OsEntropy),
            planting_ceiling,
        ),
    );

    let takes = TakeNode::new(
        store,
        Arc::clone(codec),
        PgAgents::new(),
        PgAssignments::new(),
        PgBatchWriter::tables(),
        Arc::clone(host.clock()),
    );

    Ok(RoadmapTools::new(reads, edits, takes, origin))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::num::NonZeroUsize;

    use actions::create_subtree::SubtreeAnswer;
    use actions::edits::{AccountEdit, AccountReplies, Edits, Replies, Sending, TreeEdit};
    use actions::errors::{EditFailure, ReadFailure, Resend, TakeFailure};
    use actions::reads::Reads;
    use actions::take_node::Takes;
    use axum::body::{Body, to_bytes};
    use axum::extract::Request;
    use binding::binding::RoadmapBinding;
    use binding::codec::RoadmapType;
    use binding::errors::{CodecError, StoredAccountError};
    use product_roadmap::account::Account;
    use product_roadmap::addresses::AppOrigin;
    use product_roadmap::agents::agent::SentAgent;
    use product_roadmap::agents::assignments::AgentSteps;
    use product_roadmap::ids::{AccountId, FracKey, StepId, TreeId, TreeSeq};
    use product_roadmap::plans::create_subtree::NewSubtree;
    use product_roadmap::plans::create_tree::{NewTree, TreeCreated};
    use product_roadmap::plans::planned::Caller;
    use product_roadmap::reads::head::Around;
    use product_roadmap::reads::reading::TreeRead;
    use product_roadmap::reads::summaries::TreeSummaries;
    use product_roadmap::records::{Meta, Step, Tree};
    use product_roadmap::roadmap::Roadmap;
    use product_roadmap::time::RecordStamp;
    use serde_json::Value;
    use service_mcp::endpoint::Endpoint;
    use service_mcp::protocol::PostedBody;
    use service_mcp::tools::AgentName;
    use service_process::telemetry::CapturedLines;
    use service_shell::credentials::credential::{
        Audience, Credential, CredentialId, CredentialSource, McpCredential, McpKind,
    };
    use service_shell::internal::mcp::admission::McpAdmission;
    use service_shell::internal::mcp::route::McpRoute;
    use service_shell::public::body::BodyReader;
    use sync_core::id::{AccountId as EngineAccount, RecordId, RecordKey};
    use sync_core::json::Json;
    use sync_core::limits::ByteCount;
    use sync_http::allowance::Allowance;
    use sync_http::head::AddressSource;
    use sync_server::errors::{AdapterReport, CredentialsFault, StoreFault, TransientCause};
    use sync_server::ports::principal::SessionToken;
    use sync_server::ports::store::RowAddress;
    use sync_server::threads::EngineThreads;
    use tower::ServiceExt;

    use super::*;
    use crate::product::ROADMAP;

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
                AgentName::new("Big laptop"),
                None,
                vec!["roadmap:read".to_owned()],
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

    // No connection is free for an agent that asks for a step.
    impl Takes for NoTrees {
        async fn take_node(
            &self,
            _caller: &Caller,
            _sent: &SentAgent,
            _ready: bool,
        ) -> Result<AgentSteps, TakeFailure> {
            let pool = AdapterReport::new("postgres", "no connection is free");
            Err(StoreFault::Transient(TransientCause::Pool(pool)).into())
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

    #[tokio::test]
    async fn a_tool_s_line_names_its_tool_outcome_and_duration_but_no_text_of_the_roadmap() {
        let room = Arc::new(Allowance::new(ByteCount::new(1_000_000), 2));
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let tools = RoadmapTools::new(
            SecretReads,
            NoTrees,
            NoTrees,
            AppOrigin::new("https://windmill.works"),
        );
        let route = McpRoute::new(
            ROADMAP,
            Endpoint::new(ROADMAP.operation("mcp"), tools).unwrap(),
            McpAdmission::new(ROADMAP, Arc::new(ReadKeys)),
            BodyReader::new(
                room,
                engine,
                AddressSource::Peer,
                ByteCount::new(PostedBody::MOST_BYTES),
            ),
        );
        let route = route.router();

        let captured = CapturedLines::new();
        let _installed = captured.install();

        let calls = [
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"roadmap_get_tree","arguments":{"treeId":"t_0000000000000001","fields":["id","label","description"]}}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"roadmap_find_nodes","arguments":{"treeId":"t_0000000000000001","query":"John Doe's secret"}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"roadmap_get_tree","arguments":{"treeId":"t_0000000000000002"}}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"roadmap_get_tree","arguments":{"treeId":"t_0000000000000003"}}}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"roadmap_take_node","arguments":{"agent":"secret-laptop","name":"John Doe's secret laptop","folder":"f_0000000000000001","kinds":["secret"],"ready":true}}}"#,
        ];
        let mut answers = Vec::new();
        for call in calls {
            let sent = Request::post("/mcp").header("authorization", "Bearer john-doe-key");
            let answered =
                route.clone().oneshot(sent.body(Body::from(call)).unwrap()).await.unwrap();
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
                ("roadmap.mcp.take_node", "busy", true),
            ]
        );
        assert_eq!(
            answers[3..],
            [
                r#"{"id":5,"jsonrpc":"2.0","result":{"content":[{"text":"roadmap_get_tree: the roadmap is busy just now and this send wrote nothing. Send the same call again in a moment.","type":"text"}],"isError":true}}"#,
                r#"{"id":6,"jsonrpc":"2.0","result":{"content":[{"text":"roadmap_take_node: the roadmap is busy just now and this send wrote nothing. Send the same call again in a moment.","type":"text"}],"isError":true}}"#,
            ]
        );
        assert_eq!(answered_secret, 2);
        assert_eq!(lines.matches("secret").count(), 0);
    }
}
