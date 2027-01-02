use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use actions::calls::PlannedCalls;
use actions::change_edges::ChangeEdges;
use actions::create_node::CreateNode;
use actions::delete_node::DeleteNode;
use actions::delete_tree::DeleteTree;
use actions::edit_tree::EditTree;
use actions::edits::{Landed, Replies, Sending};
use actions::errors::{CallFailure, EditFailure};
use actions::import_subgraph::ImportSubgraph;
use actions::reads::{Reads, StoreReads};
use actions::update_nodes::UpdateNodes;
use binding::binding::RoadmapBinding;
use binding::calls::built::CallAnswer;
use binding::calls::planned::{
    CallProgress, PlannedAdmits, PlannedBuilder, PlannedCall, PlannedRefusal,
};
use product_roadmap::ids::{AccountId, RequestId, StepId, TreeSeq};
use product_roadmap::plans::change_edges::EdgeChanges;
use product_roadmap::plans::create_node::NewNode;
use product_roadmap::plans::delete_node::Deletion;
use product_roadmap::plans::import_subgraph::{Graft, GraftNode, PrerequisiteMode};
use product_roadmap::plans::marks::{MarkAnswer, MarkRequest};
use product_roadmap::plans::planned::{Caller, Grant, HueChoice};
use product_roadmap::plans::pointers::Opens;
use product_roadmap::plans::update_nodes::{NodeEdit, NodeEdits, NodesUpdated};
use product_roadmap::reads::head::Around;
use product_roadmap::records::{EdgeKey, Hue, Life, MarkStatus};
use product_roadmap::values::StepLabel;
use sqlx::postgres::PgPoolOptions;
use sync_conformance::postgres::InPostgres;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId as EngineAccount;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_postgres::store::PgStore;
use sync_server::errors::{AdapterReport, CallError, RuleError, StoreFault, TransientCause};
use sync_server::ports::call::{Built, CallAdmits, FixedIntent, InOrder, Initial, IntentBuilder};
use sync_server::ports::product::{CallNote, Locked};

use crate::support::{
    EngineBeside, EngineCalls, admit_as, anns_roadmap, engine, engine_beside, json, tree,
    with_postgres,
};

// Answers where the edit landed, which is all a resend has to repeat.
struct LandedAt;

impl<R> Replies<R> for LandedAt {
    fn reply(&self, _receipt: &R, landed: Landed) -> String {
        match landed {
            Landed::DryRun(seq) => format!("dry run at {}", seq.value()),
            Landed::Written(seq) => format!("written at {}", seq.value()),
        }
    }
}

// Each mark row as the receipt answers it: step, prerequisites met, unchanged.
struct MarkRows;

impl Replies<NodesUpdated> for MarkRows {
    fn reply(&self, receipt: &NodesUpdated, _landed: Landed) -> String {
        let rows = receipt.marks().map(|marks| marks.rows()).unwrap_or_default();
        let rows: Vec<String> = rows
            .iter()
            .map(|row| match row {
                MarkAnswer::Marked {
                    step,
                    prerequisites_met,
                    unchanged,
                    ..
                } => format!(
                    "{} met={prerequisites_met} unchanged={unchanged}",
                    step.as_str()
                ),
                MarkAnswer::Refused { step, .. } => format!("{} refused", step.as_str()),
            })
            .collect();
        rows.join("; ")
    }
}

// Admits Ann's intents before the first call or every call, as her other writes land between read and lock.
pub struct Racing<'e, 'c> {
    calls: EngineCalls<'e, 'c>,
    race: Vec<Json>,
    every_call: bool,
    raced: AtomicBool,
    called: Arc<AtomicUsize>,
}

impl<'e, 'c> Racing<'e, 'c> {
    pub fn new(calls: EngineCalls<'e, 'c>, race: Vec<Json>, every_call: bool) -> Self {
        Self {
            calls,
            race,
            every_call,
            raced: AtomicBool::new(false),
            called: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl PlannedCalls for Racing<'_, '_> {
    async fn call<C: PlannedCall + 'static>(
        &self,
        caller: &Caller,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<String, PlannedRefusal>, CallFailure> {
        self.called.fetch_add(1, Ordering::SeqCst);
        if self.every_call || !self.raced.swap(true, Ordering::SeqCst) {
            for intent in &self.race {
                admit_as(self.calls.engine(), "A", intent).await;
            }
        }

        self.calls.call(caller, request, call).await
    }
}

// Bob's mark sent as written, Ann's write of the tree it marks landing from another process inside his first build.
#[derive(Clone)]
struct MarkUnderAnnsWrite<'t> {
    mark: &'t Json,
    anns: &'t EngineBeside,
    anns_write: &'t Json,
    built: &'t AtomicUsize,
}

impl<T> IntentBuilder<T> for MarkUnderAnnsWrite<'_> {
    fn initial(&self) -> Initial<'_> {
        Initial::Intent(self.mark)
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        _locked: &mut L,
    ) -> Result<Built, RuleError> {
        if self.built.fetch_add(1, Ordering::SeqCst) == 0 {
            let ann = EngineAccount::new("A").unwrap();
            let write = InOrder::new(FixedIntent::new(self.anns_write));
            let written = self.anns.call(&ann, None, "write", &json("{}"), &write).await.unwrap();
            assert!(!written.is_refused(), "{written:?}");
        }
        Ok(Built::Initial)
    }
}

