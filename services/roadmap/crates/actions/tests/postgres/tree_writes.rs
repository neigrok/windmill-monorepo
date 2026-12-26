use std::collections::BTreeSet;
use std::iter;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use actions::add_kind::AddKind;
use actions::calls::{PlannedCalls, ServerCalls};
use actions::create_subtree::{CreateSubtree, SubtreeAnswer};
use actions::create_tree::CreateTree;
use actions::delete_tree::DeleteTree;
use actions::edit_account::EditAccount;
use actions::edit_tree::EditTree;
use actions::edits::{AccountReplies, Landed, Replies, Sending};
use actions::errors::{CallFailure, EditFailure, EditPart, Resend};
use actions::reads::{Reads, StoreReads};
use actions::remove_kind::RemoveKind;
use actions::update_folders::UpdateFolders;
use actions::update_kind::UpdateKind;
use actions::update_tree::UpdateTree;
use binding::binding::RoadmapBinding;
use binding::calls::built::{BuiltAdmit, BuiltAdmits, BuiltCall, CallAnswer};
use binding::calls::planned::{
    CallProgress, PlannedAdmits, PlannedBuilder, PlannedCall, PlannedRefusal,
};
use binding::codec::RecordCodec;
use product_roadmap::folders::SentFolderName;
use product_roadmap::ids::{AccountId, Entropy, IdSeed, KindId, RequestId, StepId};
use product_roadmap::intent::MetaRegister;
use product_roadmap::plans::create_subtree::NewSubtree;
use product_roadmap::plans::create_tree::{NewTree, TreeCreated};
use product_roadmap::plans::delete_tree::RoadmapRemoval;
use product_roadmap::plans::planned::{BornLegend, Caller, Filing, Grant, SentKind};
use product_roadmap::plans::update_folders::{
    FolderAnswer, FolderDeletion, FolderRow, FolderRows, NewFolder,
};
use product_roadmap::plans::update_kind::KindEdit;
use product_roadmap::plans::update_tree::TreeEdit as TreeChange;
use product_roadmap::reads::head::Around;
use product_roadmap::records::{Hue, Life};
use product_roadmap::values::{GuideText, KindLabel, TreeTitle};
use sqlx::postgres::PgPoolOptions;
use sync_conformance::families::cut_store::{Cut, Cuts};
use sync_conformance::postgres::InPostgres;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId as EngineAccount;
use sync_core::json::Json;
use sync_postgres::store::PgStore;
use sync_server::errors::{AdapterReport, CallError, RuleError, StoreFault, TransientCause};
use sync_server::ports::call::{Built, CallAdmits, Initial, IntentBuilder};
use sync_server::ports::clock::Entropy as EntropySource;
use sync_server::ports::product::Locked;
use sync_server::ports::store::{ReadTransaction, Store};
use sync_server::threads::{CallCeiling, CallPlace};

use crate::edit_tree::Racing;
use crate::support::{
    Engine, EngineCalls, admit_as, anns_roadmap, engine, json, public_roadmaps, tree, with_postgres,
};

// Fills each draw with its own count, 1 first, so a test names the ids a call minted by the draw it took.
struct CountingEntropy {
    drawn: AtomicU8,
}

impl CountingEntropy {
    fn new() -> Self {
        Self {
            drawn: AtomicU8::new(0),
        }
    }

    fn drawn(&self) -> u8 {
        self.drawn.load(Ordering::SeqCst)
    }
}

impl EntropySource for CountingEntropy {
    fn fill(&self, bytes: &mut [u8]) {
        let draw = self.drawn.fetch_add(1, Ordering::SeqCst) + 1;
        bytes.fill(draw);
    }
}

// The seq a tree edit landed at, which is all a resend has to repeat.
struct LandedAt;

impl<R> Replies<R> for LandedAt {
    fn reply(&self, _receipt: &R, landed: Landed) -> String {
        match landed {
            Landed::DryRun(seq) => format!("dry run at {}", seq.value()),
            Landed::Written(seq) => format!("landed at {}", seq.value()),
        }
    }
}

// What a folders call made.
struct Made;

impl AccountReplies<Vec<FolderAnswer>> for Made {
    fn reply(&self, receipt: &Vec<FolderAnswer>) -> String {
        let rows: Vec<String> = receipt
            .iter()
            .map(|answer| match answer {
                FolderAnswer::Created(folder) => format!("created {}", folder.text()),
                FolderAnswer::Changed { folder, unchanged } => {
                    format!("changed {} unchanged {unchanged}", folder.text())
                }
                FolderAnswer::Filed { tree, unchanged } => {
                    format!("filed {} unchanged {unchanged}", tree.text())
                }
                FolderAnswer::Deleted { folders, removal } => {
                    let roadmaps: Vec<String> =
                        removal.roadmaps().iter().map(|tree| tree.text()).collect();
                    format!("deleted {} folders and {roadmaps:?}", folders.len())
                }
                FolderAnswer::Ungrouped { folders } => format!("ungrouped {}", folders.len()),
            })
            .collect();
        rows.join("; ")
    }
}

// The service's four edits over one store of the test database's own.
struct Edits<C> {
    tree: EditTree<PgStore, C>,
    account: EditAccount<PgStore, C>,
    root: CreateTree<PgStore, C>,
    subtree: CreateSubtree<PgStore, C>,
}

impl<C: PlannedCalls + ServerCalls> Edits<C> {
    fn new(stores: &InPostgres, calls: [C; 4], entropy: Arc<CountingEntropy>) -> Self {
        let binding = RoadmapBinding::new().unwrap();
        let codec = Arc::clone(binding.codec());
        let store = Arc::new(PgStore::new(
            stores.relay().options().clone(),
            PgPoolOptions::new().max_connections(2),
            Arc::clone(binding.registry()),
        ));
        let [tree_calls, account_calls, root_calls, subtree_calls] = calls;

        Self {
            tree: EditTree::new(Arc::clone(&store), tree_calls, Arc::clone(&codec)),
            account: EditAccount::new(
                Arc::clone(&store),
                account_calls,
                Arc::clone(&codec),
                Arc::clone(&entropy) as Arc<dyn EntropySource>,
            ),
            root: CreateTree::new(
                Arc::clone(&store),
                root_calls,
                Arc::clone(&codec),
                Arc::clone(&entropy) as Arc<dyn EntropySource>,
                Arc::new(CallCeiling::new(1)),
            ),
            subtree: CreateSubtree::new(
                store,
                subtree_calls,
                codec,
                entropy,
                Arc::new(CallCeiling::new(1)),
            ),
        }
    }
}

// What a removal counted: the subtrees and steps it took, and the steps elsewhere that opened it.
struct Counted;

impl Counted {
    fn removal(removal: &RoadmapRemoval) -> String {
        let openers: Vec<String> = removal
            .removed()
            .iter()
            .map(|(tree, steps)| {
                let steps: Vec<&str> = steps.iter().map(StepId::as_str).collect();
                format!("{} {}", tree.text(), steps.join(" "))
            })
            .collect();
        format!(
            "removed {} subtrees and {} steps, opened from [{}]",
            removal.subtrees(),
            removal.steps(),
            openers.join(", ")
        )
    }
}

