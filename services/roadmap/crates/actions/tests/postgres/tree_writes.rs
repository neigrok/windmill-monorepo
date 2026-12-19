use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use actions::add_kind::AddKind;
use actions::calls::{CallCeiling, PlannedCalls, ServerCalls};
use actions::create_subtree::{CreateSubtree, SubtreeAnswer};
use actions::create_tree::CreateTree;
use actions::delete_tree::DeleteTree;
use actions::edit_account::EditAccount;
use actions::edit_tree::EditTree;
use actions::edits::{AccountReplies, Landed, Replies, Sending};
use actions::errors::EditFailure;
use actions::reads::{Reads, StoreReads};
use actions::remove_kind::RemoveKind;
use actions::update_folders::UpdateFolders;
use actions::update_kind::UpdateKind;
use actions::update_tree::UpdateTree;
use binding::binding::RoadmapBinding;
use domain::folders::SentFolderName;
use domain::ids::{AccountId, Entropy, IdSeed, KindId, RequestId, StepId};
use domain::plans::create_subtree::NewSubtree;
use domain::plans::create_tree::{NewTree, TreeCreated};
use domain::plans::planned::{BornLegend, Caller, Filing, Grant, SentKind};
use domain::plans::update_folders::{FolderAnswer, FolderRow, FolderRows, NewFolder};
use domain::plans::update_kind::KindEdit;
use domain::plans::update_tree::TreeEdit as TreeChange;
use domain::reads::head::Around;
use domain::records::Hue;
use domain::values::{GuideText, KindLabel, TreeTitle};
use sqlx::postgres::PgPoolOptions;
use sync_conformance::postgres::InPostgres;
use sync_postgres::store::PgStore;
use sync_server::ports::clock::Entropy as EntropySource;

use crate::edit_tree::Racing;
use crate::support::{EngineCalls, anns_roadmap, engine, json, tree, with_postgres};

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

// The roadmap a creation made.
struct Made;

impl AccountReplies<TreeCreated> for Made {
    fn reply(&self, receipt: &TreeCreated) -> String {
        format!("made {}", receipt.tree().text())
    }
}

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

// The service's three edits over one store of the test database's own.
struct Edits<C> {
    tree: EditTree<PgStore, C>,
    account: EditAccount<PgStore, C>,
    subtree: CreateSubtree<PgStore, C>,
}

