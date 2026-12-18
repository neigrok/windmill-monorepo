use std::collections::BTreeSet;
use std::convert::Infallible;
use std::pin::pin;
use std::slice;
use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordId, RecordKey, ScopeKey, ScopePlace, ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::row::Row;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::ProbeInverses;
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_server::errors::RuleError;
use sync_server::ports::call::{Built, InOrder, Initial, IntentBuilder};
use sync_server::ports::product::{
    Binding, Change, CommandCall, CommandOutcome, Commands, Declared, Discovery, Effects,
    IntentView, Locked, Origin, OwnScope, RevisionsKept, Rules, ServerDelta,
};
use sync_server::ports::store::Stored;
use sync_server::runtimes::{InlineRuntime, TokioRuntime};
use tokio::sync::Mutex;

use crate::commands::let_go_at_a_lock_wait;
use crate::database::with_database;
use crate::reads::four_trees;
use crate::strangers::{Act, answered, johns_phone};
use crate::watched::Watch;
use crate::{ProbeEngine, finished};

#[derive(Clone, Copy, Debug)]
enum Read {
    AliveRows,
    Children,
    OakThenElm,
}

// A product that reads a tree it wrote nowhere, as a builder or in a command whose target is its caller's overlay of
// the tree. The watch may hold it before its last read.
#[derive(Clone)]
struct Reading {
    read: Read,
    tree: TreeId,
    scope: ScopeRef,
    named: Vec<TreeId>,
    registry: Arc<Registry>,
    watch: Arc<Watch>,
}

// The ways of a call to a tree it writes nowhere and no lock holds still.
#[derive(Clone, Copy, Debug)]
enum Way {
    Builder,
    CommandInTheOverlay,
    OverlayTarget,
    Evidence,
}

impl Reading {
    fn new(read: Read, tree: &str, watch: &Arc<Watch>) -> Self {
        Self {
            read,
            tree: TreeId::new(tree).unwrap(),
            scope: ScopeRef::new(&format!("self/overlay/{tree}")).unwrap(),
            named: Vec::new(),
            registry: Arc::clone(ProbeBinding::new().unwrap().registry()),
            watch: Arc::clone(watch),
        }
    }