impl Replies<RoadmapRemoval> for Counted {
    fn reply(&self, receipt: &RoadmapRemoval, _landed: Landed) -> String {
        Counted::removal(receipt)
    }
}

impl AccountReplies<Vec<FolderAnswer>> for Counted {
    fn reply(&self, receipt: &Vec<FolderAnswer>) -> String {
        let rows: Vec<String> = receipt
            .iter()
            .map(|answer| match answer {
                FolderAnswer::Deleted { folders, removal } => {
                    format!(
                        "deleted {} folders and {}",
                        folders.len(),
                        Counted::removal(removal)
                    )
                }
                FolderAnswer::Created(_)
                | FolderAnswer::Changed { .. }
                | FolderAnswer::Filed { .. }
                | FolderAnswer::Ungrouped { .. } => unreachable!("only a delete is counted"),
            })
            .collect();
        rows.join("; ")
    }
}

// A planned call's admits whose second admit fails transient, as a connection lost between two admits.
struct CutAdmits<'c, C> {
    admits: PlannedAdmits<'c, C>,
}

enum CutAdmit<'c> {
    Admit(PlannedBuilder<'c>),
    Cut(PlannedBuilder<'c>),
}

impl<'c, T, C: PlannedCall> CallAdmits<T> for CutAdmits<'c, C> {
    type Builder = CutAdmit<'c>;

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

    async fn build<L: Locked<T>>(&self, now: EpochMs, locked: &mut L) -> Result<Built, RuleError> {
        match self {
            Self::Admit(admit) => admit.build(now, locked).await,
            Self::Cut(_) => Err(RuleError::Store(StoreFault::Transient(
                TransientCause::Contended { contended: vec![] },
            ))),
        }
    }
}

// The engine's planned calls, the first of which is cut after its first admit.
struct CutOnce<'e, 'c> {
    calls: EngineCalls<'e, 'c>,
    cut: AtomicBool,
}

impl<'e, 'c> CutOnce<'e, 'c> {
    fn new(calls: EngineCalls<'e, 'c>) -> Self {
        Self {
            calls,
            cut: AtomicBool::new(false),
        }
    }
}

impl PlannedCalls for CutOnce<'_, '_> {
    async fn call<C: PlannedCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<String, PlannedRefusal>, CallFailure> {
        if self.cut.swap(true, Ordering::SeqCst) {
            return PlannedCalls::call(&self.calls, caller, request, call).await;
        }

        let account = EngineAccount::new(caller.as_str()).unwrap();
        let progress = CallProgress::new();
        let admits = CutAdmits {
            admits: PlannedAdmits::new(self.calls.codec(), &*call, &progress),
        };
        let request = request.map(RequestId::as_str);
        let engine = self.calls.engine().engine();
        let called = engine.call(&account, request, call.tool(), call.args(), &admits).await;
        admits.admits.answer(called).map_err(CallFailure::from)
    }
}

// A built call's admits whose first stage fails transient, its opening landed.
struct CutBuiltAdmits<'c, C: BuiltCall> {
    admits: BuiltAdmits<'c, C>,
}

enum CutBuiltAdmit<'c, C: BuiltCall> {
    Admit(BuiltAdmit<'c, C>),
    Cut(BuiltAdmit<'c, C>),
}

impl<'c, T, C: BuiltCall> CallAdmits<T> for CutBuiltAdmits<'c, C> {
    type Builder = CutBuiltAdmit<'c, C>;

    fn first(&self) -> CutBuiltAdmit<'c, C> {
        CutBuiltAdmit::Admit(<BuiltAdmits<'c, C> as CallAdmits<T>>::first(&self.admits))
    }

    fn next(&self, results: &[Json]) -> Option<CutBuiltAdmit<'c, C>> {
        let next = <BuiltAdmits<'c, C> as CallAdmits<T>>::next(&self.admits, results)?;
        Some(CutBuiltAdmit::Cut(next))
    }
}

impl<T, C: BuiltCall> IntentBuilder<T> for CutBuiltAdmit<'_, C> {
    fn initial(&self) -> Initial<'_> {
        match self {
            Self::Admit(admit) | Self::Cut(admit) => {
                <BuiltAdmit<'_, C> as IntentBuilder<T>>::initial(admit)
            }
        }
    }

    async fn build<L: Locked<T>>(&self, now: EpochMs, locked: &mut L) -> Result<Built, RuleError> {
        match self {
            Self::Admit(admit) => admit.build(now, locked).await,
            Self::Cut(_) => Err(RuleError::Store(StoreFault::Transient(
                TransientCause::Contended { contended: vec![] },
            ))),
        }
    }
}

// The engine's built calls, the first of which is cut after its opening.
struct CutBuiltOnce<'e, 'c> {
    calls: EngineCalls<'e, 'c>,
    cut: AtomicBool,
}

impl<'e, 'c> CutBuiltOnce<'e, 'c> {
    fn new(calls: EngineCalls<'e, 'c>) -> Self {
        Self {
            calls,
            cut: AtomicBool::new(false),
        }
    }
}

impl ServerCalls for CutBuiltOnce<'_, '_> {
    async fn call<C: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
        place: Arc<CallPlace>,
    ) -> Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure> {
        if self.cut.swap(true, Ordering::SeqCst) {
            return ServerCalls::call(&self.calls, caller, request, call, place).await;
        }

        let account = EngineAccount::new(caller.as_str()).unwrap();
        let admits = CutBuiltAdmits {
            admits: BuiltAdmits::new(self.calls.codec(), &*call),
        };
        let request = request.map(RequestId::as_str);
        let args = call.args();
        let engine = self.calls.engine().engine();
        let called = engine.call(&account, request, call.tool(), &args, &admits).await;
        let admitted = called.map_err(CallFailure::Call)?;
        Ok(admits.admits.answer(&admitted))
    }
}

// Calls whose connection is lost before the engine takes them: each fails transient, as the store answers then.
struct Unreached;

impl PlannedCalls for Unreached {
    async fn call<C: PlannedCall + 'static>(
        &self,
        _caller: &AccountId,
        _request: Option<&RequestId>,
        _call: Arc<C>,
    ) -> Result<CallAnswer<String, PlannedRefusal>, CallFailure> {
        let report =
            AdapterReport::new("cut", "a connection lost before the call's first statement");
        let lost = StoreFault::Transient(TransientCause::Connection(report));
        Err(CallFailure::Call(CallError::Transient(lost)))
    }
}

impl ServerCalls for Unreached {
    async fn call<C: BuiltCall + 'static>(
        &self,
        _caller: &AccountId,
        _request: Option<&RequestId>,
        _call: Arc<C>,
        _place: Arc<CallPlace>,
    ) -> Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure> {
        let report =
            AdapterReport::new("cut", "a connection lost before the call's first statement");
        let lost = StoreFault::Transient(TransientCause::Connection(report));
        Err(CallFailure::Call(CallError::Transient(lost)))
    }
}

