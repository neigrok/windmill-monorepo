use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ScopeKey, ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::seq::Seq;
use sync_probe::binding::ProbeBinding;
use sync_server::admission::result::Admitted;
use sync_server::errors::{CallError, RuleError, StoreFault, TransientCause};
use sync_server::ports::call::{Built, BuiltDeltas, InOrder, Initial, IntentBuilder};
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{Commands, Elsewhere, Locked, Origin, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::{ReadTransaction, ScopeHead, Store};
use sync_server::runtimes::{InlineRuntime, TokioRuntime};
use tokio::sync::Notify;

use crate::ProbeEngine;
use crate::calls::canonical;
use crate::database::with_database;
use crate::reads::four_trees;
use crate::strangers::{Act, answered};
use crate::watched::{Watch, WatchedProductStorage};

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

// Where a builder's first build waits, once it has read, for the test's other write to land.
#[derive(Default)]
struct Interleaved {
    asked: AtomicUsize,
    read: Notify,
    written: Notify,
}

impl Interleaved {
    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

// What a builder reads of Jane's tree 3 alone before it writes John's card: its head, whether he reads it, or his overlay.
#[derive(Clone, Copy)]
enum Reads {
    TreeHead,
    Readable,
    OverlayHead,
}

// Writes John's card from what it read of Jane's tree 3, its first build waiting for Jane's write.
#[derive(Clone)]
struct RacedCard<'i> {
    scope: ScopeRef,
    trees: Vec<TreeId>,
    own: Vec<ScopeRef>,
    reads: Reads,
    interleaved: &'i Interleaved,
}

impl<'i> RacedCard<'i> {
    fn new(reads: Reads, interleaved: &'i Interleaved) -> Self {
        let janes_tree = TreeId::new("b_00000003").unwrap();
        let (trees, own) = match reads {
            Reads::TreeHead | Reads::Readable => (vec![janes_tree], Vec::new()),
            Reads::OverlayHead => (Vec::new(), vec![ScopeRef::Overlay(janes_tree)]),
        };
        Self {
            scope: ScopeRef::new("self/probe").unwrap(),
            trees,
            own,
            reads,
            interleaved,
        }
    }
}

impl<T> IntentBuilder<T> for RacedCard<'_> {
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &self.trees,
            own: &self.own,
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        let first = self.interleaved.asked.fetch_add(1, Ordering::SeqCst) == 0;

        let title = match self.reads {
            Reads::TreeHead => match locked.readable(&self.trees[0]) {
                Ok(tree) => {
                    let Some(seq) = locked.head(&tree).map(|head| head.seq().get()) else {
                        unreachable!("a readable tree has a head");
                    };
                    Ok(format!("Oak at {seq}"))
                }
                Err(error) => Err(error),
            },
            Reads::Readable => locked.readable(&self.trees[0]).map(|_| "Oak seen".to_string()),
            Reads::OverlayHead => match locked.named_own(&self.own[0]) {
                Ok(overlay) if locked.head(&overlay).is_some_and(ScopeHead::is_alive) => {
                    Ok("Alive".to_string())
                }
                Ok(overlay) => {
                    let scopes = vec![overlay.key().clone()];
                    let declined = TransientCause::Declined { scopes };
                    Err(RuleError::Store(StoreFault::Transient(declined)))
                }
                Err(fault) => Err(fault.into()),
            },
        };

        // Jane acts once he has read, whatever he read, so a build that ends early never leaves her waiting.
        if first {
            self.interleaved.read.notify_one();
            self.interleaved.written.notified().await;
        }
        let title = title?;

        let card = format!(
            r#"{{"t": "card", "id": "card0001", "born": null, "life": ["alive", null],
                "f": {{"title": ["{title}", null]}}}}"#
        );
        Ok(Built::Deltas(BuiltDeltas::new(vec![json(&card)])))
    }
}