    // As a product whose command is sent in the overlay itself.
    fn commanded_in_the_overlay(self) -> Self {
        let probe = include_str!("../../../../../api-contract/sync/probe.registry.json");
        let (before, copy) = probe.split_once(r#""name": "probe.copy""#).unwrap();
        let copy = copy.replacen(r#""scope": "product:probe""#, r#""scope": "overlay""#, 1);
        let registry = json(&format!(r#"{before}"name": "probe.copy"{copy}"#));

        Self {
            registry: Arc::new(Registry::load(&registry).unwrap()),
            ..self
        }
    }

    // As a builder that names the tree, read as the overlay's tree is: beside its head, never locked.
    fn naming_the_tree(self) -> Self {
        Self {
            scope: ScopeRef::new("self/probe").unwrap(),
            named: vec![self.tree.clone()],
            ..self
        }
    }

    // The ids it read.
    async fn read<T, L: Locked<T>>(&self, locked: &mut L) -> Result<Json, RuleError> {
        let tag = self.registry.type_decl("tag").unwrap().id();
        let oak = RecordId::named("oak");
        let elm = RecordId::named("elm");

        let tree = locked.readable(&self.tree)?;
        let ids: Vec<RecordId> = match self.read {
            Read::AliveRows => {
                self.watch.pass("its last read").await;
                let rows = locked.find_alive_rows(&tree).await?;
                rows.iter().map(Row::id).cloned().collect()
            }
            Read::Children => {
                self.watch.pass("its last read").await;
                let parents = [(tree, RecordKey::new(tag, oak))];
                let children = locked.find_children(&parents, tag).await?;
                children.keys().map(|child| child.key().id().clone()).collect()
            }
            Read::OakThenElm => {
                let mut stored = locked.find_stored(&tree, tag, slice::from_ref(&oak)).await?;
                self.watch.pass("its last read").await;
                stored.extend(locked.find_stored(&tree, tag, slice::from_ref(&elm)).await?);
                stored.iter().filter_map(Stored::alive_row).map(Row::id).cloned().collect()
            }
        };
        Ok(Json::Array(ids.iter().map(RecordId::to_json).collect()))
    }

    fn binding(self) -> Binding<Self, Self, ProbeInverses, ProbeElsewhere, ProbeProjection> {
        let registry = Arc::clone(&self.registry);
        Binding::new(
            Arc::clone(&registry),
            self.clone(),
            self,
            ProbeInverses::new(&registry).unwrap(),
            ProbeElsewhere::new(),
            ProbeProjection::new(&registry).unwrap(),
            RevisionsKept::Latest(1),
        )
    }
}

impl<T> IntentBuilder<T> for Reading {
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &self.named,
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        let read = self.read(locked).await?;
        Ok(Built::Nothing { detail: Some(read) })
    }
}

impl<T: Send> Commands<T> for Reading {
    type Replay = Infallible;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        _own: &mut O,
    ) -> Result<Option<Infallible>, RuleError> {
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let overlay = ScopeKey::named(&ScopePlace::Overlay {
            account: call.intent().caller().clone(),
            tree: self.tree.clone(),
        });
        Ok(Declared::new(BTreeSet::from([overlay])))
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        replay: Infallible,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        match replay {}
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let read = self.read(locked).await?;
        Ok(CommandOutcome::new(Effects::new(), Vec::new(), Some(read)))
    }
}

impl<T: Send> Rules<T> for Reading {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        _locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        Ok(Effects::new())
    }
}

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

// What it read, or the code it is refused with.
fn told(answer: &Json) -> String {
    let told = answer.get("code").or(answer.get("detail")).unwrap();
    Canonical::new(told).as_str().to_string()
}

#[test]
fn a_tree_no_lock_holds_still_is_read_by_one_call_with_its_rows_and_closed_by_one_through_an_overlay_or_by_name()
 {
    let calls_after_its_locks = |reading: Reading| {
        let engine = ProbeEngine::new(
            &four_trees(),
            EpochMs::new(1_000_000).unwrap(),
            &reading.watch,
            reading.clone().binding(),
            InlineRuntime::new(),
        )
        .unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let reads = InOrder::new(reading.clone());
        let args = json("{}");
        finished(engine.engine().call(&john, None, "read", &args, &reads)).unwrap();

        let calls = reading.watch.calls();
        let after_its_locks = calls.rsplit(|call| *call == "scopes.lock").next().unwrap();
        let reads = after_its_locks.iter().filter(|call| **call != "product.write");
        reads.copied().take_while(|call| *call != "commit").collect::<Vec<&str>>()
    };
    let through_the_overlay = |read: Read, tree: &str| {
        calls_after_its_locks(Reading::new(read, tree, &Arc::new(Watch::default())))
    };
    let by_its_name = |read: Read, tree: &str| {
        let reading = Reading::new(read, tree, &Arc::new(Watch::default()));
        calls_after_its_locks(reading.naming_the_tree())
    };

    let janes_open = "b_00000003";
    let johns_own = "b_00000004";
    let reads = [
        (Read::AliveRows, janes_open),
        (Read::Children, janes_open),
        (Read::OakThenElm, janes_open),
        (Read::OakThenElm, johns_own),
    ];
    let read_and_closed = [
        vec!["rows.find_alive", "scopes.find"],
        vec!["rows.find_children", "scopes.find"],
        vec!["rows.find", "rows.find", "scopes.find"],
        vec!["rows.find", "rows.find", "scopes.find"],
    ];

    assert_eq!(
        reads.map(|(read, tree)| through_the_overlay(read, tree)),
        read_and_closed
    );
    assert_eq!(
        reads.map(|(read, tree)| by_its_name(read, tree)),
        read_and_closed
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn what_an_owner_writes_once_her_tree_is_closed_is_told_to_nobody_reading_it_through_his_overlay()
 {
    with_database("guarded_closed", async |options, _| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let quiet = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &quiet,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let engine = engine.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let args = json("{}");
        let does = async |acts: &[Act], tree: &str| {
            for act in acts {
                let done = engine.admit(&jane, &act.origin(tree), &act.intent(tree)).await.unwrap();
                assert_eq!(answered(&done), "ok");
            }
        };

        let mut marks = 1;
        let mut answers = Vec::new();
        for (kind, read) in [Read::AliveRows, Read::Children, Read::OakThenElm].iter().enumerate() {
            for (nth, way) in ["a builder", "a command"].iter().enumerate() {
                let tree = format!("b_d{kind}{nth}00000");
                does(&[Act::Create, Act::PlantOak, Act::Open], &tree).await;
                let mark = json(&format!(
                    r#"{{"scope": "self/overlay/{tree}", "d": [{{"t": "mark", "id": "oak", "f": {{"done": [true, "5000:0:r_aaaaaaaaaaaa"]}}}}]}}"#
                ));
                let marked = engine.admit(&john, &johns_phone(marks), &mark).await.unwrap();
                assert_eq!(answered(&marked), "ok");
                marks += 1;

                let watch = Arc::new(Watch::default());
                let reading = Reading::new(*read, &tree, &watch);
                let johns = ProbeEngine::beside(
                    options.clone(),
                    PgPoolOptions::new(),
                    now,
                    &watch,
                    reading.clone().binding(),
                    TokioRuntime::new(),
                );
                let johns = johns.await.unwrap();
                let asks = async || {
                    if *way == "a builder" {
                        let reads = InOrder::new(reading.clone());
                        let called = johns.engine().call(&john, None, "read", &args, &reads);
                        return told(&called.await.unwrap().to_json());
                    }
                    let by_server = Origin::Server { request: None };
                    let copy = json(
                        r#"{"scope": "self/probe", "cmd": {"name": "probe.copy", "args": {"src": "b_0000000b", "dst": "b_0000000a"}}}"#,
                    );
                    told(&johns.admit(&john, &by_server, &copy).await.unwrap().to_json())
                };

                let while_open = asks().await;
                let valve = Arc::new(Mutex::new(()));
                let held = Arc::clone(&valve).lock_owned().await;
                watch.pause("its last read", valve);
                let closes = async {
                    watch.reach_pause().await;
                    does(&[Act::Close, Act::PlantYew], &tree).await;
                    drop(held);
                };
                let (once_closed, ()) = tokio::join!(asks(), closes);

                answers.push(format!("{read:?} by {way}: {while_open}, {once_closed}"));
            }
        }

        assert_eq!(
            answers,
            [
                r#"AliveRows by a builder: ["meta","oak"], "not-found""#,
                r#"AliveRows by a command: ["meta","oak"], "not-found""#,
                r#"Children by a builder: [], "not-found""#,
                r#"Children by a command: [], "not-found""#,
                r#"OakThenElm by a builder: ["oak"], "not-found""#,
                r#"OakThenElm by a command: ["oak"], "not-found""#,
            ]
        );
    })
    .await;
}

// Before one statement of his call she closes her tree and plants a yew, and before the next she fells it and opens the
// tree again: for every statement of every way, and each time another yew. Evidence that names one alive holds while it
// stands, so the undo comes to the board its call made, which is gone: `record-changed`.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn what_stood_in_a_tree_only_while_it_was_closed_is_told_to_nobody_though_it_is_open_again() {
    with_database("guarded_reopened", async |options, _| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let quiet = Arc::new(Watch::default());
        let janes = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &quiet,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let janes = janes.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let by_server = Origin::Server { request: None };
        let does = async |act: Act, tree: &str| {
            let done = janes.admit(&jane, &act.origin(tree), &act.intent(tree)).await.unwrap();
            assert_eq!(answered(&done), "ok");
        };
        let writes = async |yew: &str, life: &str, tree: &str| {
            let yew = json(&format!(
                r#"{{"scope": "tree/{tree}", "d": [{{"t": "tag", "id": "{yew}", "born": "4000:0:r_bbbbbbbbbbbb", "life": {life}}}]}}"#
            ));
            let done = janes.admit(&jane, &by_server, &yew).await.unwrap();
            assert_eq!(answered(&done), "ok");
        };
        let alive = r#"["alive", "4000:0:r_bbbbbbbbbbbb"]"#;
        let dead = r#"["dead", "6000:0:r_bbbbbbbbbbbb"]"#;

        let mut answers = Vec::new();
        let ways = [
            Way::Builder,
            Way::CommandInTheOverlay,
            Way::OverlayTarget,
            Way::Evidence,
        ];
        for (kind, way) in ways.into_iter().enumerate() {
            let tree = format!("b_e{kind}000000");
            does(Act::Create, &tree).await;
            does(Act::Open, &tree).await;

            let mark = json(&format!(
                r#"{{"scope": "self/overlay/{tree}", "d": [{{"t": "mark", "id": "oak", "f": {{"done": [true, "5000:0:r_aaaaaaaaaaaa"]}}}}]}}"#
            ));
            let by_his_phone = johns_phone(kind as u64 + 1);
            let marked = janes.admit(&john, &by_his_phone, &mark).await.unwrap();
            assert_eq!(answered(&marked), "ok");

            let watch = Arc::new(Watch::default());
            let reading = Reading::new(Read::AliveRows, &tree, &watch);
            let reading = match way {
                Way::CommandInTheOverlay => reading.commanded_in_the_overlay(),
                Way::Builder | Way::OverlayTarget | Way::Evidence => reading,
            };
            let johns = ProbeEngine::beside(
                options.clone(),
                PgPoolOptions::new(),
                now,
                &watch,
                reading.clone().binding(),
                TokioRuntime::new(),
            );
            let johns = johns.await.unwrap();
            let commands = async |scope: &str| {
                let copy = json(&format!(
                    r#"{{"scope": "{scope}", "cmd": {{"name": "probe.copy", "args": {{"src": "b_0000000b", "dst": "b_0000000a"}}}}}}"#
                ));
                told(&johns.admit(&john, &by_server, &copy).await.unwrap().to_json())
            };
            let asks = async |yew: &str| match way {
                Way::Builder => {
                    let reads = InOrder::new(reading.clone());
                    let args = json("{}");
                    let called = johns.engine().call(&john, None, "read", &args, &reads).await;
                    told(&called.unwrap().to_json())
                }
                Way::CommandInTheOverlay => commands(&format!("self/overlay/{tree}")).await,
                Way::OverlayTarget => commands("self/probe").await,
                Way::Evidence => {
                    let unbranch = json(&format!(
                        r#"{{"scope": "self/probe", "cmd": {{"name": "probe.unbranch", "args": {{
                            "input": {{"parent": "b_00000004", "child": "b_0000000b", "title": "Plan"}},
                            "evidence": {{"expectedEpoch": "ep-1",
                                "ownedFields": [{{"target": {{"scope": "tree/{tree}", "t": "tag", "id": "{yew}", "slot": {{"kind": "life"}}}},
                                    "version": {{"kind": "stamp", "stamp": "4000:0:r_bbbbbbbbbbbb"}}}}],
                                "unchangedCreatedRecords": [{{"record": {{"scope": "self/probe", "t": "board", "id": "b_0000000b"}}, "rowSeq": 1,
                                    "footprint": [{{"slot": {{"kind": "born"}}, "version": {{"kind": "stamp", "stamp": "1000:0:srv"}}}}]}}],
                                "unchangedCreatedScopes": [{{"scope": "tree/b_0000000b", "seq": 2}}]}}}}}}}}"#
                    ));
                    answered(&johns.admit(&john, &by_server, &unbranch).await.unwrap())
                }
            };

            writes("yew00", alive, &tree).await;
            watch.clear();
            let while_it_stood = asks("yew00").await;
            let calls = watch.calls();
            writes("yew00", dead, &tree).await;

            let mut once_felled = BTreeSet::new();
            for (nth, at) in calls.iter().copied().enumerate() {
                let yew = format!("yew{:02}", nth + 1);
                let passes = calls[..nth].iter().filter(|call| **call == at).count();
                let before_this = Arc::new(Mutex::new(()));
                let this_held = Arc::clone(&before_this).lock_owned().await;
                watch.pause_after(passes, at, before_this);

                let mut johns_call = pin!(asks(&yew));
                tokio::select! {
                    told = &mut johns_call => panic!("{way:?} never came to {at}: {told}"),
                    () = watch.reach_pause() => {}
                }
                does(Act::Close, &tree).await;
                writes(&yew, alive, &tree).await;

                let before_next = Arc::new(Mutex::new(()));
                let next_held = Arc::clone(&before_next).lock_owned().await;
                watch.pause_next(before_next);
                drop(this_held);

                let ended = tokio::select! {
                    told = &mut johns_call => Some(told),
                    () = watch.reach_pause() => None,
                };
                writes(&yew, dead, &tree).await;
                does(Act::Open, &tree).await;

                drop(next_held);
                let told = match ended {
                    Some(told) => told,
                    None => johns_call.await,
                };
                once_felled.insert(told);
            }
            let once_felled = once_felled.into_iter().collect::<Vec<String>>().join(" or ");
            answers.push(format!("{way:?}: {while_it_stood} while it stood, {once_felled} since"));
        }

        assert_eq!(
            answers,
            [
                r#"Builder: ["meta","yew00"] while it stood, "not-found" or ["meta"] since"#,
                r#"CommandInTheOverlay: ["meta","yew00"] while it stood, "not-found" or ["meta"] since"#,
                r#"OverlayTarget: ["meta","yew00"] while it stood, "not-found" or ["meta"] since"#,
                "Evidence: ok record-changed while it stood, ok version-changed since",
            ]
        );
    })
    .await;
}