// The library's admits of a planned call whose second admit fails transient once, as a crash between them would.
struct CutAdmits<'c, C> {
    admits: PlannedAdmits<'c, C>,
}

enum CutAdmit<'c> {
    Admit(PlannedBuilder<'c>),
    Cut(PlannedBuilder<'c>),
}

impl<'c, T, C: PlannedCall> CallAdmits<T> for CutAdmits<'c, C> {
    type Builder = CutAdmit<'c>;

    fn note(&self) -> Option<&CallNote> {
        <PlannedAdmits<'c, C> as CallAdmits<T>>::note(&self.admits)
    }

    fn first(&self) -> CutAdmit<'c> {
        CutAdmit::Admit(<PlannedAdmits<'c, C> as CallAdmits<T>>::first(&self.admits))
    }

    fn next(&self, results: &[Json]) -> Option<CutAdmit<'c>> {
        let next = <PlannedAdmits<'c, C> as CallAdmits<T>>::next(&self.admits, results)?;
        Some(CutAdmit::Cut(next))
    }
}

impl<T> IntentBuilder<T> for CutAdmit<'_> {
    fn initial(&self) -> Initial<'_> {
        match self {
            Self::Admit(admit) | Self::Cut(admit) => {
                <PlannedBuilder<'_> as IntentBuilder<T>>::initial(admit)
            }
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        match self {
            Self::Admit(admit) => admit.build(server_now, locked).await,
            Self::Cut(_) => Err(RuleError::Store(StoreFault::Transient(
                TransientCause::Contended { contended: vec![] },
            ))),
        }
    }
}

// Cuts the first call between its admits; later calls run whole.
struct CutOnce<'e, 'c> {
    calls: EngineCalls<'e, 'c>,
    cut: AtomicBool,
}

impl PlannedCalls for CutOnce<'_, '_> {
    async fn call<C: PlannedCall + 'static>(
        &self,
        caller: &Caller,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<String, PlannedRefusal>, CallFailure> {
        if self.cut.swap(true, Ordering::SeqCst) {
            return self.calls.call(caller, request, call).await;
        }

        let account = EngineAccount::new(caller.account().as_str()).unwrap();
        let progress = CallProgress::new();
        let admits = CutAdmits {
            admits: PlannedAdmits::new(self.calls.codec(), &*call, &progress, caller.agent()),
        };
        let request = request.map(RequestId::as_str);
        let engine = self.calls.engine().engine();

        let called = engine.call(&account, request, call.tool(), call.args(), &admits).await;
        admits.admits.answer(called).map_err(CallFailure::from)
    }
}

// Lets every call land, then loses its answer as a connection dropped after its commit would.
struct CommitLost<'e, 'c> {
    calls: EngineCalls<'e, 'c>,
}

impl PlannedCalls for CommitLost<'_, '_> {
    async fn call<C: PlannedCall + 'static>(
        &self,
        caller: &Caller,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<String, PlannedRefusal>, CallFailure> {
        let _landed = self.calls.call(caller, request, call).await?;

        let lost = AdapterReport::new("postgres", "connection lost");
        let lost = StoreFault::Transient(TransientCause::Connection(lost));
        Err(CallFailure::Call(CallError::Transient(lost)))
    }
}

// Ann's tree t_…1 as one read finds it: seq, standing and dead steps, standing edges, her complete marks.
#[derive(Debug, PartialEq, Eq)]
struct Stood {
    seq: u64,
    standing: Vec<String>,
    dead: Vec<String>,
    edges: Vec<String>,
    complete: Vec<String>,
}

impl Stood {
    fn new(seq: u64, standing: &[&str], dead: &[&str], edges: &[&str]) -> Self {
        let owned = |texts: &[&str]| texts.iter().map(|text| (*text).to_owned()).collect();
        Self {
            seq,
            standing: owned(standing),
            dead: owned(dead),
            edges: owned(edges),
            complete: Vec::new(),
        }
    }

    fn with_complete(self, complete: &[&str]) -> Self {
        Self {
            complete: complete.iter().map(|text| (*text).to_owned()).collect(),
            ..self
        }
    }

    async fn read(stores: &InPostgres) -> Self {
        let binding = RoadmapBinding::new().unwrap();
        let store = Arc::new(PgStore::new(
            stores.relay().options().clone(),
            PgPoolOptions::new().max_connections(1),
            Arc::clone(binding.registry()),
        ));
        let reads = StoreReads::new(store, Arc::clone(binding.codec()));
        let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);
        let read = reads.read_tree(&ann, tree("t_0000000000000001"), Around::Tree).await.unwrap();

        let steps = read.roadmap().steps();
        let named = |present: bool| {
            let matching = steps.iter().filter(|step| step.present() == present);
            let mut ids: Vec<String> = matching.map(|step| step.id().as_str().to_owned()).collect();
            ids.sort();
            ids
        };

        let standing_edges = read.roadmap().edges().iter().filter(|edge| edge.present());
        let mut edges: Vec<String> = standing_edges
            .map(|edge| format!("{} -> {}", edge.from().as_str(), edge.to().as_str()))
            .collect();
        edges.sort();

        let marked = read.marked(MarkStatus::Complete);
        let mut complete: Vec<String> =
            marked.iter().map(|mark| mark.step().as_str().to_owned()).collect();
        complete.sort();

        Self {
            seq: read.seq().value(),
            standing: named(true),
            dead: named(false),
            edges,
            complete,
        }
    }
}