// What an account's owner reads back of his roadmaps once the edits landed.
struct Readback {
    reads: StoreReads<PgStore>,
    owner: Caller,
}

impl Readback {
    fn new(stores: &InPostgres, owner: &str) -> Self {
        let binding = RoadmapBinding::new().unwrap();
        let store = Arc::new(PgStore::new(
            stores.relay().options().clone(),
            PgPoolOptions::new().max_connections(1),
            Arc::clone(binding.registry()),
        ));

        Self {
            reads: StoreReads::new(store, Arc::clone(binding.codec())),
            owner: Caller::new(AccountId::new(owner), &[Grant::Read]),
        }
    }

    // A tree's legend as its owner reads it: each living kind with its hue and label.
    async fn legend(&self, id: &str) -> Vec<String> {
        let read = self.reads.read_tree(&self.owner, tree(id), Around::Tree).await.unwrap();

        read.roadmap()
            .present_kinds()
            .into_iter()
            .map(|kind| {
                format!(
                    "{} {} {:?} {:?}",
                    kind.id().as_str(),
                    kind.hue().name(),
                    kind.label(),
                    kind.description()
                )
            })
            .collect()
    }

    // A tree's standing steps as its owner reads them, by id with their labels, then the seq it stands at.
    async fn steps(&self, id: &str) -> Vec<String> {
        let read = self.reads.read_tree(&self.owner, tree(id), Around::Tree).await.unwrap();

        let mut steps: Vec<String> = read
            .roadmap()
            .steps()
            .iter()
            .filter(|step| step.present())
            .map(|step| format!("{} {:?}", step.id().as_str(), step.label()))
            .collect();
        steps.sort();
        steps.push(format!("seq {}", read.seq().value()));
        steps
    }

    // The owner's top-level roadmaps as list_trees lists them: id, title and the folder each is filed in.
    async fn roadmaps(&self) -> Vec<String> {
        let summaries = self.reads.list_trees(&self.owner).await.unwrap();

        let mut listed: Vec<String> = summaries
            .summaries()
            .iter()
            .map(|summary| {
                let folder = summary.folder().map(|folder| folder.name().text());
                format!(
                    "{} {:?} in {folder:?}",
                    summary.tree().text(),
                    summary.title()
                )
            })
            .collect();
        listed.sort();
        listed
    }
}

fn ann(grants: &[Grant]) -> Caller {
    Caller::new(AccountId::new("A"), grants)
}

fn writer() -> Caller {
    ann(&[Grant::Read, Grant::Write])
}

fn owner() -> Caller {
    ann(&[Grant::Read, Grant::Write, Grant::Delete])
}

fn sent(args: &str) -> Sending {
    Sending::new(args.to_owned())
}

fn requested(args: &str, request: &str) -> Sending {
    sent(args).with_request(Some(RequestId::new(request).unwrap()))
}

fn kind(id: &str) -> KindId {
    KindId::new(id).unwrap()
}

fn add(id: &str, hue: Hue) -> AddKind {
    let label = KindLabel::new(&id.to_uppercase()).unwrap();
    AddKind::new(
        tree("t_0000000000000001"),
        SentKind::new(kind(id), hue).with_label(label),
    )
}

fn recolor(id: &str, hue: Hue) -> UpdateKind {
    let edit = KindEdit::new(kind(id), None, None, Some(hue)).unwrap();
    UpdateKind::new(tree("t_0000000000000001"), edit)
}

fn big_roadmap() -> NewTree {
    NewTree::new(
        TreeTitle::new("Big roadmap").unwrap(),
        BornLegend::genesis(),
    )
}

fn planting(step: &str) -> NewSubtree {
    NewSubtree::new(StepId::new(step).unwrap())
}

// A planting's answer as the tool words it: created or kept, the subtree, its depth and the holder's seq.
fn planted(answer: Result<SubtreeAnswer, EditFailure>) -> String {
    match answer {
        Ok(answer) => format!(
            "{} {} at depth {} under {} at {}",
            if answer.created() { "created" } else { "kept" },
            answer.subtree().text(),
            answer.placed().depth(),
            answer.placed().parent().tree().text(),
            answer.parent_seq().value()
        ),
        Err(failure) => format!("failed: {failure}"),
    }
}

// A founding's answer as the tool words it: the roadmap it made.
fn founded(created: Result<TreeCreated, EditFailure>) -> String {
    match created {
        Ok(created) => format!("made {}", created.tree().text()),
        Err(failure) => format!("failed: {failure}"),
    }
}

fn answered(edited: Result<String, EditFailure>) -> String {
    match edited {
        Ok(reply) => reply,
        Err(failure) => format!("failed: {failure}"),
    }
}

// The roadmap id a call minted from its draw, as the seed derives it.
fn minted(draw: u8) -> String {
    IdSeed::new(&AccountId::new("A"), None, Entropy::new([draw; 16])).tree().text()
}

// The roadmap id a request mints, whatever the draw.
fn requested_tree(request: &str) -> String {
    let request = RequestId::new(request).unwrap();
    IdSeed::new(&AccountId::new("A"), Some(&request), Entropy::new([0; 16])).tree().text()
}

// A step Ann's phone adds to a tree, as its sync pushes it.
fn phone_step(tree: &str, step: &str) -> Json {
    json(&format!(
        r#"{{"scope": "tree/{tree}", "d": [{{"t": "node", "id": "{step}", "born": null,
            "life": ["alive", null], "f": {{"label": ["Phone task", null], "ord": ["a9", null]}}}}]}}"#
    ))
}

// A pointer Ann's phone sets on her step, opening another of her roadmaps.
fn phone_pointer(tree: &str, step: &str, opens: &str) -> Json {
    json(&format!(
        r#"{{"scope": "self/overlay/{tree}", "d": [{{"t": "pointer", "id": "{step}",
            "life": ["alive", null], "f": {{"opens": ["{opens}", null]}}}}]}}"#
    ))
}

// Past the lease a cut send's request holds, so a resend takes it over.
fn past_the_lease(engine: &Engine<'_>) {
    engine.wall().set(EpochMs::new(10_000 + 60_001).unwrap());
}

// A store of the test database's own, as each action holds one.
fn pg_store(stores: &InPostgres) -> Arc<PgStore> {
    let binding = RoadmapBinding::new().unwrap();
    Arc::new(PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(2),
        Arc::clone(binding.registry()),
    ))
}

fn codec() -> Arc<RecordCodec> {
    Arc::clone(RoadmapBinding::new().unwrap().codec())
}