// She fells the oak and plants an elm between his reads; the closing read sees her tree move, so he tells the elm.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_reads_of_an_unlocked_tree_answer_as_of_one_moment_though_its_owner_writes_between() {
    with_database("guarded_moment", async |options, _| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let quiet = Arc::new(Watch::default());
        let janes = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &quiet,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let janes = janes.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let by_server = Origin::Server { request: None };
        let args = json("{}");

        let mut answers = Vec::new();
        for (nth, way) in ["through his overlay", "in his overlay", "by its name"].into_iter().enumerate() {
            let tree = format!("b_f{nth}000000");
            let planted = [Act::Create, Act::PlantOak, Act::Open];
            for act in planted {
                let done = janes.admit(&jane, &act.origin(&tree), &act.intent(&tree)).await.unwrap();
                assert_eq!(answered(&done), "ok");
            }

            let watch = Arc::new(Watch::default());
            let reading = Reading::new(Read::OakThenElm, &tree, &watch);
            let reading = match way {
                "through his overlay" => reading,
                "in his overlay" => reading.commanded_in_the_overlay(),
                "by its name" => reading.naming_the_tree(),
                unknown => unreachable!("no way {unknown}"),
            };
            let johns = ProbeEngine::beside(
                options.clone(),
                PgPoolOptions::new(),
                now,
                &watch,
                reading.clone().binding(),
                TokioRuntime::new(),
            );
            let johns = johns.await.unwrap();

            let valve = Arc::new(Mutex::new(()));
            let held = Arc::clone(&valve).lock_owned().await;
            watch.pause("its last read", valve);
            let johns_call = async {
                if way == "in his overlay" {
                    let copy = json(&format!(
                        r#"{{"scope": "self/overlay/{tree}", "cmd": {{"name": "probe.copy", "args": {{"src": "b_0000000b", "dst": "b_0000000a"}}}}}}"#
                    ));
                    return told(&johns.admit(&john, &by_server, &copy).await.unwrap().to_json());
                }
                let reads = InOrder::new(reading.clone());
                let called = johns.engine().call(&john, None, "read", &args, &reads).await;
                told(&called.unwrap().to_json())
            };
            let swap = json(&format!(
                r#"{{"scope": "tree/{tree}", "d": [
                    {{"t": "tag", "id": "oak", "born": "1000:0:r_bbbbbbbbbbbb", "life": ["dead", "5000:0:r_bbbbbbbbbbbb"]}},
                    {{"t": "tag", "id": "elm", "born": "5000:0:r_bbbbbbbbbbbb", "life": ["alive", "5000:0:r_bbbbbbbbbbbb"],
                      "f": {{"label": ["Janes elm", "5000:0:r_bbbbbbbbbbbb"]}}}}]}}"#
            ));
            let janes_swap = async {
                watch.reach_pause().await;
                let swapped = janes.admit(&jane, &by_server, &swap).await.unwrap();
                drop(held);
                answered(&swapped)
            };
            let (johns_answer, janes_answer) = tokio::join!(johns_call, janes_swap);

            assert_eq!(janes_answer, "ok");
            answers.push(format!("{way}: {johns_answer}"));
        }

        assert_eq!(
            answers,
            [
                r#"through his overlay: ["elm"]"#,
                r#"in his overlay: ["elm"]"#,
                r#"by its name: ["elm"]"#,
            ]
        );
    })
    .await;
}