fn edit_tree<C: PlannedCalls>(stores: &InPostgres, calls: C) -> EditTree<PgStore, C> {
    let binding = RoadmapBinding::new().unwrap();
    let store = Arc::new(PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(2),
        Arc::clone(binding.registry()),
    ));
    EditTree::new(store, calls, Arc::clone(binding.codec()))
}

fn ann() -> Caller {
    Caller::new(
        AccountId::new("A"),
        &[Grant::Read, Grant::Write, Grant::Delete],
    )
}

fn step(id: &str) -> StepId {
    StepId::new(id).unwrap()
}

fn edge(from: &str, to: &str) -> EdgeKey {
    EdgeKey::new(step(from), step(to))
}

// An olive step of the id and label given, unlocked by the prerequisites given.
fn create(id: &str, label: &str, prerequisites: &[&str]) -> CreateNode {
    let node = NewNode::new(StepLabel::new(label).unwrap())
        .with_id(step(id))
        .with_hue(HueChoice::new(Some(Hue::Olive), None))
        .with_prerequisites(prerequisites.iter().map(|id| step(id)).collect());
    CreateNode::new(tree("t_0000000000000001"), node)
}

fn change(add: &[(&str, &str)], remove: &[(&str, &str)]) -> ChangeEdges {
    let add = add.iter().map(|(from, to)| edge(from, to)).collect();
    let remove = remove.iter().map(|(from, to)| edge(from, to)).collect();
    ChangeEdges::new(
        tree("t_0000000000000001"),
        EdgeChanges::new(add, remove).unwrap(),
    )
}

fn delete(steps: &[&str], prune: bool) -> DeleteNode {
    let steps = steps.iter().map(|id| step(id)).collect();
    DeleteNode::new(
        tree("t_0000000000000001"),
        Deletion::new(steps, BTreeSet::new(), prune).unwrap(),
    )
}

fn rename(id: &str, label: &str) -> UpdateNodes {
    let edit = NodeEdit::new(step(id)).with_label(StepLabel::new(label).unwrap());
    UpdateNodes::new(
        tree("t_0000000000000001"),
        NodeEdits::new(vec![edit]).unwrap(),
    )
}

// Olive steps grafted by id with the prerequisites given, and Ann's completion on the steps marked.
fn import(nodes: &[(&str, &[&str])], marked: &[&str]) -> ImportSubgraph {
    let nodes = nodes
        .iter()
        .map(|(id, prerequisites)| {
            GraftNode::new(step(id))
                .with_hue(HueChoice::new(Some(Hue::Olive), None))
                .with_prerequisites(prerequisites.iter().map(|id| step(id)).collect())
        })
        .collect();
    let marks = marked
        .iter()
        .map(|id| MarkRequest::new(step(id), MarkStatus::Complete, false).unwrap())
        .collect();
    let graft = Graft::new(
        nodes,
        vec![],
        marks,
        vec![],
        BTreeSet::new(),
        PrerequisiteMode::Merge,
    )
    .unwrap();
    ImportSubgraph::new(tree("t_0000000000000001"), graft)
}

fn mark(id: &str) -> UpdateNodes {
    let edit = NodeEdit::new(step(id)).with_mark(MarkStatus::Complete, false).unwrap();
    UpdateNodes::new(
        tree("t_0000000000000001"),
        NodeEdits::new(vec![edit]).unwrap(),
    )
}

fn point(id: &str, opens: &str) -> UpdateNodes {
    let edit = NodeEdit::new(step(id)).with_opens(Opens::Tree(tree(opens)));
    UpdateNodes::new(
        tree("t_0000000000000001"),
        NodeEdits::new(vec![edit]).unwrap(),
    )
}

fn create_opening(id: &str, opens: &str) -> CreateNode {
    let node = NewNode::new(StepLabel::new("New task").unwrap())
        .with_id(step(id))
        .with_hue(HueChoice::new(Some(Hue::Olive), None))
        .with_opens(Opens::Tree(tree(opens)));
    CreateNode::new(tree("t_0000000000000001"), node)
}

// Ann's tree killed, with every subtree under it, as her own phone or another tool would.
fn kill(tree: &str) -> Json {
    json(&format!(
        r#"{{"scope": "self/roadmap", "d": [{{"t": "tree", "id": "{tree}",
            "life": ["dead", null], "born": "1000:0:r_aaaaaaaaaaaa"}}]}}"#
    ))
}

// Ann's t_…1 as she reads it: each standing step with the tree its alive pointer opens, if any.
async fn standing_pointers(stores: &InPostgres) -> Vec<String> {
    let binding = RoadmapBinding::new().unwrap();
    let store = Arc::new(PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(1),
        Arc::clone(binding.registry()),
    ));
    let reads = StoreReads::new(store, Arc::clone(binding.codec()));
    let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);
    let read = reads.read_tree(&ann, tree("t_0000000000000001"), Around::Tree).await.unwrap();

    let roadmap = read.roadmap();
    let standing = roadmap.steps().iter().filter(|step| step.present());
    let mut rows: Vec<String> = standing
        .map(|step| {
            let opens = roadmap.pointer(step.id()).filter(|pointer| pointer.present());
            match opens {
                Some(pointer) => format!("{} -> {}", step.id().as_str(), pointer.opens().text()),
                None => step.id().as_str().to_owned(),
            }
        })
        .collect();
    rows.sort();
    rows
}