// Tags John's tree 4 as planned on the head of his scopes it names, declining where one moved since the plan read it.
#[derive(Clone)]
struct PinnedTag<'a> {
    scope: ScopeRef,
    own: Vec<ScopeRef>,
    planned: Seq,
    asked: &'a AtomicUsize,
}

impl<'a> PinnedTag<'a> {
    fn new(own: &[&str], planned: Seq, asked: &'a AtomicUsize) -> Self {
        Self {
            scope: ScopeRef::new("tree/b_00000004").unwrap(),
            own: own.iter().map(|scope| ScopeRef::new(scope).unwrap()).collect(),
            planned,
            asked,
        }
    }
}

impl<T> IntentBuilder<T> for PinnedTag<'_> {
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &[],
            own: &self.own,
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        self.asked.fetch_add(1, Ordering::SeqCst);

        for own in &self.own {
            let planned_on = locked.named_own(own)?;
            if locked.head(&planned_on).map(ScopeHead::seq) != Some(self.planned) {
                let scopes = vec![planned_on.key().clone()];
                let declined = TransientCause::Declined { scopes };
                return Err(RuleError::Store(StoreFault::Transient(declined)));
            }
        }

        let tag = r#"{"t": "tag", "id": "tag00001", "born": null, "life": ["alive", null],
            "f": {"label": ["Elm", null]}}"#;
        Ok(Built::Deltas(BuiltDeltas::new(vec![json(tag)])))
    }
}

// A call's answer, or the scopes its builder declined on, or its failure as its words name it.
fn answer(called: Result<Admitted, CallError>) -> String {
    match called {
        Ok(admitted) => Canonical::new(&admitted.to_json()).as_str().to_string(),
        Err(CallError::Transient(StoreFault::Transient(TransientCause::Declined { scopes }))) => {
            let scopes: Vec<&str> = scopes.iter().map(ScopeKey::as_str).collect();
            format!("declined on {}", scopes.join(", "))
        }
        Err(error) => error.to_string(),
    }
}

// The titles of John's cards as a dumped state holds them.
fn johns_titles(state: &str) -> Vec<String> {
    let state = json(state);
    let rows = state.get("rows").and_then(|rows| rows.get("acct:John Doe/probe"));
    let rows = rows.and_then(Json::as_array).unwrap_or_default();

    let titles = rows.iter().filter_map(|row| row.get("f")?.get("title")?.as_array()?.first());
    titles.filter_map(Json::as_str).map(str::to_owned).collect()
}

// John's card call, Jane's act on her tree 3 from another process once his builder read, and his titles after.
async fn raced_in_postgres(
    name: &str,
    reads: Reads,
    act: Act,
) -> (String, String, Vec<String>, usize) {
    let mut raced = None;
    with_database(name, async |options, _| {
        let now = EpochMs::new(1_000_000).unwrap();
        let state = four_trees();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let watch = Arc::new(Watch::default());
        let johns = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &watch,
            binding(),
            TokioRuntime::new(),
        );
        let johns = johns.await.unwrap();
        let pool = PgPoolOptions::new();
        let janes = ProbeEngine::beside(options, pool, now, &watch, binding(), TokioRuntime::new());
        let janes = janes.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let args = json("{}");

        let interleaved = Interleaved::default();
        let card = InOrder::new(RacedCard::new(reads, &interleaved));
        let called = johns.engine().call(&john, None, "card", &args, &card);
        let acted = async {
            interleaved.read.notified().await;
            let origin = act.origin("b_00000003");
            let intent = act.intent("b_00000003");
            let acted = janes.admit(&jane, &origin, &intent).await;
            interleaved.written.notify_one();
            acted
        };
        let (called, acted) = tokio::join!(called, acted);

        let titles = johns_titles(&johns.dumped().await.unwrap());
        raced = Some((
            answer(called),
            answered(&acted.unwrap()),
            titles,
            interleaved.asked(),
        ));
    })
    .await;
    raced.unwrap()
}