// He reads oak and then elm, and between the two she writes both, whose rows her admission locks elm first.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_owners_write_passes_a_stranger_between_two_reads_of_her_tree_through_his_overlay() {
    with_database("guarded_rows", async |options, pool| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let quiet = Arc::new(Watch::default());
        let janes = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &quiet,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let janes = janes.await.unwrap();

        let watch = Arc::new(Watch::default());
        let reading = Reading::new(Read::OakThenElm, "b_00000003", &watch);
        let johns = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            now,
            &watch,
            reading.clone().binding(),
            TokioRuntime::new(),
        );
        let johns = johns.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let by_server = Origin::Server { request: None };
        let tag = |tag: &str, stamp: &str| {
            format!(
                r#"{{"t": "tag", "id": "{tag}", "born": "1000:0:r_bbbbbbbbbbbb", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"],
                    "f": {{"label": ["Janes {tag}", "{stamp}"]}}}}"#
            )
        };
        let tags = |stamp: &str| {
            let tags = [tag("elm", stamp), tag("oak", stamp)].join(", ");
            json(&format!(r#"{{"scope": "tree/b_00000003", "d": [{tags}]}}"#))
        };
        let planted = janes.admit(&jane, &by_server, &tags("1000:0:r_bbbbbbbbbbbb")).await;
        assert_eq!(answered(&planted.unwrap()), "ok");

        let valve = Arc::new(Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        watch.pause("its last read", valve);
        let reads = InOrder::new(reading);
        let args = json("{}");
        let johns_call = johns.engine().call(&john, None, "read", &args, &reads);
        let relabels = tags("5000:0:r_bbbbbbbbbbbb");
        let janes_push = async {
            watch.reach_pause().await;
            let mut push = pin!(janes.admit(&jane, &by_server, &relabels));
            tokio::select! {
                biased;
                answer = &mut push => (answer, "at once"),
                () = let_go_at_a_lock_wait(&pool, &["advisory"], held) => (push.await, "after a wait for a lock"),
            }
        };
        let (johns_answer, (janes_answer, when)) = tokio::join!(johns_call, janes_push);

        assert_eq!(told(&johns_answer.unwrap().to_json()), r#"["oak","elm"]"#);
        assert_eq!(answered(&janes_answer.unwrap()), "ok");
        assert_eq!(when, "at once");
    })
    .await;
}