async fn standing_trees(stores: &InPostgres) -> BTreeSet<String> {
    let binding = RoadmapBinding::new().unwrap();
    let store = Arc::new(PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(1),
        Arc::clone(binding.registry()),
    ));
    let reads = StoreReads::new(store, Arc::clone(binding.codec()));
    let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);

    let mut standing = BTreeSet::new();
    for id in [
        "t_0000000000000001",
        "t_0000000000000002",
        "t_0000000000000003",
    ] {
        if reads.read_tree(&ann, tree(id), Around::Tree).await.is_ok() {
            standing.insert(id.to_owned());
        }
    }
    standing
}

// The steps a caller holds complete on t_…1 by his own marks.
async fn completed_by(stores: &InPostgres, account: &str) -> Vec<String> {
    let binding = RoadmapBinding::new().unwrap();
    let store = Arc::new(PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(1),
        Arc::clone(binding.registry()),
    ));
    let reads = StoreReads::new(store, Arc::clone(binding.codec()));
    let reader = Caller::new(AccountId::new(account), &[Grant::Read]);
    let read = reads.read_tree(&reader, tree("t_0000000000000001"), Around::Tree).await.unwrap();

    let marked = read.marked(MarkStatus::Complete);
    let mut complete: Vec<String> =
        marked.iter().map(|mark| mark.step().as_str().to_owned()).collect();
    complete.sort();
    complete
}

fn sent(args: &str) -> Sending {
    Sending::new(args.to_owned())
}