// Tree edits through calls that race the edit's own.
fn racing_edits<C: PlannedCalls>(stores: &InPostgres, calls: C) -> EditTree<PgStore, C> {
    EditTree::new(pg_store(stores), calls, codec())
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn each_tree_tool_lands_its_write_and_a_delete_of_what_is_gone_answers_as_gone() {
    with_postgres("tree_writes_land", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let calls = [
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
        ];
        let edits = Edits::new(stores, calls, Arc::new(CountingEntropy::new()));
        let readback = Readback::new(stores, "A");
        let writer = writer();
        let owner = owner();
        let home = tree("t_0000000000000001");

        let made = edits.root.run(&writer, &sent("create"), &big_roadmap()).await;
        let big = minted(1);
        assert_eq!(founded(made), format!("made {big}"));
        assert_eq!(
            readback.legend(&big).await,
            [
                "build terracotta \"Build\" \"Things you make\"",
                "learn olive \"Learn\" \"Things you figure out\"",
                "milestone gold \"Milestone\" \"Moments that matter\""
            ]
        );

        let learn = add("learn", Hue::Sky);
        let added = edits.tree.run(&writer, &sent("add"), &learn, &LandedAt).await;
        let gold = recolor("build", Hue::Gold);
        let recolored = edits.tree.run(&writer, &sent("recolor"), &gold, &LandedAt).await;
        let unlearn = RemoveKind::new(home, kind("learn"));
        let removed = edits.tree.run(&owner, &sent("remove"), &unlearn, &LandedAt).await;
        let removed_again = edits.tree.run(&owner, &sent("again"), &unlearn, &LandedAt).await;
        assert_eq!(
            [
                answered(added),
                answered(recolored),
                answered(removed),
                answered(removed_again)
            ],
            [
                "landed at 2",
                "landed at 3",
                "landed at 4",
                "failed: the legend holds no kind \"learn\""
            ]
        );
        assert_eq!(
            readback.legend("t_0000000000000001").await,
            ["build gold \"build\" \"\""]
        );

        let request = RequestId::new("req-folder").unwrap();
        let name = SentFolderName::new("Big folder").unwrap();
        let rows = FolderRows::new(vec![FolderRow::Create(NewFolder::new(name, None))]);
        let foldering = UpdateFolders::new(rows.unwrap());
        let sending = sent("folders").with_request(Some(request.clone()));
        let foldered = edits.account.run(&writer, &sending, &foldering, &Made).await;
        let seed = IdSeed::new(&AccountId::new("A"), Some(&request), Entropy::new([0; 16]));
        let folder = seed.folder(0);
        assert_eq!(answered(foldered), format!("created {}", folder.text()));

        let title = TreeTitle::new("Renamed reading").unwrap();
        let guide = GuideText::new("Big guide").unwrap();
        let change = TreeChange::new(Some(title), Some(guide), Some(Filing::Into(folder)));
        let renaming = UpdateTree::new(home, change.unwrap());
        let updated = edits.tree.run(&writer, &sent("update"), &renaming, &LandedAt).await;
        assert_eq!(answered(updated), "landed at 5");
        assert_eq!(
            readback.roadmaps().await,
            [
                "t_0000000000000001 \"Renamed reading\" in Some(\"Big folder\")".to_owned(),
                format!("{big} \"Big roadmap\" in None"),
            ]
        );

        let under_a = planting("a");
        let created = edits.subtree.run(&writer, &sent("plant"), home, &under_a).await;
        let kept = edits.subtree.run(&writer, &sent("plant"), home, &under_a).await;
        assert_eq!(
            [planted(created), planted(kept)],
            [
                format!(
                    "created {} at depth 1 under t_0000000000000001 at 6",
                    minted(2)
                ),
                format!(
                    "kept {} at depth 1 under t_0000000000000001 at 6",
                    minted(2)
                ),
            ]
        );
        assert_eq!(
            readback.legend(&minted(2)).await,
            [
                "build terracotta \"Build\" \"Things you make\"",
                "learn olive \"Learn\" \"Things you figure out\"",
                "milestone gold \"Milestone\" \"Moments that matter\""
            ]
        );

        let deletion = DeleteTree::new(tree(&big));
        let deleted = edits.tree.run(&owner, &sent("delete"), &deletion, &LandedAt).await;
        let deleted_again = edits.tree.run(&owner, &sent("again"), &deletion, &LandedAt).await;
        assert_eq!(
            [answered(deleted), answered(deleted_again)],
            [
                "landed at 1".to_owned(),
                format!("failed: no tree {big} the caller may read")
            ]
        );
        assert_eq!(
            readback.roadmaps().await,
            ["t_0000000000000001 \"Renamed reading\" in Some(\"Big folder\")"]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_resend_under_its_request_writes_once_and_a_tool_past_its_grant_writes_nothing() {
    with_postgres("tree_writes_resend", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let calls = [
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
        ];
        let edits = Edits::new(stores, calls, Arc::new(CountingEntropy::new()));
        let readback = Readback::new(stores, "A");
        let writer = writer();
        let home = tree("t_0000000000000001");

        let creating = requested("create", "req-1");
        let made = edits.root.run(&writer, &creating, &big_roadmap()).await;
        let made_again = edits.root.run(&writer, &creating, &big_roadmap()).await;

        let adding = requested("add", "req-2");
        let learn = add("learn", Hue::Sky);
        let added = edits.tree.run(&writer, &adding, &learn, &LandedAt).await;
        let added_again = edits.tree.run(&writer, &adding, &learn, &LandedAt).await;

        let planting_sent = requested("plant", "req-3");
        let draw = BornLegend::new(vec![SentKind::new(kind("draw"), Hue::Plum)]).unwrap();
        let under_a = planting("a").with_legend(draw);
        let created = edits.subtree.run(&writer, &planting_sent, home, &under_a).await;
        let created_again = edits.subtree.run(&writer, &planting_sent, home, &under_a).await;

        let made_tree = requested_tree("req-1");
        let made_subtree = requested_tree("req-3");
        assert_eq!(
            [founded(made), founded(made_again)],
            [format!("made {made_tree}"), format!("made {made_tree}")]
        );
        assert_eq!(
            [answered(added), answered(added_again)],
            ["landed at 2", "landed at 2"]
        );
        let planted_at = format!("created {made_subtree} at depth 1 under t_0000000000000001 at 3");
        assert_eq!(
            [planted(created), planted(created_again)],
            [planted_at.clone(), planted_at]
        );
        assert_eq!(
            readback.legend(&made_subtree).await,
            ["draw plum \"\" \"\""]
        );

        let unlearn = RemoveKind::new(home, kind("learn"));
        let removed = edits.tree.run(&writer, &sent("remove"), &unlearn, &LandedAt).await;
        let deletion = DeleteTree::new(home);
        let deleted = edits.tree.run(&writer, &sent("delete"), &deletion, &LandedAt).await;
        let reader = ann(&[Grant::Read]);
        let made_by_reader =
            edits.root.run(&reader, &requested("create", "req-reader"), &big_roadmap()).await;
        assert_eq!(
            [
                answered(removed),
                answered(deleted),
                founded(made_by_reader)
            ],
            [
                "failed: the connection holds no delete grant",
                "failed: the connection holds no delete grant",
                "failed: the connection holds no write grant"
            ]
        );
        assert_eq!(
            readback.legend("t_0000000000000001").await,
            ["build olive \"build\" \"\"", "learn sky \"LEARN\" \"\""]
        );
        assert_eq!(
            readback.roadmaps().await,
            [
                "t_0000000000000001 \"Reading\" in None".to_owned(),
                format!("{made_tree} \"Big roadmap\" in None"),
            ]
        );
    })
    .await;
}

// The ruling on spent ids: every call draws its seed once, before it reads, whatever it then answers.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_call_without_a_request_spends_one_draw_whatever_it_answers_and_one_under_a_request_none()
{
    with_postgres("tree_writes_spent", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let calls = [
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
        ];
        let entropy = Arc::new(CountingEntropy::new());
        let edits = Edits::new(stores, calls, Arc::clone(&entropy));
        let writer = writer();
        let home = tree("t_0000000000000001");

        let under_a = planting("a");
        let missing_holder = tree("t_00000000000000ff");
        let missing = edits.subtree.run(&writer, &sent("plant"), missing_holder, &under_a).await;
        let under_zzz = planting("zzz");
        let gone = edits.subtree.run(&writer, &sent("plant"), home, &under_zzz).await;
        let created = edits.subtree.run(&writer, &sent("plant"), home, &under_a).await;
        let kept = edits.subtree.run(&writer, &sent("plant"), home, &under_a).await;
        let sending = requested("plant", "req-b");
        let requested_b = edits.subtree.run(&writer, &sending, home, &planting("b")).await;
        let made = edits.root.run(&writer, &sent("create"), &big_roadmap()).await;

        assert_eq!(
            [
                planted(missing),
                planted(gone),
                planted(created),
                planted(kept),
                planted(requested_b),
                founded(made)
            ],
            [
                "failed: no tree t_00000000000000ff the caller may read".to_owned(),
                "failed: t_0000000000000001 holds no present step \"zzz\"".to_owned(),
                format!(
                    "created {} at depth 1 under t_0000000000000001 at 2",
                    minted(3)
                ),
                format!(
                    "kept {} at depth 1 under t_0000000000000001 at 2",
                    minted(3)
                ),
                format!(
                    "created {} at depth 1 under t_0000000000000001 at 3",
                    requested_tree("req-b")
                ),
                format!("made {}", minted(5)),
            ]
        );
        assert_eq!(entropy.drawn(), 5);
    })
    .await;
}

// A removed kind is no kind to edit: update_kind answers it as absent and writes nothing.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn update_kind_answers_a_removed_kind_as_absent_and_writes_nothing() {
    with_postgres(
        "tree_writes_dead_kind",
        async |stores, _tables, _options| {
            let engine = engine(stores, &anns_roadmap("public", &["build", "spare"])).await;
            let calls = [
                EngineCalls::new(&engine),
                EngineCalls::new(&engine),
                EngineCalls::new(&engine),
                EngineCalls::new(&engine),
            ];
            let edits = Edits::new(stores, calls, Arc::new(CountingEntropy::new()));
            let readback = Readback::new(stores, "A");

            let unspare = RemoveKind::new(tree("t_0000000000000001"), kind("spare"));
            let removed = edits.tree.run(&owner(), &sent("remove"), &unspare, &LandedAt).await;
            let plum = recolor("spare", Hue::Plum);
            let recolored = edits.tree.run(&writer(), &sent("recolor"), &plum, &LandedAt).await;

            assert_eq!(
                [answered(removed), answered(recolored)],
                ["landed at 2", "failed: the legend holds no kind \"spare\""]
            );
            assert_eq!(
                readback.legend("t_0000000000000001").await,
                ["build olive \"build\" \"\""]
            );
        },
    )
    .await;
}

// Ann adds a kind from her phone between this call's read and its lock: the call declines and plans again on it.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn two_kinds_added_to_one_legend_at_once_both_land_or_the_second_is_refused_its_taken_hue() {
    with_postgres("tree_writes_race", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let readback = Readback::new(stores, "A");
        let drawn = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "kind", "id": "draw", "born": null,
            "life": ["alive", null], "f": {"hue": ["sky", null], "label": ["Draw", null],
            "ord": ["a5", null]}}]}"#;
        let painted = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "kind", "id": "paint", "born": null,
            "life": ["alive", null], "f": {"hue": ["plum", null], "label": ["Paint", null],
            "ord": ["a6", null]}}]}"#;

        let writer = writer();

        let edits = racing_edits(
            stores,
            Racing::new(EngineCalls::new(&engine), vec![json(drawn)], false),
        );
        let added = edits.run(&writer, &sent("add"), &add("learn", Hue::Gold), &LandedAt).await;
        assert_eq!(answered(added), "landed at 3");

        let edits = racing_edits(
            stores,
            Racing::new(EngineCalls::new(&engine), vec![json(painted)], false),
        );
        let refused = edits.run(&writer, &sent("add"), &add("spot", Hue::Plum), &LandedAt).await;
        assert_eq!(
            answered(refused),
            "failed: the hue plum belongs to the kind \"paint\""
        );

        assert_eq!(
            readback.legend("t_0000000000000001").await,
            [
                "build olive \"build\" \"\"",
                "draw sky \"Draw\" \"\"",
                "learn gold \"LEARN\" \"\"",
                "paint plum \"Paint\" \"\""
            ]
        );
    })
    .await;
}

