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
use crate::strangers::answered;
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

// Copies the head of a tree it reads alone into a card of John's, its first build waiting for Jane's write.
#[derive(Clone)]
struct HeadCopy<'i> {
    scope: ScopeRef,
    trees: [TreeId; 1],
    interleaved: &'i Interleaved,
}

impl<'i> HeadCopy<'i> {
    fn new(tree: &str, interleaved: &'i Interleaved) -> Self {
        Self {
            scope: ScopeRef::new("self/probe").unwrap(),
            trees: [TreeId::new(tree).unwrap()],
            interleaved,
        }
    }
}

impl<T> IntentBuilder<T> for HeadCopy<'_> {
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &self.trees,
            own: &[],
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        let [tree] = &self.trees;
        let tree = locked.readable(tree)?;
        let Some(seq) = locked.head(&tree).map(|head| head.seq().get()) else {
            unreachable!("a readable tree has a head");
        };

        if self.interleaved.asked.fetch_add(1, Ordering::SeqCst) == 0 {
            self.interleaved.read.notify_one();
            self.interleaved.written.notified().await;
        }

        let card = format!(
            r#"{{"t": "card", "id": "card0001", "born": null, "life": ["alive", null],
                "f": {{"title": ["Oak at {seq}", null]}}}}"#
        );
        Ok(Built::Deltas(BuiltDeltas::new(vec![json(&card)])))
    }
}

// Tags John's tree 4 as planned on his product scope's head, declining where that scope moved since the plan read it.
#[derive(Clone)]
struct PinnedTag<'a> {
    scope: ScopeRef,
    own: [ScopeKey; 1],
    planned: Seq,
    asked: &'a AtomicUsize,
}

impl<'a> PinnedTag<'a> {
    fn new(planned: Seq, asked: &'a AtomicUsize) -> Self {
        Self {
            scope: ScopeRef::new("tree/b_00000004").unwrap(),
            own: [ScopeKey::parse("acct:John Doe/probe").unwrap()],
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

        let [planned_on] = &self.own;
        let planned_on = locked.declared(planned_on)?;
        if locked.head(&planned_on).map(ScopeHead::seq) != Some(self.planned) {
            let scopes = vec![planned_on.key().clone()];
            return Err(RuleError::Store(StoreFault::Transient(
                TransientCause::Moved { scopes },
            )));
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
        Err(CallError::Transient(StoreFault::Transient(TransientCause::Moved { scopes }))) => {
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

fn relabel_janes_oak() -> Json {
    json(
        r#"{"scope": "tree/b_00000003", "d": [{"t": "tag", "id": "oak", "born": "1000:0:r_bbbbbbbbbbbb",
            "f": {"label": ["Oak 1", null]}}]}"#,
    )
}

// Jane relabels her tree 3 from another process after John's builder read its head alone: his admission is made again.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_head_read_alone_that_another_account_moves_before_the_commit_is_read_again() {
    with_database("head_read_alone", async |options, _| {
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
        let server = Origin::Server { request: None };
        let args = json("{}");

        let interleaved = Interleaved::default();
        let copy = InOrder::new(HeadCopy::new("b_00000003", &interleaved));

        let copied = johns.engine().call(&john, None, "copy", &args, &copy);
        let relabelled = async {
            interleaved.read.notified().await;
            let relabelled = janes.admit(&jane, &server, &relabel_janes_oak()).await;
            interleaved.written.notify_one();
            relabelled
        };
        let (copied, relabelled) = tokio::join!(copied, relabelled);

        let titles = johns_titles(&johns.dumped().await.unwrap());

        assert_eq!(
            [answer(copied), answered(&relabelled.unwrap())],
            [r#"{"s":"ok","seq":2}"#, "ok"]
        );
        assert_eq!(titles, ["Oak at 3"]);
        assert_eq!(interleaved.asked(), 2);
    })
    .await;
}

// In memory Jane's commit lands first, so John's loses at his commit and his resend reads her tree anew.
#[tokio::test(flavor = "current_thread")]
async fn a_head_read_alone_that_another_account_moves_before_the_commit_never_commits_in_memory() {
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
    let server = Origin::Server { request: None };
    let args = json("{}");

    let interleaved = Interleaved::default();
    let copy = InOrder::new(HeadCopy::new("b_00000003", &interleaved));

    let copied = engine.engine().call(&john, None, "copy", &args, &copy);
    let relabelled = async {
        interleaved.read.notified().await;
        let relabelled = engine.admit(&jane, &server, &relabel_janes_oak()).await;
        interleaved.written.notify_one();
        relabelled
    };
    let (copied, relabelled) = tokio::join!(copied, relabelled);
    let resent = engine.engine().call(&john, None, "copy", &args, &copy).await;

    let titles = johns_titles(&engine.dumped().unwrap());

    assert_eq!(
        [
            answer(copied),
            answered(&relabelled.unwrap()),
            answer(resent)
        ],
        [
            "an admit of the call failed, and those before it stand: transient serialization failure (memory: a \
             transaction begun at commit 0 met commit 1)",
            "ok",
            r#"{"s":"ok","seq":2}"#
        ]
    );
    assert_eq!(titles, ["Oak at 3"]);
    assert_eq!(interleaved.asked(), 2);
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

    let pinned = InOrder::new(PinnedTag::new(planned, &asked));
    let declined = engine.engine().call(&john, None, "tag", &args, &pinned).await;

    let planned_again = plan().await;
    let pinned_again = InOrder::new(PinnedTag::new(planned_again, &asked));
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