// What an edit answered, or its failure as its words name it.
fn answered(edited: Result<String, EditFailure>) -> String {
    match edited {
        Ok(reply) => reply,
        Err(failure) => format!("failed: {failure}"),
    }
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn each_tool_lands_its_edit_at_the_next_seq_and_a_dry_run_writes_nothing() {
    with_postgres("edits_land", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(stores, EngineCalls::new(&engine));

        let dry_run = edits
            .run(
                &ann(),
                &sent("dry run").with_dry_run(true),
                &change(&[("b", "c")], &[]),
                &LandedAt,
            )
            .await;
        let created = edits
            .run(
                &ann(),
                &sent("create"),
                &create("n", "New task", &["a"]),
                &LandedAt,
            )
            .await;
        let changed = edits
            .run(
                &ann(),
                &sent("change"),
                &change(&[("b", "n")], &[("a", "b")]),
                &LandedAt,
            )
            .await;
        let renamed = edits
            .run(
                &ann(),
                &sent("update"),
                &rename("n", "Renamed task"),
                &LandedAt,
            )
            .await;
        let imported = edits
            .run(
                &ann(),
                &sent("import"),
                &import(&[("m", &["n"])], &["a"]),
                &LandedAt,
            )
            .await;
        let before_the_delete = Stood::read(stores).await;

        let deleted = edits.run(&ann(), &sent("delete"), &delete(&["n"], true), &LandedAt).await;
        let after_the_delete = Stood::read(stores).await;

        assert_eq!(
            [dry_run, created, changed, renamed, imported, deleted].map(answered),
            [
                "dry run at 1",
                "written at 2",
                "written at 3",
                "written at 4",
                "written at 5",
                "written at 6"
            ]
        );
        assert_eq!(
            before_the_delete,
            Stood::new(
                5,
                &["a", "b", "c", "m", "n"],
                &["e"],
                &["a -> n", "b -> n", "n -> m"]
            )
            .with_complete(&["a"])
        );
        assert_eq!(
            after_the_delete,
            Stood::new(6, &["a", "b", "c", "m"], &["e", "n"], &[]).with_complete(&["a"])
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_resend_under_its_request_writes_once_and_answers_the_reply_the_first_send_stored() {
    with_postgres("edits_resend", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(stores, EngineCalls::new(&engine));
        let request = Some(RequestId::new("req-1").unwrap());
        let sending = sent("create n").with_request(request.clone());

        let first = edits.run(&ann(), &sending, &create("n", "New task", &[]), &LandedAt).await;
        let rename = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"title": ["Renamed reading", null]}}]}"#;
        admit_as(&engine, "A", &json(rename)).await;
        let again = edits.run(&ann(), &sending, &create("n", "New task", &[]), &LandedAt).await;
        let other = edits
            .run(
                &ann(),
                &sent("create m").with_request(request),
                &create("m", "Other task", &[]),
                &LandedAt,
            )
            .await;
        let stood = Stood::read(stores).await;

        assert_eq!(
            [first, again, other].map(answered),
            [
                "written at 2",
                "written at 2",
                "failed: the request id was sent before with other arguments: send this call under a new one"
            ]
        );
        assert_eq!(
            stood,
            Stood::new(3, &["a", "b", "c", "n"], &["e"], &["a -> b"])
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_resend_answers_its_stored_reply_once_its_tree_is_deleted_and_a_new_call_answers_as_gone()
{
    with_postgres("edits_resend_gone", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(stores, EngineCalls::new(&engine));
        let request = |id: &str| Some(RequestId::new(id).unwrap());
        let creating = sent("create n").with_request(request("req-create"));
        let deleting = sent("delete").with_request(request("req-delete"));
        let step = create("n", "New task", &[]);
        let deletion = DeleteTree::new(tree("t_0000000000000001"));

        let created = edits.run(&ann(), &creating, &step, &LandedAt).await;
        let deleted = edits.run(&ann(), &deleting, &deletion, &LandedAt).await;

        let created_again = edits.run(&ann(), &creating, &step, &LandedAt).await;
        let deleted_again = edits.run(&ann(), &deleting, &deletion, &LandedAt).await;
        let under_the_deletes_request =
            sent("create n").with_request(request("req-delete"));
        let conflicting = edits.run(&ann(), &under_the_deletes_request, &step, &LandedAt).await;

        let sent_anew = sent("delete").with_request(request("req-new"));
        let new = edits.run(&ann(), &sent_anew, &deletion, &LandedAt).await;
        let new_again = edits.run(&ann(), &sent_anew, &deletion, &LandedAt).await;

        assert_eq!(
            [created, deleted].map(answered),
            ["written at 2", "written at 2"]
        );
        assert_eq!(
            [created_again, deleted_again, conflicting].map(answered),
            [
                "written at 2",
                "written at 2",
                "failed: the request id was sent before with other arguments: send this call under a new one"
            ]
        );
        assert_eq!(
            [new, new_again].map(answered),
            [
                "failed: no tree t_0000000000000001 the caller may read",
                "failed: no tree t_0000000000000001 the caller may read"
            ]
        );
    })
    .await;
}

// Ann closes her tree under Bob's mark, then her phone kills it under her own edit: the engine keeps each refusal.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_edit_whose_tree_is_gone_by_its_call_answers_so_each_time_it_is_sent() {
    with_postgres("edits_gone_by_call", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let request = |id: &str| Some(RequestId::new(id).unwrap());

        let close = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"visibility": ["private", null]}}]}"#;
        let closing = Racing::new(EngineCalls::new(&engine), vec![json(close)], false);
        let edits = edit_tree(stores, closing);
        let bob = Caller::new(AccountId::new("B"), &[Grant::Read, Grant::Write]);
        let marking = sent("bob marks b").with_request(request("req-mark"));
        let marked = edits.run(&bob, &marking, &mark("b"), &LandedAt).await;
        let marked_again = edits.run(&bob, &marking, &mark("b"), &LandedAt).await;

        let death = kill("t_0000000000000001");
        let killing = Racing::new(EngineCalls::new(&engine), vec![death], false);
        let edits = edit_tree(stores, killing);
        let creating = sent("create n").with_request(request("req-create"));
        let node = create("n", "New task", &[]);
        let created = edits.run(&ann(), &creating, &node, &LandedAt).await;
        let created_again = edits.run(&ann(), &creating, &node, &LandedAt).await;

        let other = sent("create m").with_request(request("req-create"));
        let conflicting = edits.run(&ann(), &other, &node, &LandedAt).await;

        assert_eq!(
            [marked, marked_again, created, created_again].map(answered),
            ["failed: no tree t_0000000000000001 the caller may read"; 4]
        );
        assert_eq!(
            answered(conflicting),
            "failed: the request id was sent before with other arguments: send this call under a new one"
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_edit_without_its_grant_or_of_another_s_tree_is_refused_before_anything_is_written() {
    with_postgres("edits_refused", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(stores, EngineCalls::new(&engine));
        let reader = Caller::new(AccountId::new("A"), &[Grant::Read]);
        let writer = Caller::new(AccountId::new("A"), &[Grant::Read, Grant::Write]);
        let bob = Caller::new(
            AccountId::new("B"),
            &[Grant::Read, Grant::Write, Grant::Delete],
        );

        let unwritten = edits
            .run(
                &reader,
                &sent("create"),
                &create("n", "New task", &[]),
                &LandedAt,
            )
            .await;
        let undeleted =
            edits.run(&writer, &sent("delete"), &delete(&["a"], false), &LandedAt).await;
        let not_bobs = edits
            .run(
                &bob,
                &sent("create"),
                &create("n", "New task", &[]),
                &LandedAt,
            )
            .await;
        let stood = Stood::read(stores).await;

        assert_eq!(
            [unwritten, undeleted, not_bobs].map(answered),
            [
                "failed: the connection holds no write grant",
                "failed: the connection holds no delete grant",
                "failed: t_0000000000000001 belongs to A, and B writes only its own trees"
            ]
        );
        assert_eq!(stood, Stood::new(1, &["a", "b", "c"], &["e"], &["a -> b"]));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn no_writer_writes_into_a_dead_step_and_a_create_at_its_id_brings_it_back_whole() {
    with_postgres("edits_dead_steps", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(stores, EngineCalls::new(&engine));

        let linked = edits
            .run(
                &ann(),
                &sent("change"),
                &change(&[("a", "e")], &[]),
                &LandedAt,
            )
            .await;
        let deleted = edits.run(&ann(), &sent("delete"), &delete(&["e"], true), &LandedAt).await;
        let renamed = edits
            .run(
                &ann(),
                &sent("update"),
                &rename("e", "Renamed task"),
                &LandedAt,
            )
            .await;
        let untouched = Stood::read(stores).await;

        let imported = edits
            .run(
                &ann(),
                &sent("import"),
                &import(&[("n", &["e"])], &["e", "a"]),
                &LandedAt,
            )
            .await;
        let grafted = Stood::read(stores).await;

        let revived = edits
            .run(
                &ann(),
                &sent("create"),
                &create("e", "Revived task", &[]),
                &LandedAt,
            )
            .await;
        let stood = Stood::read(stores).await;

        assert_eq!(
            [linked, deleted, renamed, imported, revived].map(answered),
            [
                "failed: t_0000000000000001 holds no present step [\"e\"]",
                "failed: t_0000000000000001 holds no present step [\"e\"]",
                "failed: t_0000000000000001 holds no present step [\"e\"]",
                "written at 2",
                "written at 3"
            ]
        );
        assert_eq!(
            untouched,
            Stood::new(1, &["a", "b", "c"], &["e"], &["a -> b"])
        );
        assert_eq!(
            grafted,
            Stood::new(2, &["a", "b", "c", "n"], &["e"], &["a -> b", "e -> n"])
                .with_complete(&["a"])
        );
        assert_eq!(
            stood,
            Stood::new(3, &["a", "b", "c", "e", "n"], &[], &["a -> b", "e -> n"])
                .with_complete(&["a"])
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn writers_racing_on_one_tree_each_land_on_what_stands_at_their_lock_or_are_refused_by_the_seq_they_expected()
 {
    with_postgres("edits_race", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let rename = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"title": ["Renamed reading", null]}}]}"#;
        let raced = edit_tree(
            stores,
            Racing::new(EngineCalls::new(&engine), vec![json(rename)], false),
        );
        let edits = edit_tree(stores, EngineCalls::new(&engine));

        let after_a_race = raced
            .run(
                &ann(),
                &sent("create"),
                &create("n", "New task", &["a"]),
                &LandedAt,
            )
            .await;
        let expecting = sent("change").with_expected_seq(Some(TreeSeq::new(2)));
        let outdated = edits.run(&ann(), &expecting, &change(&[("b", "n")], &[]), &LandedAt).await;

        let caller = ann();
        let big_task = create("m", "Big task", &[]);
        let small_task = create("o", "Small task", &[]);
        let big_sent = sent("create m");
        let small_sent = sent("create o");

        let side_by_side = tokio::join!(
            edits.run(&caller, &big_sent, &big_task, &LandedAt),
            edits.run(&caller, &small_sent, &small_task, &LandedAt),
        );
        let mut landed = [side_by_side.0, side_by_side.1].map(answered);
        landed.sort();

        let stood = Stood::read(stores).await;

        assert_eq!(
            [after_a_race, outdated].map(answered),
            [
                "written at 3",
                "failed: the edit expected seq 2 and the tree stands at 3"
            ]
        );
        assert_eq!(landed, ["written at 4", "written at 5"]);
        assert_eq!(
            stood,
            Stood::new(
                5,
                &["a", "b", "c", "m", "n", "o"],
                &["e"],
                &["a -> b", "a -> n"]
            )
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_mark_alone_writes_its_callers_own_overlay_and_moves_no_tree_for_the_owner_and_a_reader()
{
    with_postgres("edits_marks", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(stores, EngineCalls::new(&engine));
        let bob = Caller::new(AccountId::new("B"), &[Grant::Read, Grant::Write]);

        let anns = edits.run(&ann(), &sent("ann marks a"), &mark("a"), &LandedAt).await;
        let bobs = edits.run(&bob, &sent("bob marks b"), &mark("b"), &LandedAt).await;
        let bobs_again = edits.run(&bob, &sent("bob marks b again"), &mark("b"), &LandedAt).await;

        assert_eq!(
            [anns, bobs, bobs_again].map(answered),
            ["written at 1", "written at 1", "written at 1"]
        );
        assert_eq!(completed_by(stores, "A").await, ["a"]);
        assert_eq!(completed_by(stores, "B").await, ["b"]);
        assert_eq!(
            Stood::read(stores).await,
            Stood::new(1, &["a", "b", "c"], &["e"], &["a -> b"]).with_complete(&["a"])
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_refused_plan_sent_under_a_fresh_request_stores_nothing_and_leaves_its_request_free() {
    with_postgres(
        "edits_refused_request",
        async |stores, _tables, _options| {
            let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
            let edits = edit_tree(stores, EngineCalls::new(&engine));
            let request = Some(RequestId::new("req-refused").unwrap());

            let refused = edits
                .run(
                    &ann(),
                    &sent("change").with_request(request.clone()),
                    &change(&[("a", "e")], &[]),
                    &LandedAt,
                )
                .await;
            let refused_again = edits
                .run(
                    &ann(),
                    &sent("change").with_request(request.clone()),
                    &change(&[("a", "e")], &[]),
                    &LandedAt,
                )
                .await;
            let landed = edits
                .run(
                    &ann(),
                    &sent("create m").with_request(request),
                    &create("m", "Other task", &[]),
                    &LandedAt,
                )
                .await;

            assert_eq!(
                [refused, refused_again, landed].map(answered),
                [
                    "failed: t_0000000000000001 holds no present step [\"e\"]",
                    "failed: t_0000000000000001 holds no present step [\"e\"]",
                    "written at 2"
                ]
            );
        },
    )
    .await;
}

// t_…2 dies between plan and call: the call declines on it, and the plan made again refuses the pointer.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_pointer_planned_to_a_tree_that_dies_before_the_call_never_lands_on_a_standing_step() {
    with_postgres("review_opens_race", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let raced = edit_tree(
            stores,
            Racing::new(
                EngineCalls::new(&engine),
                vec![kill("t_0000000000000002")],
                false,
            ),
        );

        let pointed = raced
            .run(
                &ann(),
                &sent("point a"),
                &point("a", "t_0000000000000002"),
                &LandedAt,
            )
            .await;
        let trees = standing_trees(stores).await;
        let steps = standing_pointers(stores).await;

        assert_eq!(
            answered(pointed),
            "failed: t_0000000000000002 is no standing tree of the caller's"
        );
        assert_eq!(trees, BTreeSet::from(["t_0000000000000001".to_owned()]));
        assert_eq!(steps, ["a", "b", "c"]);
    })
    .await;
}

// The C++ door judges a reader's mark on the reader's own marks (adapters/mcp/README.md, "Every other reader").
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_readers_marks_are_judged_on_his_own_marks_not_the_owners() {
    with_postgres("review_reader_marks", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(stores, EngineCalls::new(&engine));
        let bob = Caller::new(AccountId::new("B"), &[Grant::Read, Grant::Write]);

        let anns = edits.run(&ann(), &sent("ann marks a"), &mark("a"), &MarkRows).await;
        let bobs_b = edits.run(&bob, &sent("bob marks b"), &mark("b"), &MarkRows).await;
        let bobs_a = edits.run(&bob, &sent("bob marks a"), &mark("a"), &MarkRows).await;

        assert_eq!(
            [anns, bobs_b, bobs_a].map(answered),
            [
                "a met=true unchanged=false",
                "b met=false unchanged=false",
                "a met=true unchanged=false",
            ]
        );
    })
    .await;
}

// Ann drops a→b between Bob's read and lock: his mark declines on her tree's head and is planned again.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_readers_mark_planned_before_the_owner_moved_the_tree_is_planned_again_on_what_stands() {
    with_postgres("edits_reader_race", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let unlink = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "edge", "id": ["a", "b"],
            "life": ["dead", null]}]}"#;
        let racing = Racing::new(EngineCalls::new(&engine), vec![json(unlink)], false);
        let called = Arc::clone(&racing.called);
        let edits = edit_tree(stores, racing);
        let bob = Caller::new(AccountId::new("B"), &[Grant::Read, Grant::Write]);

        let marked = edits.run(&bob, &sent("bob marks b"), &mark("b"), &MarkRows).await;
        let bobs = completed_by(stores, "B").await;

        assert_eq!(answered(marked), "b met=true unchanged=false");
        assert_eq!(called.load(Ordering::SeqCst), 2);
        assert_eq!(bobs, ["b"]);
    })
    .await;
}