// update_tree's filing lands and its rename is cut: each answer names what was written and what was not.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_update_cut_after_its_filing_answers_that_it_filed_the_roadmap_and_did_not_rename_it() {
    with_postgres("tree_writes_filed_not_renamed", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let calls = [
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
        ];
        let edits = Edits::new(stores, calls, Arc::new(CountingEntropy::new()));
        let readback = Readback::new(stores, "A");
        let writer = writer();
        let home = tree("t_0000000000000001");

        let name = SentFolderName::new("Big folder").unwrap();
        let rows = FolderRows::new(vec![FolderRow::Create(NewFolder::new(name, None))]).unwrap();
        let sending = requested("folders", "req-folder");
        let made = edits.account.run(&writer, &sending, &UpdateFolders::new(rows), &Made).await;
        let request = RequestId::new("req-folder").unwrap();
        let folder = IdSeed::new(&AccountId::new("A"), Some(&request), Entropy::new([0; 16])).folder(0);
        assert_eq!(answered(made), format!("created {}", folder.text()));

        let cut_edits = racing_edits(stores, CutOnce::new(EngineCalls::new(&engine)));
        let title = Some(TreeTitle::new("Renamed reading").unwrap());
        let renaming = UpdateTree::new(home, TreeChange::new(title, None, Some(Filing::Into(folder))).unwrap());
        let sending = requested("update", "req-update");
        let cut = cut_edits.run(&writer, &sending, &renaming, &LandedAt).await;
        let after_the_cut = readback.roadmaps().await;

        admit_as(&engine, "A", &phone_step("t_0000000000000001", "z")).await;
        past_the_lease(&engine);
        let resent = cut_edits.run(&writer, &sending, &renaming, &LandedAt).await;
        let resent_again = cut_edits.run(&writer, &sending, &renaming, &LandedAt).await;

        let unrequested = racing_edits(stores, CutOnce::new(EngineCalls::new(&engine)));
        let title = Some(TreeTitle::new("Third title").unwrap());
        let unfiling = UpdateTree::new(home, TreeChange::new(title, None, Some(Filing::Out)).unwrap());
        let cut_unrequested = unrequested.run(&writer, &sent("update"), &unfiling, &LandedAt).await;

        assert_eq!(
            [
                answered(cut),
                answered(resent),
                answered(resent_again),
                answered(cut_unrequested)
            ],
            [
                "failed: the engine was busy and the edit may have written the caller's account, and perhaps the \
                 edit's tree; its request finishes it",
                "failed: the engine wrote the caller's account, then refused the edit's tree: stale",
                "failed: an earlier send of the edit's request was refused (stale), and may have written the edit's \
                 tree",
                "failed: the engine was busy and the edit, sent without a request, may have written the caller's \
                 account, and perhaps the edit's tree",
            ]
        );
        assert_eq!(
            after_the_cut,
            ["t_0000000000000001 \"Reading\" in Some(\"Big folder\")"]
        );
        assert_eq!(
            readback.roadmaps().await,
            ["t_0000000000000001 \"Reading\" in None"]
        );
    })
    .await;
}