// The same in one engine: Jane's commit lands first, so John's loses at his and he sends it again.
async fn raced_in_memory(reads: Reads, act: Act) -> (Vec<String>, Vec<String>, usize) {
    let engine = ProbeEngine::new(
        &four_trees(),
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let jane = AccountId::new("Jane Doe").unwrap();
    let args = json("{}");

    let interleaved = Interleaved::default();
    let card = InOrder::new(RacedCard::new(reads, &interleaved));
    let called = engine.engine().call(&john, None, "card", &args, &card);
    let acted = async {
        interleaved.read.notified().await;
        let origin = act.origin("b_00000003");
        let intent = act.intent("b_00000003");
        let acted = engine.admit(&jane, &origin, &intent).await;
        interleaved.written.notify_one();
        acted
    };
    let (called, acted) = tokio::join!(called, acted);
    let resent = engine.engine().call(&john, None, "card", &args, &card).await;

    let titles = johns_titles(&engine.dumped().unwrap());
    let answers = vec![answer(called), answered(&acted.unwrap()), answer(resent)];
    (answers, titles, interleaved.asked())
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_head_read_alone_that_another_account_moves_before_the_commit_is_read_again() {
    let renamed = raced_in_postgres("head_read_alone", Reads::TreeHead, Act::Rename).await;

    assert_eq!(
        renamed,
        (
            r#"{"s":"ok","seq":2}"#.to_string(),
            "ok".to_string(),
            vec!["Oak at 3".to_string()],
            2
        )
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_tree_judged_readable_that_its_owner_closes_or_kills_before_the_commit_is_judged_again() {
    let closed = raced_in_postgres("readable_closed", Reads::Readable, Act::Close).await;
    let killed = raced_in_postgres("readable_killed", Reads::Readable, Act::Delete).await;

    let refused = (
        r#"{"code":"not-found","s":"refused"}"#.to_string(),
        "ok".to_string(),
        Vec::new(),
        2,
    );
    assert_eq!([closed, killed], [refused.clone(), refused]);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn his_overlay_read_alone_dies_with_her_tree_and_his_builder_declines_when_his_admission_is_made_again()
 {
    let killed = raced_in_postgres("own_overlay_killed", Reads::OverlayHead, Act::Delete).await;

    assert_eq!(
        killed,
        (
            "declined on acct:John Doe/overlay/b_00000003".to_string(),
            "ok".to_string(),
            Vec::new(),
            2
        )
    );
}

// A kill waits on his gate in one engine, as his overlay dies with her tree: only two processes race it.
#[tokio::test(flavor = "current_thread")]
async fn what_another_account_renames_or_closes_under_a_head_or_readable_read_alone_never_commits_in_memory()
 {
    let renamed = raced_in_memory(Reads::TreeHead, Act::Rename).await;
    let closed = raced_in_memory(Reads::Readable, Act::Close).await;

    let lost = "an admit of the call failed, and those before it stand: transient serialization failure \
                (memory: a transaction begun at commit 0 met commit 1)";
    let refused = r#"{"code":"not-found","s":"refused"}"#;
    assert_eq!(
        [renamed, closed].map(|(answers, titles, asked)| (answers.join(" | "), titles, asked)),
        [
            (
                format!(r#"{lost} | ok | {{"s":"ok","seq":2}}"#),
                vec!["Oak at 3".to_string()],
                2
            ),
            (format!("{lost} | ok | {refused}"), Vec::new(), 2),
        ]
    );
}

// The calls an edit of John's own tree 4 makes, pinned on his scopes that no other account moves, and on one it may.
#[tokio::test(flavor = "current_thread")]
async fn a_builder_pinned_on_his_own_scopes_pays_a_closing_read_only_for_his_overlay_of_anothers_tree()
 {
    let mut calls = Vec::new();
    for own in [
        vec![],
        vec!["self/probe", "self/overlay/b_00000004"],
        vec!["self/probe", "self/overlay/b_00000003"],
    ] {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::new(
            &four_trees(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            InlineRuntime::new(),
        )
        .unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let args = json("{}");
        let asked = AtomicUsize::new(0);

        let pinned = InOrder::new(PinnedTag::new(&own, Seq::new(1).unwrap(), &asked));
        let tagged = engine.engine().call(&john, None, "tag", &args, &pinned).await;
        calls.push((answer(tagged), watch.calls().join(", ")));
    }

    let unread = "write, scopes.find, scopes.lock, rows.lock, product.write, commit";
    let read_again =
        "write, scopes.find, scopes.lock, rows.lock, product.write, scopes.find, commit";
    let tagged = r#"{"s":"ok","seq":3}"#;
    assert_eq!(
        calls,
        [
            (tagged.to_string(), unread.to_string()),
            (tagged.to_string(), unread.to_string()),
            (tagged.to_string(), read_again.to_string()),
        ]
    );
}

// John plans a tag of his tree 4 on his product scope's head, his card moves it before the call, and he plans again.
async fn planned_on_his_scope<S, R, C, I, E, P, Rt>(
    engine: &ProbeEngine<S, R, C, I, E, P, Rt>,
) -> (Vec<String>, usize)
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    let john = AccountId::new("John Doe").unwrap();
    let server = Origin::Server { request: None };
    let args = json("{}");
    let asked = AtomicUsize::new(0);

    let johns_scope = [ScopeKey::parse("acct:John Doe/probe").unwrap()];
    let plan = async || {
        let mut read = engine.engine().store().read().await.unwrap();
        let heads = read.find_scopes(&johns_scope).await.unwrap();
        heads.first().map_or(Seq::ZERO, ScopeHead::seq)
    };

    let planned = plan().await;
    let card = json(
        r#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null, "life": ["alive", null],
            "f": {"title": ["Big task", null]}}]}"#,
    );
    let carded = engine.admit(&john, &server, &card).await.unwrap();

    let pinned = InOrder::new(PinnedTag::new(&["self/probe"], planned, &asked));
    let declined = engine.engine().call(&john, None, "tag", &args, &pinned).await;

    let planned_again = plan().await;
    let pinned_again = InOrder::new(PinnedTag::new(&["self/probe"], planned_again, &asked));
    let landed = engine.engine().call(&john, None, "tag", &args, &pinned_again).await;

    let answers = vec![answered(&carded), answer(declined), answer(landed)];
    (answers, asked.load(Ordering::SeqCst))
}

#[tokio::test(flavor = "current_thread")]
async fn a_builder_declines_on_its_callers_own_scope_moved_since_its_plan_and_lands_on_the_plan_made_again()
 {
    let engine = ProbeEngine::new(
        &four_trees(),
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();

    let (answers, asked) = planned_on_his_scope(&engine).await;

    assert_eq!(
        answers,
        [
            "ok",
            "declined on acct:John Doe/probe",
            r#"{"s":"ok","seq":3}"#
        ]
    );
    assert_eq!(asked, 2);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_builder_pinned_to_its_callers_own_scope_declines_and_lands_in_postgres_as_in_memory() {
    with_database("head_read_own", async |options, _| {
        let now = EpochMs::new(1_000_000).unwrap();
        let state = four_trees();
        let watch = Arc::new(Watch::default());
        let in_memory = ProbeEngine::new(
            &state,
            now,
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            InlineRuntime::new(),
        )
        .unwrap();
        let in_postgres = ProbeEngine::in_postgres(
            options,
            &state,
            now,
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            InlineRuntime::new(),
        );
        let in_postgres = in_postgres.await.unwrap();

        let from_memory = planned_on_his_scope(&in_memory).await;
        let from_postgres = planned_on_his_scope(&in_postgres).await;

        assert_eq!(from_postgres, from_memory);
        assert_eq!(
            canonical(&in_postgres.dumped().await.unwrap()),
            canonical(&in_memory.dumped().unwrap())
        );
    })
    .await;
}