// Ann renames her tree under Bob's mark: his seat reads only who owns it, so nothing he read moved, and it lands once.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_readers_mark_lands_once_while_the_owner_writes_the_tree_under_it() {
    with_postgres("edits_reader_seat", async |stores, _tables, options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let anns = engine_beside(options).await;

        let bob = EngineAccount::new("B").unwrap();
        let args = json("{}");
        let mark = json(
            r#"{"scope": "self/overlay/t_0000000000000001", "d": [{"t": "progress", "id": "a",
                "f": {"mark": [{"status": "complete", "outOfOrder": false}, null]}}]}"#,
        );
        let anns_write = json(
            r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
                "f": {"title": ["Renamed plan", null]}}]}"#,
        );
        let built = AtomicUsize::new(0);

        let marking = MarkUnderAnnsWrite {
            mark: &mark,
            anns: &anns,
            anns_write: &anns_write,
            built: &built,
        };
        let marked = engine.engine().call(&bob, None, "mark", &args, &InOrder::new(marking)).await;
        let marked = Canonical::new(&marked.unwrap().to_json()).as_str().to_string();
        let bobs = completed_by(stores, "B").await;

        assert_eq!(marked, r#"{"s":"ok","seq":1}"#);
        assert_eq!(built.load(Ordering::SeqCst), 1);
        assert_eq!(bobs, ["a"]);
    })
    .await;
}