// create_tree founds its roadmap in one admit: its commit cut leaves Bob's empty account empty for sign-in.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_founding_cut_at_its_commit_leaves_an_empty_account_empty_and_its_resend_founds_one_roadmap()
 {
    with_postgres("tree_writes_founding_cut", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let readback = Readback::new(stores, "B");
        let bob = Caller::new(AccountId::new("B"), &[Grant::Read, Grant::Write]);

        let founding = CreateTree::new(
            pg_store(stores),
            EngineCalls::new(&engine),
            codec(),
            Arc::new(CountingEntropy::new()) as Arc<dyn EntropySource>,
            Arc::new(CallCeiling::new(1)),
        );
        let sending = requested("create", "req-create");
        let store = engine.engine().store();
        let cut_commit = Cuts::new().with_cut(1, Cut::Transient);
        let cut = store.run(cut_commit, founding.run(&bob, &sending, &big_roadmap())).await.unwrap();

        let mut read = store.read().await.unwrap();
        let held_after_the_cut = read.find_footprint(&EngineAccount::new("B").unwrap()).await.unwrap().holds();
        drop(read);
        let listed_after_the_cut = readback.roadmaps().await;

        let resent = store.run(Cuts::new(), founding.run(&bob, &sending, &big_roadmap())).await.unwrap();
        let resent_again = founding.run(&bob, &sending, &big_roadmap()).await;

        let request = RequestId::new("req-create").unwrap();
        let made = IdSeed::new(&AccountId::new("B"), Some(&request), Entropy::new([0; 16])).tree().text();
        assert_eq!(
            [founded(cut), founded(resent), founded(resent_again)],
            [
                "failed: the engine failed as it wrote the edit, which may have been written whole".to_owned(),
                format!("made {made}"),
                format!("made {made}"),
            ]
        );
        assert_eq!(
            (held_after_the_cut, listed_after_the_cut),
            (false, Vec::<String>::new())
        );
        assert_eq!(
            readback.roadmaps().await,
            [format!("{made} \"Big roadmap\" in None")]
        );
        assert_eq!(
            readback.legend(&made).await,
            [
                "build terracotta \"Build\" \"Things you make\"",
                "learn olive \"Learn\" \"Things you figure out\"",
                "milestone gold \"Milestone\" \"Moments that matter\""
            ]
        );
    })
    .await;
}

// Ann's rename and Bob's founding land with their answers lost; each first resend is cut, and the next is answered.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_landed_call_s_resend_cut_in_turn_is_answered_what_landed_by_the_next() {
    with_postgres("tree_writes_landed_resend_cut", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let store = engine.engine().store();
        let anns = Readback::new(stores, "A");
        let bobs = Readback::new(stores, "B");
        let bob = Caller::new(AccountId::new("B"), &[Grant::Read, Grant::Write]);

        let edits = racing_edits(stores, EngineCalls::new(&engine));
        let title = Some(TreeTitle::new("Renamed reading").unwrap());
        let renaming = UpdateTree::new(tree("t_0000000000000001"), TreeChange::new(title, None, None).unwrap());
        let renamed = requested("update", "req-update");
        let lost_answer = Cuts::new().with_cut(1, Cut::Crash);
        let lost_rename = store.run(lost_answer, edits.run(&writer(), &renamed, &renaming, &LandedAt)).await;

        let founding = CreateTree::new(
            pg_store(stores),
            EngineCalls::new(&engine),
            codec(),
            Arc::new(CountingEntropy::new()) as Arc<dyn EntropySource>,
            Arc::new(CallCeiling::new(1)),
        );
        let founded_once = requested("create", "req-create");
        let lost_answer = Cuts::new().with_cut(1, Cut::Crash);
        let lost_founding = store.run(lost_answer, founding.run(&bob, &founded_once, &big_roadmap())).await;

        past_the_lease(&engine);
        let unreached_edits = racing_edits(stores, Unreached);
        let cut_rename = unreached_edits.run(&writer(), &renamed, &renaming, &LandedAt).await;
        let unreached_founding = CreateTree::new(
            pg_store(stores),
            Unreached,
            codec(),
            Arc::new(CountingEntropy::new()) as Arc<dyn EntropySource>,
            Arc::new(CallCeiling::new(1)),
        );
        let cut_founding = unreached_founding.run(&bob, &founded_once, &big_roadmap()).await;

        let resent_rename = store.run(Cuts::new(), edits.run(&writer(), &renamed, &renaming, &LandedAt)).await;
        let resent_founding = founding.run(&bob, &founded_once, &big_roadmap()).await;

        let request = RequestId::new("req-create").unwrap();
        let made = IdSeed::new(&AccountId::new("B"), Some(&request), Entropy::new([0; 16])).tree().text();
        assert_eq!(
            (lost_rename.map(answered), lost_founding.map(founded)),
            (None, None)
        );
        assert_eq!(
            [answered(cut_rename), founded(cut_founding)],
            [
                "failed: the engine was busy, and this send wrote nothing",
                "failed: the engine failed as it wrote the edit, which may have been written whole",
            ]
        );
        assert_eq!(
            [answered(resent_rename.unwrap()), founded(resent_founding)],
            ["landed at 2".to_owned(), format!("made {made}")]
        );
        assert_eq!(
            anns.roadmaps().await,
            ["t_0000000000000001 \"Renamed reading\" in None"]
        );
        assert_eq!(
            bobs.roadmaps().await,
            [format!("{made} \"Big roadmap\" in None")]
        );
    })
    .await;
}