impl<C: PlannedCalls + ServerCalls> Edits<C> {
    fn new(stores: &InPostgres, calls: [C; 3], entropy: Arc<CountingEntropy>) -> Self {
        let binding = RoadmapBinding::new().unwrap();
        let codec = Arc::clone(binding.codec());
        let store = Arc::new(PgStore::new(
            stores.relay().options().clone(),
            PgPoolOptions::new().max_connections(2),
            Arc::clone(binding.registry()),
        ));
        let [tree_calls, account_calls, subtree_calls] = calls;

        Self {
            tree: EditTree::new(Arc::clone(&store), tree_calls, Arc::clone(&codec)),
            account: EditAccount::new(
                Arc::clone(&store),
                account_calls,
                Arc::clone(&codec),
                Arc::clone(&entropy) as Arc<dyn EntropySource>,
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

// What Ann reads back of her roadmaps once the edits landed.
struct Readback {
    reads: StoreReads<PgStore>,
}

impl Readback {
    fn new(stores: &InPostgres) -> Self {
        let binding = RoadmapBinding::new().unwrap();
        let store = Arc::new(PgStore::new(
            stores.relay().options().clone(),
            PgPoolOptions::new().max_connections(1),
            Arc::clone(binding.registry()),
        ));

        Self {
            reads: StoreReads::new(store, Arc::clone(binding.codec())),
        }
    }

    // A tree's legend as its owner reads it: each living kind with its hue and label.
    async fn legend(&self, id: &str) -> Vec<String> {
        let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);
        let read = self.reads.read_tree(&ann, tree(id), Around::Tree).await.unwrap();

        read.roadmap()
            .present_kinds()
            .into_iter()
            .map(|kind| {
                format!(
                    "{} {} {}",
                    kind.id().as_str(),
                    kind.hue().name(),
                    kind.label()
                )
            })
            .collect()
    }

    // Ann's top-level roadmaps as list_trees lists them: id, title and the folder each is filed in.
    async fn roadmaps(&self) -> Vec<String> {
        let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);
        let summaries = self.reads.list_trees(&ann).await.unwrap();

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

fn big_roadmap() -> CreateTree {
    let tree = NewTree::new(
        TreeTitle::new("Big roadmap").unwrap(),
        BornLegend::genesis(),
    );
    CreateTree::new(tree)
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

// Tree edits through calls that race the edit's own.
fn racing_edits<C: PlannedCalls>(stores: &InPostgres, calls: C) -> EditTree<PgStore, C> {
    let binding = RoadmapBinding::new().unwrap();
    let store = Arc::new(PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(2),
        Arc::clone(binding.registry()),
    ));
    EditTree::new(store, calls, Arc::clone(binding.codec()))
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
        ];
        let edits = Edits::new(stores, calls, Arc::new(CountingEntropy::new()));
        let readback = Readback::new(stores);
        let writer = writer();
        let owner = owner();
        let home = tree("t_0000000000000001");

        let made = edits.account.run(&writer, &sent("create"), &big_roadmap(), &Made).await;
        let big = minted(1);
        assert_eq!(answered(made), format!("made {big}"));
        assert_eq!(
            readback.legend(&big).await,
            [
                "build terracotta Build",
                "learn olive Learn",
                "milestone gold Milestone"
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
            ["build gold build"]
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
                    minted(3)
                ),
                format!(
                    "kept {} at depth 1 under t_0000000000000001 at 6",
                    minted(3)
                ),
            ]
        );
        assert_eq!(
            readback.legend(&minted(3)).await,
            [
                "build terracotta Build",
                "learn olive Learn",
                "milestone gold Milestone"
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
        ];
        let edits = Edits::new(stores, calls, Arc::new(CountingEntropy::new()));
        let readback = Readback::new(stores);
        let writer = writer();
        let home = tree("t_0000000000000001");

        let creating = requested("create", "req-1");
        let made = edits.account.run(&writer, &creating, &big_roadmap(), &Made).await;
        let made_again = edits.account.run(&writer, &creating, &big_roadmap(), &Made).await;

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
            [answered(made), answered(made_again)],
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
        assert_eq!(readback.legend(&made_subtree).await, ["draw plum "]);

        let unlearn = RemoveKind::new(home, kind("learn"));
        let removed = edits.tree.run(&writer, &sent("remove"), &unlearn, &LandedAt).await;
        let deletion = DeleteTree::new(home);
        let deleted = edits.tree.run(&writer, &sent("delete"), &deletion, &LandedAt).await;
        let reader = ann(&[Grant::Read]);
        let made_by_reader =
            edits.account.run(&reader, &sent("create"), &big_roadmap(), &Made).await;
        assert_eq!(
            [
                answered(removed),
                answered(deleted),
                answered(made_by_reader)
            ],
            [
                "failed: the connection holds no delete grant",
                "failed: the connection holds no delete grant",
                "failed: the connection holds no write grant"
            ]
        );
        assert_eq!(
            readback.legend("t_0000000000000001").await,
            ["build olive build", "learn sky LEARN"]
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
async fn a_call_without_a_request_spends_one_draw_whatever_it_answers() {
    with_postgres("tree_writes_spent", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let calls = [
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
            EngineCalls::new(&engine),
        ];
        let entropy = Arc::new(CountingEntropy::new());
        let edits = Edits::new(stores, calls, Arc::clone(&entropy));
        let writer = writer();
        let home = tree("t_0000000000000001");

        let under_zzz = planting("zzz");
        let gone = edits.subtree.run(&writer, &sent("plant"), home, &under_zzz).await;
        let under_a = planting("a");
        let created = edits.subtree.run(&writer, &sent("plant"), home, &under_a).await;
        let kept = edits.subtree.run(&writer, &sent("plant"), home, &under_a).await;
        let made = edits.account.run(&writer, &sent("create"), &big_roadmap(), &Made).await;

        assert_eq!(
            [
                planted(gone),
                planted(created),
                planted(kept),
                answered(made)
            ],
            [
                "failed: t_0000000000000001 holds no present step \"zzz\"".to_owned(),
                format!(
                    "created {} at depth 1 under t_0000000000000001 at 2",
                    minted(2)
                ),
                format!(
                    "kept {} at depth 1 under t_0000000000000001 at 2",
                    minted(2)
                ),
                format!("made {}", minted(4)),
            ]
        );
        assert_eq!(entropy.drawn(), 4);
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
            ];
            let edits = Edits::new(stores, calls, Arc::new(CountingEntropy::new()));
            let readback = Readback::new(stores);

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
                ["build olive build"]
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
        let readback = Readback::new(stores);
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
                "build olive build",
                "draw sky Draw",
                "learn gold LEARN",
                "paint plum Paint"
            ]
        );
    })
    .await;
}