// Ann plants a tree between a rename's read and its lock: it writes only the tree, yet declines on her account.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_edit_planned_before_its_callers_account_moved_is_planned_again_though_it_writes_only_the_tree()
 {
    with_postgres("edits_account_race", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let plant = r#"{"scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000009", "born": null,
            "life": ["alive", null]}]}"#;
        let racing = Racing::new(EngineCalls::new(&engine), vec![json(plant)], false);
        let called = Arc::clone(&racing.called);
        let edits = edit_tree(stores, racing);

        let renamed = edits.run(&ann(), &sent("rename a"), &rename("a", "Renamed task"), &LandedAt).await;

        assert_eq!(answered(renamed), "written at 2");
        assert_eq!(called.load(Ordering::SeqCst), 2);
    })
    .await;
}

// Cut between admits: Finish, then running inside the lease, then past it the kept overlay lands once.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_call_cut_between_its_admits_is_finished_by_its_resend_past_the_lease() {
    with_postgres("review_cut_resume", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(
            stores,
            CutOnce {
                calls: EngineCalls::new(&engine),
                cut: AtomicBool::new(false),
            },
        );
        let sending = sent("create n").with_request(Some(RequestId::new("req-cut").unwrap()));
        let node = create_opening("n", "t_0000000000000003");

        let cut = edits.run(&ann(), &sending, &node, &LandedAt).await;
        let after_the_cut = standing_pointers(stores).await;

        let early = edits.run(&ann(), &sending, &node, &LandedAt).await;
        engine.wall().set(EpochMs::new(10_000 + 60_001).unwrap());
        let resent = edits.run(&ann(), &sending, &node, &LandedAt).await;
        let after_the_resend = standing_pointers(stores).await;

        assert_eq!(
            [cut, early, resent].map(answered),
            [
                "failed: the engine was busy and the edit may have written the edit's tree, and perhaps the \
                 caller's marks or pointers; its request finishes it",
                "failed: another send of the edit's request is still running, and may have written",
                "written at 2",
            ]
        );
        assert_eq!(after_the_cut, ["a", "b", "c", "n"]);
        assert_eq!(after_the_resend, ["a", "b", "c", "n -> t_0000000000000003"]);
    })
    .await;
}