// A planting cut before its legend is finished by its resend; resent after its step died, it answers what it planted.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_requested_planting_finishes_its_legend_on_a_resend_and_answers_after_its_step_died() {
    with_postgres("tree_writes_planting_resent", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let entropy = Arc::new(CountingEntropy::new());
        let readback = Readback::new(stores, "A");
        let writer = writer();
        let home = tree("t_0000000000000001");

        let cutting = CreateSubtree::new(
            pg_store(stores),
            CutBuiltOnce::new(EngineCalls::new(&engine)),
            codec(),
            Arc::clone(&entropy) as Arc<dyn EntropySource>,
            Arc::new(CallCeiling::new(1)),
        );
        let legend = BornLegend::new(vec![
            SentKind::new(kind("draw"), Hue::Plum).with_label(KindLabel::new("Draw").unwrap()),
            SentKind::new(kind("build"), Hue::Sky),
        ]);
        let under_a = planting("a").with_legend(legend.unwrap());
        let sending = requested("plant", "req-a");
        let under_a_id = requested_tree("req-a");
        let cut = cutting.run(&writer, &sending, home, &under_a).await;
        let legend_after_the_cut = readback.legend(&under_a_id).await;

        let phone_kind = json(&format!(
            r#"{{"scope": "tree/{under_a_id}", "d": [{{"t": "kind", "id": "phone", "born": null,
                "life": ["alive", null], "f": {{"hue": ["gold", null], "label": ["Phone kind", null],
                "ord": ["a9", null]}}}}]}}"#
        ));
        admit_as(&engine, "A", &phone_kind).await;
        past_the_lease(&engine);
        let resent = cutting.run(&writer, &sending, home, &under_a).await;

        let planting_b = CreateSubtree::new(
            pg_store(stores),
            EngineCalls::new(&engine),
            codec(),
            Arc::clone(&entropy) as Arc<dyn EntropySource>,
            Arc::new(CallCeiling::new(1)),
        );
        let sending = requested("plant", "req-b");
        let under_b_id = requested_tree("req-b");
        let first = planting_b.run(&writer, &sending, home, &planting("b")).await;
        let kill_b = json(
            r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "node", "id": "b", "born": "1000:0:r_aaaaaaaaaaaa",
                "life": ["dead", null]}]}"#,
        );
        admit_as(&engine, "A", &kill_b).await;
        let resent_b = planting_b.run(&writer, &sending, home, &planting("b")).await;
        let sent_anew = planting_b.run(&writer, &requested("plant", "req-anew"), home, &planting("b")).await;

        assert_eq!(
            [
                planted(cut),
                planted(resent),
                planted(first),
                planted(resent_b),
                planted(sent_anew)
            ],
            [
                format!(
                    "failed: the engine was busy and the edit may have written the caller's account, and perhaps \
                     the tree {under_a_id}; its request finishes it"
                ),
                format!("created {under_a_id} at depth 1 under t_0000000000000001 at 2"),
                format!("created {under_b_id} at depth 1 under t_0000000000000001 at 3"),
                format!("created {under_b_id} at depth 1 under t_0000000000000001 at 3"),
                "failed: t_0000000000000001 holds no present step \"b\"".to_owned(),
            ]
        );
        assert_eq!(
            legend_after_the_cut,
            [
                "build terracotta \"Build\" \"Things you make\"",
                "learn olive \"Learn\" \"Things you figure out\"",
                "milestone gold \"Milestone\" \"Moments that matter\""
            ]
        );
        assert_eq!(
            readback.legend(&under_a_id).await,
            ["draw plum \"Draw\" \"\"", "build sky \"\" \"\""]
        );
        assert_eq!(entropy.drawn(), 0);
    })
    .await;
}

// Two plantings of one step at once plant one subtree, and its legend is the planter's alone.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn two_plantings_of_one_step_at_once_plant_one_subtree_with_the_legend_of_the_one_that_planted()
 {
    with_postgres(
        "tree_writes_two_plantings",
        async |stores, _tables, _options| {
            let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
            let entropy = Arc::new(CountingEntropy::new());
            let readback = Readback::new(stores, "A");
            let writer = writer();
            let home = tree("t_0000000000000001");

            let one = CreateSubtree::new(
                pg_store(stores),
                EngineCalls::new(&engine),
                codec(),
                Arc::clone(&entropy) as Arc<dyn EntropySource>,
                Arc::new(CallCeiling::new(1)),
            );
            let two = CreateSubtree::new(
                pg_store(stores),
                EngineCalls::new(&engine),
                codec(),
                Arc::clone(&entropy) as Arc<dyn EntropySource>,
                Arc::new(CallCeiling::new(1)),
            );
            let drawing = BornLegend::new(vec![SentKind::new(kind("draw"), Hue::Plum)]).unwrap();
            let painting = BornLegend::new(vec![SentKind::new(kind("paint"), Hue::Sky)]).unwrap();
            let sent_one = sent("one");
            let sent_two = sent("two");
            let under_a_drawing = planting("a").with_legend(drawing);
            let under_a_painting = planting("a").with_legend(painting);

            let (first, second) = tokio::join!(
                one.run(&writer, &sent_one, home, &under_a_drawing),
                two.run(&writer, &sent_two, home, &under_a_painting),
            );
            let first = first.unwrap();
            let second = second.unwrap();

            let mut created = [first.created(), second.created()];
            created.sort();
            let planters_legend = match first.created() {
                true => "draw plum \"\" \"\"",
                false => "paint sky \"\" \"\"",
            };
            assert_eq!(created, [false, true]);
            assert_eq!(first.subtree(), second.subtree());
            assert_eq!(
                readback.legend(&first.subtree().text()).await,
                [planters_legend]
            );
        },
    )
    .await;
}

// update_tree on a subtree renames its holding step, replans past a phone edit, and a cut names the guide unwritten.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_subtree_renamed_renames_its_holding_step_replans_past_a_phone_edit_and_cut_names_its_guide_unwritten()
 {
    with_postgres(
        "tree_writes_subtree_renamed",
        async |stores, _tables, _options| {
            let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
            let readback = Readback::new(stores, "A");
            let writer = writer();
            let inner = tree("t_0000000000000002");

            let edits = racing_edits(stores, EngineCalls::new(&engine));
            let title = Some(TreeTitle::new("Renamed inner").unwrap());
            let renaming = UpdateTree::new(inner, TreeChange::new(title, None, None).unwrap());
            let renamed = edits.run(&writer, &sent("rename"), &renaming, &LandedAt).await;

            let phone = vec![phone_step("t_0000000000000001", "z")];
            let racing = racing_edits(stores, Racing::new(EngineCalls::new(&engine), phone, false));
            let title = Some(TreeTitle::new("Raced inner").unwrap());
            let renaming = UpdateTree::new(inner, TreeChange::new(title, None, None).unwrap());
            let raced = racing.run(&writer, &sent("race"), &renaming, &LandedAt).await;

            let cutting = racing_edits(stores, CutOnce::new(EngineCalls::new(&engine)));
            let title = Some(TreeTitle::new("Cut inner").unwrap());
            let guide = Some(GuideText::new("Inner guide").unwrap());
            let reguiding = UpdateTree::new(inner, TreeChange::new(title, guide, None).unwrap());
            let sending = requested("reguide", "req-reguide");
            let cut = cutting.run(&writer, &sending, &reguiding, &LandedAt).await;
            let cut_parts = match cut {
                Err(EditFailure::Busy(Resend::Finish(parts))) => parts,
                other => unreachable!("a cut after the holder's step answers busy, not {other:?}"),
            };
            past_the_lease(&engine);
            let resent = cutting.run(&writer, &sending, &reguiding, &LandedAt).await;

            assert_eq!(
                [answered(renamed), answered(raced), answered(resent)],
                ["landed at 1", "landed at 1", "landed at 2"]
            );
            assert_eq!(
                cut_parts,
                [
                    EditPart::Reached(tree("t_0000000000000001")),
                    EditPart::Edited(BTreeSet::from([MetaRegister::Guide]))
                ]
            );
            assert_eq!(
                readback.steps("t_0000000000000001").await,
                [
                    "a \"Big task\"",
                    "b \"Small task\"",
                    "c \"Cut inner\"",
                    "z \"Phone task\"",
                    "seq 5"
                ]
            );
        },
    )
    .await;
}