// The same cut, the opened tree dying before the resend: no pointer to it lands, and each later resend says so.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_resend_never_lands_a_kept_pointer_to_a_tree_that_died_since_and_its_replay_answers_the_same()
 {
    with_postgres("review_cut_stale", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(
            stores,
            CutOnce {
                calls: EngineCalls::new(&engine),
                cut: AtomicBool::new(false),
            },
        );
        let sending = sent("create n").with_request(Some(RequestId::new("req-stale").unwrap()));
        let node = create_opening("n", "t_0000000000000002");

        let cut = edits.run(&ann(), &sending, &node, &LandedAt).await;
        admit_as(&engine, "A", &kill("t_0000000000000002")).await;
        engine.wall().set(EpochMs::new(10_000 + 60_001).unwrap());

        let resent = edits.run(&ann(), &sending, &node, &LandedAt).await;
        let replayed = edits.run(&ann(), &sending, &node, &LandedAt).await;
        let steps = standing_pointers(stores).await;

        assert_eq!(
            [cut, resent, replayed].map(answered),
            [
                "failed: the engine was busy and the edit may have written the edit's tree, and perhaps the \
                 caller's marks or pointers; its request finishes it",
                "failed: the edit wrote its tree, and t_0000000000000002 its pointers open was gone before they were \
                 written",
                "failed: the edit wrote its tree, and t_0000000000000002 its pointers open was gone before they were \
                 written",
            ]
        );
        assert_eq!(steps, ["a", "b", "c", "n"]);
    })
    .await;
}

// The same cut, Ann's own marks moving before the resend: her kept pointer is refused, the tree written alone.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_kept_admit_refuses_its_own_scope_moved_since_the_plan_read_it_and_its_replay_says_the_tree_may_stand()
 {
    with_postgres("edits_kept_moved", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(
            stores,
            CutOnce {
                calls: EngineCalls::new(&engine),
                cut: AtomicBool::new(false),
            },
        );
        let marks = edit_tree(stores, EngineCalls::new(&engine));
        let sending = sent("create n").with_request(Some(RequestId::new("req-moved").unwrap()));
        let node = create_opening("n", "t_0000000000000003");

        let cut = edits.run(&ann(), &sending, &node, &LandedAt).await;
        let marked = marks.run(&ann(), &sent("ann marks a"), &mark("a"), &LandedAt).await;
        engine.wall().set(EpochMs::new(10_000 + 60_001).unwrap());

        let resent = edits.run(&ann(), &sending, &node, &LandedAt).await;
        let replayed = edits.run(&ann(), &sending, &node, &LandedAt).await;
        let steps = standing_pointers(stores).await;

        assert_eq!(
            [cut, marked, resent, replayed].map(answered),
            [
                "failed: the engine was busy and the edit may have written the edit's tree, and perhaps the \
                 caller's marks or pointers; its request finishes it",
                "written at 2",
                "failed: the engine wrote the edit's tree, then refused the caller's marks or pointers: stale",
                "failed: an earlier send of the edit's request was refused (stale), and may have written the edit's \
                 tree",
            ]
        );
        assert_eq!(steps, ["a", "b", "c", "n"]);
        assert_eq!(completed_by(stores, "A").await, ["a"]);
    })
    .await;
}

// Ann's rename lands whole and its answer is lost on the way back: the edit says it may have been written.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_edit_whose_one_admit_landed_before_its_answer_was_lost_says_it_may_have_been_written() {
    with_postgres("edits_commit_lost", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let edits = edit_tree(
            stores,
            CommitLost {
                calls: EngineCalls::new(&engine),
            },
        );

        let renamed = edits
            .run(
                &ann(),
                &sent("rename a"),
                &rename("a", "Renamed task"),
                &LandedAt,
            )
            .await;
        let stood = Stood::read(stores).await;

        assert_eq!(
            answered(renamed),
            "failed: the engine failed as it wrote the edit, which may have been written whole"
        );
        assert_eq!(stood, Stood::new(2, &["a", "b", "c"], &["e"], &["a -> b"]));
    })
    .await;
}

// A tree that moves under each of the action's attempts answers busy after the third, nothing written by the edit.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_tree_moving_under_every_attempt_answers_busy_after_the_third() {
    with_postgres("review_retry_bound", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let rename = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"title": ["Renamed reading", null]}}]}"#;
        let racing = Racing::new(EngineCalls::new(&engine), vec![json(rename)], true);
        let called = Arc::clone(&racing.called);
        let edits = edit_tree(stores, racing);

        let created = edits
            .run(
                &ann(),
                &sent("create"),
                &create_opening("n", "t_0000000000000003"),
                &LandedAt,
            )
            .await;
        let steps = standing_pointers(stores).await;

        assert_eq!(
            answered(created),
            "failed: the engine was busy, and this send wrote nothing"
        );
        assert_eq!(steps, ["a", "b", "c"]);
        assert_eq!(called.load(Ordering::SeqCst), 3);
    })
    .await;
}