// A delete and a folder's delete count the branch and the steps elsewhere that open it as they stand when they land.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_delete_and_a_folders_delete_count_what_they_remove_as_it_stands_when_they_land() {
    with_postgres("tree_writes_delete_counts", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let calls = [
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
        ];
        let edits = Edits::new(stores, calls, Arc::new(CountingEntropy::new()));
        let readback = Readback::new(stores, "A");
        let writer = writer();

        let creating_big = requested("create", "req-big");
        let made_big = edits.root.run(&writer, &creating_big, &big_roadmap()).await;
        let creating_other = requested("create", "req-other");
        let made_other = edits.root.run(&writer, &creating_other, &big_roadmap()).await;
        let big = requested_tree("req-big");
        let other = requested_tree("req-other");
        admit_as(&engine, "A", &phone_step(&big, "o")).await;
        admit_as(&engine, "A", &phone_step(&other, "p")).await;
        assert_eq!(
            [founded(made_big), founded(made_other)],
            [format!("made {big}"), format!("made {other}")]
        );

        let raced = vec![
            phone_step("t_0000000000000002", "g"),
            phone_pointer(&big, "o", "t_0000000000000001"),
        ];
        let racing = racing_edits(stores, Racing::new(EngineCalls::new(&engine), raced, false));
        let deletion = DeleteTree::new(tree("t_0000000000000001"));
        let deleted = racing.run(&owner(), &sent("delete"), &deletion, &Counted).await;

        let request = RequestId::new("req-folder").unwrap();
        let folder = IdSeed::new(&AccountId::new("A"), Some(&request), Entropy::new([0; 16])).folder(0);
        let name = SentFolderName::new("Big folder").unwrap();
        let rows = FolderRows::new(vec![
            FolderRow::Create(NewFolder::new(name, None)),
            FolderRow::File {
                tree: tree(&big),
                filing: Filing::Into(folder),
            },
        ]);
        let filing = UpdateFolders::new(rows.unwrap());
        let filed = edits.account.run(&writer, &requested("folders", "req-folder"), &filing, &Made).await;

        let raced = vec![phone_step(&big, "q"), phone_pointer(&other, "p", &big)];
        let racing = EditAccount::new(
            pg_store(stores),
            Racing::new(EngineCalls::new(&engine), raced, false),
            codec(),
            Arc::new(CountingEntropy::new()) as Arc<dyn EntropySource>,
        );
        let emptied = FolderDeletion::new(folder, BTreeSet::from([tree(&big)]));
        let rows = FolderRows::new(vec![FolderRow::Delete(emptied)]).unwrap();
        let folder_deleted = racing.run(&owner(), &sent("folders"), &UpdateFolders::new(rows), &Counted).await;

        assert_eq!(
            [answered(deleted), answered(filed), answered(folder_deleted)],
            [
                format!("removed 2 subtrees and 6 steps, opened from [{big} o]"),
                format!("created {}; filed {big} unchanged false", folder.text()),
                format!("deleted 1 folders and removed 0 subtrees and 1 steps, opened from [{other} p]"),
            ]
        );
        assert_eq!(
            readback.roadmaps().await,
            [format!("{other} \"Big roadmap\" in None")]
        );
    })
    .await;
}

// Ann's private roadmap deleted, then a folder of her `count` public ones: what each removed and its statements.
async fn deletes_counted(stores: &InPostgres, count: u64) -> [String; 2] {
    let vectors = json(&public_roadmaps(count));
    let state = vectors.as_array().unwrap()[0].get("input").unwrap().get("state").unwrap();
    let engine = engine(stores, state).await;
    let calls = [
        EngineCalls::new(&engine),
        EngineCalls::new(&engine),
        EngineCalls::new(&engine),
        EngineCalls::new(&engine),
    ];
    let edits = Edits::new(stores, calls, Arc::new(CountingEntropy::new()));
    let owner = owner();
    let public: BTreeSet<_> =
        (1..=count).map(|roadmap| tree(&format!("t_{roadmap:016x}"))).collect();

    let request = RequestId::new("req-folder").unwrap();
    let folder = IdSeed::new(&AccountId::new("A"), Some(&request), Entropy::new([0; 16])).folder(0);
    let name = SentFolderName::new("Big folder").unwrap();
    let filed = public.iter().map(|&roadmap| FolderRow::File {
        tree: roadmap,
        filing: Filing::Into(folder),
    });
    let rows = iter::once(FolderRow::Create(NewFolder::new(name, None))).chain(filed).collect();
    let filing = UpdateFolders::new(FolderRows::new(rows).unwrap());
    edits.account.run(&owner, &requested("folders", "req-folder"), &filing, &Made).await.unwrap();

    stores.relay().take();
    let deletion = DeleteTree::new(tree("t_0000000000000fff"));
    let deleted = edits.tree.run(&owner, &sent("delete"), &deletion, &Counted).await;
    let deleted_in = stores.relay().take().statements();

    let emptied = FolderDeletion::new(folder, public);
    let rows = FolderRows::new(vec![FolderRow::Delete(emptied)]).unwrap();
    let folder_deleted = edits
        .account
        .run(
            &owner,
            &sent("folders"),
            &UpdateFolders::new(rows),
            &Counted,
        )
        .await;
    let folder_deleted_in = stores.relay().take().statements();

    [
        format!("{} in {deleted_in} statements", answered(deleted)),
        format!(
            "{} in {folder_deleted_in} statements",
            answered(folder_deleted)
        ),
    ]
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_delete_and_a_folders_delete_cost_the_same_statements_whatever_the_account_holds() {
    let mut counted = Vec::new();
    for count in [1, 60] {
        let test_name = format!("tree_writes_deletes_{count}_roadmaps");
        let deletes = with_postgres(&test_name, async |stores, _tables, _options| {
            deletes_counted(stores, count).await
        })
        .await;
        counted.push(deletes);
    }

    assert_eq!(
        counted,
        [
            [
                "removed 0 subtrees and 1 steps, opened from [] in 26 statements",
                "deleted 1 folders and removed 0 subtrees and 1 steps, opened from [] in 21 statements"
            ],
            [
                "removed 0 subtrees and 1 steps, opened from [] in 26 statements",
                "deleted 1 folders and removed 0 subtrees and 60 steps, opened from [] in 21 statements"
            ]
        ]
    );
}
