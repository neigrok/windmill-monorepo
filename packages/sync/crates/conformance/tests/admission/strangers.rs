use std::collections::{BTreeMap, BTreeSet};
use std::pin::pin;
use std::slice;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, RecordKey, ReplicaId, ScopeKey, ScopePlace};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::result::Admitted;
use sync_server::errors::{RuleError, StoreFault};
use sync_server::ports::product::{
    self, Binding, Declared, Discovery, Effects, Elsewhere, HiddenOwners, IntentView, Locked,
    NothingElsewhere, Origin, ResolvedPart, RevisionsKept, Rules, ServerDelta,
};
use sync_server::runtimes::{InlineRuntime, TokioRuntime};
use tokio::sync::Mutex;

use crate::commands::let_go_at_a_lock_wait;
use crate::database::with_database;
use crate::reads::four_trees;
use crate::watched::Watch;
use crate::{ProbeEngine, finished};

// A product that hides Jane from John, and nobody from anybody else.
struct HidingJane;

impl ResolvedPart for HidingJane {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Elsewhere<T> for HidingJane {
    async fn held<L: Locked<T>>(
        &self,
        _keys: &[RecordKey],
        _locked: &mut L,
    ) -> Result<Vec<RecordKey>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_hidden_owners(
        &self,
        account: &AccountId,
        owners: &BTreeSet<AccountId>,
        _storage: &mut T,
    ) -> Result<HiddenOwners, StoreFault> {
        let is_john = account.as_str() == "John Doe";
        let hidden = owners.iter().filter(|owner| is_john && owner.as_str() == "Jane Doe");
        Ok(HiddenOwners::new(hidden.cloned().collect()))
    }
}

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

pub(crate) fn johns_phone(n: u64) -> Origin {
    Origin::Replica {
        replica: ReplicaId::new(&format!("rp_{}", "a".repeat(32))).unwrap(),
        n: IntentNumber::new(n).unwrap(),
    }
}

// John's every way to name `tree`, the k-th time he does: each writes anew where he may write.
fn johns_calls(tree: &str, k: u64) -> [(&'static str, Json); 6] {
    let stamp = format!("{}:0:r_aaaaaaaaaaaa", 5_000 + k);
    let fresh = format!("b_a{k:07x}");
    let undo = |parent: &str, evidence: &str| {
        json(&format!(
            r#"{{"scope": "self/probe", "cmd": {{"name": "probe.unbranch", "args": {{
                "input": {{"parent": "{parent}", "child": "{fresh}", "title": "Plan"}},
                "evidence": {{"expectedEpoch": "ep-1",
                    "ownedFields": [{{"target": {{"scope": "tree/{evidence}", "t": "tag", "id": "oak", "slot": {{"kind": "born"}}}},
                        "version": {{"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}}}],
                    "unchangedCreatedRecords": [{{"record": {{"scope": "self/probe", "t": "board", "id": "{fresh}"}}, "rowSeq": 1,
                        "footprint": [{{"slot": {{"kind": "born"}}, "version": {{"kind": "stamp", "stamp": "1000:0:srv"}}}}]}}],
                    "unchangedCreatedScopes": [{{"scope": "tree/{fresh}", "seq": 2}}]}}}}}}}}"#
        ))
    };

    [
        (
            "a push",
            json(&format!(
                r#"{{"scope": "tree/{tree}", "d": [{{"t": "tag", "id": "oak", "born": "1000:0:r_bbbbbbbbbbbb",
                    "f": {{"label": ["Johns oak {k}", "{stamp}"]}}}}]}}"#
            )),
        ),
        (
            "a push to his overlay",
            json(&format!(
                r#"{{"scope": "self/overlay/{tree}", "d": [{{"t": "mark", "id": "oak", "f": {{"done": [true, "{stamp}"]}}}}]}}"#
            )),
        ),
        (
            "a copy",
            json(&format!(
                r#"{{"scope": "self/probe", "cmd": {{"name": "probe.copy", "args": {{"src": "{tree}", "dst": "{fresh}"}}}}}}"#
            )),
        ),
        (
            "a branch",
            json(&format!(
                r#"{{"scope": "self/probe", "cmd": {{"name": "probe.branch", "args": {{
                    "parent": "{tree}", "child": "{fresh}", "title": "Johns {k}"}}}}}}"#
            )),
        ),
        ("an undo into it", undo(tree, "b_00000004")),
        ("an undo that read it", undo("b_00000004", tree)),
    ]
}

// Her tag, relabelled the k-th time.
fn relabel(tree: &str, k: u64) -> Json {
    json(&format!(
        r#"{{"scope": "tree/{tree}", "d": [{{"t": "tag", "id": "oak", "born": "1000:0:r_bbbbbbbbbbbb", "f": {{"label": ["Oak {k}", null]}}}}]}}"#
    ))
}

// The code an answer carries, `ok` with what an inverse says of each operation, and whether it was stored.
pub(crate) fn answered(admitted: &Admitted) -> String {
    let stored = match admitted {
        Admitted::Answered(_) => "",
        Admitted::Stored(_) => "stored ",
    };
    let result = admitted.to_json();
    if let Some(code) = result.get("code") {
        return format!("{stored}{}", code.as_str().unwrap());
    }

    let command = result.get("detail").and_then(|detail| detail.get("command"));
    let inverse = command.and_then(|command| command.get("inverse"));
    let outcomes = inverse.and_then(|inverse| inverse.get("outcomes")).and_then(Json::as_array);
    let codes = outcomes.unwrap_or_default().iter().map(|outcome| {
        let skipped = outcome.get("code").and_then(Json::as_str);
        format!(
            " {}",
            skipped.or(outcome.get("s").and_then(Json::as_str)).unwrap()
        )
    });
    format!("{stored}ok{}", codes.collect::<String>())
}

#[test]
fn a_hidden_owners_open_tree_answers_each_way_to_name_it_as_no_tree_does_and_another_reader_as_before()
 {
    let probe = ProbeBinding::new().unwrap();
    let registry = Arc::clone(probe.registry());
    let binding = Binding::new(
        Arc::clone(&registry),
        ProbeRules::new(&registry).unwrap(),
        ProbeCommands::new(&registry).unwrap(),
        ProbeInverses::new(&registry).unwrap(),
        HidingJane,
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Latest(1),
    );
    let engine = ProbeEngine::new(
        &four_trees(),
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        binding.unwrap(),
        InlineRuntime::new(),
    );
    let engine = engine.unwrap();

    let mut k = 0;
    let [of_no_tree, of_a_hidden_owners, to_another_reader] = [
        ("John Doe", "a", "b_00000009"),
        ("John Doe", "b", "b_00000003"),
        ("Jim Doe", "c", "b_00000003"),
    ]
    .map(|(caller, phone, tree)| {
        let caller = AccountId::new(caller).unwrap();
        let replica = ReplicaId::new(&format!("rp_{}", phone.repeat(32))).unwrap();
        let answers = (0..6).map(|kind| {
            k += 1;
            let n = IntentNumber::new(kind + 1).unwrap();
            let origin = Origin::Replica { replica, n };
            let (name, call) = &johns_calls(tree, k)[kind as usize];
            let answer = finished(engine.admit(&caller, &origin, call));
            format!("{name}: {}", answered(&answer.unwrap()))
        });
        answers.collect::<Vec<String>>()
    });

    assert_eq!(of_a_hidden_owners, of_no_tree);
    assert_eq!(
        to_another_reader,
        [
            "a push: forbidden",
            "a push to his overlay: ok",
            "a copy: ok",
            "a branch: forbidden",
            "an undo into it: forbidden",
            "an undo that read it: ok record-changed",
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_stranger_waits_for_no_write_of_an_owners_and_is_answered_as_where_no_tree_is() {
    with_database("strangers_answered", async |options, _| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let watch = Arc::new(Watch::default());
        let one = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &watch,
            binding(),
            TokioRuntime::new(),
        );
        let one = one.await.unwrap();
        let other_watch = Arc::new(Watch::default());
        let pool = PgPoolOptions::new();
        let runtime = TokioRuntime::new();
        let other = ProbeEngine::beside(options, pool, now, &other_watch, binding(), runtime);
        let other = other.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let by_server = Origin::Server { request: None };
        let mut k = 0;

        let mut where_no_tree_is = Vec::new();
        for kind in 0..6 {
            k += 1;
            let (name, call) = &johns_calls("b_00000009", k)[kind];
            let answer = one.admit(&john, &johns_phone(k), call).await.unwrap();
            where_no_tree_is.push(format!("{name}: {}", answered(&answer)));
        }

        let mut while_she_writes = BTreeMap::new();
        for (process, server) in [("hers", &one), ("another", &other)] {
            for (access, tree) in [("private", "b_00000001"), ("open", "b_00000003")] {
                let before_commit = Arc::new(Mutex::new(()));
                let held = Arc::clone(&before_commit).lock_owned().await;
                watch.pause("commit", before_commit);

                let relabels = relabel(tree, k);
                let janes_push = one.admit(&jane, &by_server, &relabels);
                let johns_answers = async {
                    watch.reach_pause().await;
                    let mut answers = Vec::new();
                    for kind in 0..6 {
                        k += 1;
                        let (name, call) = &johns_calls(tree, k)[kind];
                        let holds_it_open =
                            access == "open" && ["a copy", "a branch"].contains(name);
                        if holds_it_open {
                            k -= 1;
                            continue;
                        }
                        let answer = server.admit(&john, &johns_phone(k), call).await.unwrap();
                        answers.push(format!("{name}: {}", answered(&answer)));
                    }
                    drop(held);
                    answers
                };
                let (janes, johns) = tokio::join!(janes_push, johns_answers);
                assert_eq!(answered(&janes.unwrap()), "ok");
                while_she_writes.insert((access, process), johns);
            }
        }

        assert_eq!(
            where_no_tree_is,
            [
                "a push: not-found",
                "a push to his overlay: not-found",
                "a copy: not-found",
                "a branch: not-found",
                "an undo into it: ok record-changed",
                "an undo that read it: ok version-changed",
            ]
        );
        let of_an_open_tree: Vec<String> = [
            "a push: forbidden",
            "a push to his overlay: ok",
            "an undo into it: forbidden",
            "an undo that read it: ok record-changed",
        ]
        .map(str::to_string)
        .to_vec();
        assert_eq!(
            while_she_writes,
            BTreeMap::from([
                (("open", "another"), of_an_open_tree.clone()),
                (("open", "hers"), of_an_open_tree),
                (("private", "another"), where_no_tree_is.clone()),
                (("private", "hers"), where_no_tree_is),
            ])
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_owner_waits_for_no_call_of_a_strangers_that_names_her_tree() {
    with_database("strangers_held", async |options, pool| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let watch = Arc::new(Watch::default());
        let one = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &watch,
            binding(),
            TokioRuntime::new(),
        );
        let one = one.await.unwrap();
        let other_watch = Arc::new(Watch::default());
        let pools = PgPoolOptions::new();
        let runtime = TokioRuntime::new();
        let other = ProbeEngine::beside(options, pools, now, &other_watch, binding(), runtime);
        let other = other.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let by_server = Origin::Server { request: None };
        let mut k = 0;
        let mut waits = BTreeMap::new();

        for (access, tree) in [("private", "b_00000001"), ("open", "b_00000003")] {
            for kind in 0..6 {
                k += 1;
                let (name, call) = &johns_calls(tree, k)[kind];
                watch.clear();
                one.admit(&john, &johns_phone(k), call).await.unwrap();
                let calls = watch.calls();

                for (nth, at) in calls.iter().copied().enumerate() {
                    for server in [&one, &other] {
                        k += 1;
                        let passes = calls[..nth].iter().filter(|call| **call == at).count();
                        let before_call = Arc::new(Mutex::new(()));
                        let held = Arc::clone(&before_call).lock_owned().await;
                        watch.pause_after(passes, at, before_call);

                        let origin = johns_phone(k);
                        let (_, call) = &johns_calls(tree, k)[kind];
                        let johns_call = one.admit(&john, &origin, call);
                        let relabels = relabel(tree, k);
                        let janes_push = async {
                            watch.reach_pause().await;
                            let mut push = pin!(server.admit(&jane, &by_server, &relabels));
                            tokio::select! {
                                biased;
                                answer = &mut push => (answer, false),
                                () = let_go_at_a_lock_wait(&pool, &["advisory"], held) => (push.await, true),
                            }
                        };
                        let (johns, (janes, waited)) = tokio::join!(johns_call, janes_push);

                        johns.unwrap();
                        assert_eq!(answered(&janes.unwrap()), "ok");
                        if waited {
                            let calls: &mut Vec<&str> = waits.entry((access, *name)).or_default();
                            calls.push(at);
                        }
                    }
                }
            }
        }

        let waits: Vec<String> = waits
            .iter()
            .map(|((access, name), calls)| {
                let [first, .., last] = calls.as_slice() else {
                    unreachable!("a wait on one server alone");
                };
                format!(
                    "{name} of an {access} tree: {} from {first} to {last}",
                    calls.len()
                )
            })
            .collect();
        assert_eq!(waits, Vec::<String>::new());
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_owners_push_commits_within_a_second_while_a_strangers_copy_of_her_tree_is_held_after_its_rows()
 {
    with_database("strangers_held_copy", async |options, pool| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let watch = Arc::new(Watch::default());
        let one = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &watch,
            binding(),
            TokioRuntime::new(),
        );
        let one = one.await.unwrap();
        let other_watch = Arc::new(Watch::default());
        let pools = PgPoolOptions::new();
        let runtime = TokioRuntime::new();
        let other = ProbeEngine::beside(options, pools, now, &other_watch, binding(), runtime);
        let other = other.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let janes_open = "b_00000003";

        let (_, copy) = &johns_calls(janes_open, 1)[2];
        one.admit(&john, &johns_phone(1), copy).await.unwrap();
        let calls = watch.calls();
        let rows = calls.iter().position(|call| *call == "rows.find_alive").unwrap();
        let next = calls[rows + 1];
        let passes = calls[..=rows].iter().filter(|call| **call == next).count();

        let after_its_rows = Arc::new(Mutex::new(()));
        let held = Arc::clone(&after_its_rows).lock_owned().await;
        watch.pause_after(passes, next, after_its_rows);
        let origin = johns_phone(2);
        let (_, copy) = &johns_calls(janes_open, 2)[2];
        let johns_copy = one.admit(&john, &origin, copy);
        let janes_push = async {
            watch.reach_pause().await;
            let relabels = relabel(janes_open, 2);
            let push = other.admit(&jane, &Origin::Server { request: None }, &relabels);
            let pushed = tokio::time::timeout(Duration::from_secs(1), push).await;
            drop(held);
            pushed
        };
        let (johns, janes) = tokio::join!(johns_copy, janes_push);

        assert_eq!(answered(&janes.unwrap().unwrap()), "ok");
        assert_eq!(answered(&johns.unwrap()), "ok");
        let copied: Vec<String> = sqlx::query_scalar(
            "select convert_from(r.wire, 'UTF8')::jsonb->'f'->'label'->>0 from sync.rows r
             join sync.scopes s on s.id = r.scope_id where s.key = 'tree:b_a0000002' and r.type = 'tag'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(copied, ["Oak 2"]);
    })
    .await;
}

// What its owner does to a tree.
#[derive(Clone, Copy)]
pub(crate) enum Act {
    Create,
    PlantOak,
    PlantYew,
    UprootOak,
    Rename,
    Open,
    Close,
    Delete,
}

impl Act {
    // Records are her phone's to make and to delete, one act a replica; what the product writes is the server's.
    pub(crate) fn origin(self, tree: &str) -> Origin {
        let act = match self {
            Self::Create => "c",
            Self::PlantOak => "e",
            Self::Delete => "d",
            Self::PlantYew | Self::UprootOak | Self::Rename | Self::Open | Self::Close => {
                return Origin::Server { request: None };
            }
        };
        let own = format!("{}{act}", tree.trim_start_matches("b_"));
        Origin::Replica {
            replica: ReplicaId::new(&format!("rp_{}{own:0>20}", "b".repeat(12))).unwrap(),
            n: IntentNumber::new(1).unwrap(),
        }
    }

    pub(crate) fn intent(self, tree: &str) -> Json {
        let meta = |field: &str, value: &str| {
            format!(
                r#"{{"scope": "tree/{tree}", "d": [{{"t": "meta", "id": "meta", "f": {{"{field}": ["{value}", null]}}}}]}}"#
            )
        };
        let tag = |tag: &str, stamp: &str| {
            format!(
                r#"{{"scope": "tree/{tree}", "d": [{{"t": "tag", "id": "{tag}", "born": {stamp}, "life": ["alive", {stamp}],
                    "f": {{"label": ["Janes {tag}", {stamp}]}}}}]}}"#
            )
        };
        let board = |life: &str| {
            format!(
                r#"{{"scope": "self/probe", "d": [{{"t": "board", "id": "{tree}", "born": "1000:0:r_bbbbbbbbbbbb",
                    "life": {life}}}]}}"#
            )
        };
        json(&match self {
            Self::Create => board(r#"["alive", "1000:0:r_bbbbbbbbbbbb"]"#),
            Self::PlantOak => tag("oak", r#""1000:0:r_bbbbbbbbbbbb""#),
            Self::PlantYew => tag("yew", "null"),
            Self::UprootOak => format!(
                r#"{{"scope": "tree/{tree}", "d": [{{"t": "tag", "id": "oak", "born": "1000:0:r_bbbbbbbbbbbb", "life": ["dead", null]}}]}}"#
            ),
            Self::Rename => meta("title", "Big plan"),
            Self::Open => meta("visibility", "public"),
            Self::Close => meta("visibility", "private"),
            Self::Delete => board(r#"["dead", "6000:0:r_bbbbbbbbbbbb"]"#),
        })
    }
}

// A tree as its owner left it, and what she then does to it.
struct Change {
    name: &'static str,
    owner: &'static str,
    before: Vec<Act>,
    then: Vec<Act>,
}

impl Change {
    fn new(name: &'static str, owner: &'static str, before: &[Act], then: &[Act]) -> Self {
        Self {
            name,
            owner,
            before: before.to_vec(),
            then: then.to_vec(),
        }
    }
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_tree_that_changes_at_any_step_of_a_call_answers_it_as_it_was_or_as_it_is() {
    with_database("strangers_raced", async |options, pool| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let watch = Arc::new(Watch::default());
        let one = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &watch,
            binding(),
            TokioRuntime::new(),
        );
        let one = one.await.unwrap();
        let other_watch = Arc::new(Watch::default());
        let pools = PgPoolOptions::new();
        let runtime = TokioRuntime::new();
        let other = ProbeEngine::beside(options, pools, now, &other_watch, binding(), runtime);
        let other = other.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let private = [Act::Create, Act::PlantOak];
        let open = [Act::Create, Act::PlantOak, Act::Open];
        let changes = [
            Change::new("Jane closes it", "Jane Doe", &open, &[Act::Close, Act::PlantYew]),
            Change::new("Jane opens it", "Jane Doe", &private, &[Act::Open]),
            Change::new("Jane deletes it", "Jane Doe", &open, &[Act::Delete]),
            Change::new("Jane makes it", "Jane Doe", &[], &open),
            Change::new("he deletes his own", "John Doe", &private, &[Act::Delete]),
        ];

        let does = async |owner: &AccountId, acts: &[Act], tree: &str| {
            for act in acts {
                let done = other.admit(owner, &act.origin(tree), &act.intent(tree)).await.unwrap();
                assert_eq!(answered(&done), "ok");
            }
        };

        let mut k = 0;
        let mut told = Vec::new();
        for change in &changes {
            let owner = AccountId::new(change.owner).unwrap();
            for kind in 0..6 {
                let mut settled = Vec::new();
                let mut calls = Vec::new();
                for acts in [change.before.clone(), [&change.before[..], &change.then].concat()] {
                    k += 1;
                    let tree = format!("b_c{k:07x}");
                    does(&owner, &acts, &tree).await;
                    watch.clear();
                    let (_, call) = &johns_calls(&tree, k)[kind];
                    let answer = one.admit(&john, &johns_phone(k), call).await.unwrap();
                    settled.push(answered(&answer));
                    calls.push(watch.calls());
                }

                let mut answers = Vec::new();
                for (nth, at) in calls[0].iter().copied().enumerate() {
                    k += 1;
                    let tree = format!("b_c{k:07x}");
                    does(&owner, &change.before, &tree).await;

                    let passes = calls[0][..nth].iter().filter(|call| **call == at).count();
                    let before_call = Arc::new(Mutex::new(()));
                    let held = Arc::clone(&before_call).lock_owned().await;
                    watch.pause_after(passes, at, before_call);

                    let origin = johns_phone(k);
                    let (_, call) = &johns_calls(&tree, k)[kind];
                    let johns_call = one.admit(&john, &origin, call);
                    let owners_acts = async {
                        watch.reach_pause().await;
                        let mut acts = pin!(does(&owner, &change.then, &tree));
                        tokio::select! {
                            biased;
                            () = &mut acts => {}
                            () = let_go_at_a_lock_wait(&pool, &["advisory", "transactionid", "tuple"], held) => {
                                acts.await
                            }
                        }
                    };
                    let (johns, ()) = tokio::join!(johns_call, owners_acts);
                    answers.push((answered(&johns.unwrap()), format!("{at} {}", passes + 1)));
                }

                let allowed: BTreeSet<&String> = settled.iter().collect();
                let unallowed: Vec<&(String, String)> =
                    answers.iter().filter(|(answer, _)| !allowed.contains(answer)).collect();
                let (name, _) = johns_calls("b_00000009", k)[kind];
                assert_eq!(unallowed, Vec::<&(String, String)>::new(), "{name} as {}", change.name);

                answers.dedup_by(|next, last| next.0 == last.0);
                let answers: Vec<String> =
                    answers.iter().map(|(answer, at)| format!("{answer} from {at}")).collect();
                told.push(format!("{name} as {}: {}", change.name, answers.join(", ")));
            }
        }

        let out_of_place: Vec<String> = sqlx::query_scalar(
            "select s.key || ' ' || convert_from(r.id, 'UTF8') from sync.rows r join sync.scopes s on s.id = r.scope_id
             where (s.owner = 'Jane Doe' and convert_from(r.wire, 'UTF8') like '%Johns%') or (s.owner = 'John Doe' and convert_from(r.wire, 'UTF8') like '%Janes yew%')",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(out_of_place, Vec::<String>::new());
        assert_eq!(told, [
            "a push as Jane closes it: not-found from write 1, forbidden from rollback 1",
            "a push to his overlay as Jane closes it: not-found from write 1, ok from scopes.lock 2",
            "a copy as Jane closes it: not-found from write 1, ok from commit 1",
            "a branch as Jane closes it: not-found from write 1, forbidden from rows.lock_ids 1",
            "an undo into it as Jane closes it: ok record-changed from write 1, forbidden from rows.lock_ids 1",
            "an undo that read it as Jane closes it: ok version-changed from write 1, ok record-changed from product.write 1",
            "a push as Jane opens it: forbidden from write 1, not-found from rollback 1",
            "a push to his overlay as Jane opens it: ok from write 1, not-found from rollback 1",
            "a copy as Jane opens it: ok from write 1, not-found from scopes.lock 1",
            "a branch as Jane opens it: forbidden from write 1, not-found from scopes.lock 1",
            "an undo into it as Jane opens it: forbidden from write 1, ok record-changed from rows.lock_ids 1",
            "an undo that read it as Jane opens it: ok record-changed from write 1, ok version-changed from rows.lock_ids 1",
            "a push as Jane deletes it: not-found from write 1, forbidden from rollback 1",
            "a push to his overlay as Jane deletes it: not-found from write 1, ok from scopes.lock 2",
            "a copy as Jane deletes it: not-found from write 1, ok from commit 1",
            "a branch as Jane deletes it: not-found from write 1, forbidden from rows.lock_ids 1",
            "an undo into it as Jane deletes it: ok record-changed from write 1, forbidden from rows.lock_ids 1",
            "an undo that read it as Jane deletes it: ok version-changed from write 1, ok record-changed from product.write 1",
            "a push as Jane makes it: forbidden from write 1, not-found from rollback 1",
            "a push to his overlay as Jane makes it: ok from write 1, not-found from rollback 1",
            "a copy as Jane makes it: ok from write 1, not-found from rollback 1",
            "a branch as Jane makes it: forbidden from write 1, not-found from scopes.find 2",
            "an undo into it as Jane makes it: forbidden from write 1, ok record-changed from scopes.find 2",
            "an undo that read it as Jane makes it: ok record-changed from write 1, ok version-changed from rows.lock_ids 1",
            "a push as he deletes his own: scope-dead from write 1, ok from replicas.bind 1",
            "a push to his overlay as he deletes his own: scope-dead from write 1, ok from replicas.bind 1",
            "a copy as he deletes his own: not-found from write 1, ok from replicas.bind 1",
            "a branch as he deletes his own: scope-dead from write 1, ok from replicas.bind 1",
            "an undo into it as he deletes his own: scope-dead from write 1, ok record-changed from replicas.bind 1",
            "an undo that read it as he deletes his own: ok version-changed from write 1, ok record-changed from replicas.bind 1",
        ]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_copy_of_a_tree_its_owner_writes_at_any_step_of_it_is_the_tree_as_it_was_or_as_it_is_and_never_a_mix()
 {
    with_database("strangers_copied", async |options, pool| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let watch = Arc::new(Watch::default());
        let one = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &watch,
            binding(),
            TokioRuntime::new(),
        );
        let one = one.await.unwrap();
        let other_watch = Arc::new(Watch::default());
        let pools = PgPoolOptions::new();
        let runtime = TokioRuntime::new();
        let other = ProbeEngine::beside(options, pools, now, &other_watch, binding(), runtime);
        let other = other.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let open = [Act::Create, Act::PlantOak, Act::Open];
        let writes = [
            ("Jane adds a tag", Act::PlantYew),
            ("Jane removes one", Act::UprootOak),
            ("Jane renames it", Act::Rename),
            ("Jane deletes it", Act::Delete),
        ];

        let does = async |acts: &[Act], tree: &str| {
            for act in acts {
                let done = other.admit(&jane, &act.origin(tree), &act.intent(tree)).await.unwrap();
                assert_eq!(answered(&done), "ok");
            }
        };
        let copied = async |k: u64| -> String {
            let rows: Vec<String> = sqlx::query_scalar(
                "select r.type || ' ' || (convert_from(r.id, 'UTF8')::jsonb #>> '{}')
                        || coalesce(' ' || coalesce(w.f->'title'->>0, w.f->'label'->>0), '')
                 from sync.rows r join sync.scopes s on s.id = r.scope_id,
                      lateral (select convert_from(r.wire, 'UTF8')::jsonb->'f' as f) w
                 where s.key = $1 and r.state = 'present' order by r.type, r.id",
            )
            .bind(format!("tree:b_a{k:07x}"))
            .fetch_all(&pool)
            .await
            .unwrap();
            rows.join(", ")
        };

        let mut k = 0;
        let mut told = Vec::new();
        let mut waits = Vec::new();
        for (name, write) in writes {
            let mut settled = Vec::new();
            let mut calls = Vec::new();
            for acts in [open.to_vec(), [&open[..], &[write]].concat()] {
                k += 1;
                let tree = format!("b_d{k:07x}");
                does(&acts, &tree).await;

                watch.clear();
                let (_, copy) = &johns_calls(&tree, k)[2];
                let answer = one.admit(&john, &johns_phone(k), copy).await.unwrap();
                settled.push(format!("{} [{}]", answered(&answer), copied(k).await));
                calls.push(watch.calls());
            }

            let mut answers = Vec::new();
            for (nth, at) in calls[0].iter().copied().enumerate() {
                k += 1;
                let tree = format!("b_d{k:07x}");
                does(&open, &tree).await;

                let passes = calls[0][..nth].iter().filter(|call| **call == at).count();
                let before_call = Arc::new(Mutex::new(()));
                let held = Arc::clone(&before_call).lock_owned().await;
                watch.pause_after(passes, at, before_call);

                let origin = johns_phone(k);
                let (_, copy) = &johns_calls(&tree, k)[2];
                let johns_copy = one.admit(&john, &origin, copy);
                let janes_write = async {
                    watch.reach_pause().await;
                    let mut write = pin!(does(slice::from_ref(&write), &tree));
                    tokio::select! {
                        biased;
                        () = &mut write => false,
                        () = let_go_at_a_lock_wait(&pool, &["advisory"], held) => {
                            write.await;
                            true
                        }
                    }
                };
                let (johns, waited) = tokio::join!(johns_copy, janes_write);

                let at = format!("{at} {}", passes + 1);
                if waited {
                    waits.push(format!("{name} at {at}"));
                }
                let copy = format!("{} [{}]", answered(&johns.unwrap()), copied(k).await);
                answers.push((copy, at));
            }

            let allowed: BTreeSet<&String> = settled.iter().collect();
            let mixed: Vec<&(String, String)> =
                answers.iter().filter(|(copy, _)| !allowed.contains(copy)).collect();
            assert_eq!(mixed, Vec::<&(String, String)>::new(), "a copy as {name}");

            answers.dedup_by(|next, last| next.0 == last.0);
            let answers: Vec<String> =
                answers.iter().map(|(copy, at)| format!("{copy} from {at}")).collect();
            told.push(format!("as {name}: {}", answers.join(", ")));
        }

        assert_eq!(waits, Vec::<String>::new());
        assert_eq!(
            told,
            [
                "as Jane adds a tag: ok [tag oak Janes oak, tag yew Janes yew] from write 1, ok [tag oak Janes oak] from commit 1",
                "as Jane removes one: ok [] from write 1, ok [tag oak Janes oak] from commit 1",
                "as Jane renames it: ok [meta meta Big plan, tag oak Janes oak] from write 1, ok [tag oak Janes oak] from commit 1",
                "as Jane deletes it: not-found [] from write 1, ok [tag oak Janes oak] from commit 1",
            ]
        );
    })
    .await;
}

// Jane makes the tree John's copy found absent before each call; the closing read sees it come, and she never waits.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_copy_of_a_tree_made_meanwhile_is_of_one_moment_and_never_holds_its_owner_off() {
    with_database("strangers_made", async |options, pool| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let watch = Arc::new(Watch::default());
        let one = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &watch,
            binding(),
            TokioRuntime::new(),
        );
        let one = one.await.unwrap();
        let other_watch = Arc::new(Watch::default());
        let pools = PgPoolOptions::new();
        let runtime = TokioRuntime::new();
        let other = ProbeEngine::beside(options, pools, now, &other_watch, binding(), runtime);
        let other = other.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let open = [Act::Create, Act::PlantOak, Act::Open];
        let does = async |acts: &[Act], tree: &str| {
            for act in acts {
                let done = other.admit(&jane, &act.origin(tree), &act.intent(tree)).await.unwrap();
                assert_eq!(answered(&done), "ok");
            }
        };
        let copied = async |k: u64| -> String {
            let labels: Vec<String> = sqlx::query_scalar(
                "select r.type || ' ' || (convert_from(r.id, 'UTF8')::jsonb #>> '{}')
                 from sync.rows r join sync.scopes s on s.id = r.scope_id
                 where s.key = $1 and r.state = 'present' order by r.type, r.id",
            )
            .bind(format!("tree:b_a{k:07x}"))
            .fetch_all(&pool)
            .await
            .unwrap();
            labels.join(", ")
        };

        watch.clear();
        let (_, copy) = &johns_calls("b_e0000000", 1)[2];
        let absent = one.admit(&john, &johns_phone(1), copy).await.unwrap();
        let calls = watch.calls();

        let mut told = Vec::new();
        let mut waits = Vec::new();
        for (nth, at) in calls.iter().copied().enumerate() {
            let k = nth as u64 + 2;
            let tree = format!("b_e{k:07x}");
            let passes = calls[..nth].iter().filter(|call| **call == at).count();
            let before_call = Arc::new(Mutex::new(()));
            let held = Arc::clone(&before_call).lock_owned().await;
            watch.pause_after(passes, at, before_call);

            let origin = johns_phone(k);
            let (_, copy) = &johns_calls(&tree, k)[2];
            let johns_copy = one.admit(&john, &origin, copy);
            let janes_making = async {
                watch.reach_pause().await;
                let mut making = pin!(does(&open, &tree));
                tokio::select! {
                    biased;
                    () = &mut making => false,
                    () = let_go_at_a_lock_wait(&pool, &["advisory"], held) => {
                        making.await;
                        true
                    }
                }
            };
            let (johns, waited) = tokio::join!(johns_copy, janes_making);

            let at = format!("{at} {}", passes + 1);
            if waited {
                waits.push(at.clone());
            }
            let copy = format!("{} [{}]", answered(&johns.unwrap()), copied(k).await);
            told.push((copy, at));
        }
        told.dedup_by(|next, last| next.0 == last.0);
        let told: Vec<String> = told.iter().map(|(copy, at)| format!("{copy} from {at}")).collect();

        assert_eq!(answered(&absent), "not-found");
        assert_eq!(waits, Vec::<String>::new());
        assert_eq!(
            told,
            ["ok [tag oak] from write 1", "not-found [] from rollback 1"]
        );
    })
    .await;
}

// Jane relabels her tree before every head read of John's copy, so it reads her rows three times and answers transient.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_copy_of_a_tree_written_under_each_attempt_is_made_three_times_and_answers_transient() {
    with_database("strangers_moving", async |options, _| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let watch = Arc::new(Watch::default());
        let one = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &watch,
            binding(),
            TokioRuntime::new(),
        );
        let one = one.await.unwrap();
        let other_watch = Arc::new(Watch::default());
        let pools = PgPoolOptions::new();
        let runtime = TokioRuntime::new();
        let other = ProbeEngine::beside(options, pools, now, &other_watch, binding(), runtime);
        let other = other.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let janes_open = "b_00000003";
        let answered_yet = AtomicBool::new(false);

        watch.clear();
        let (_, copy) = &johns_calls(janes_open, 1)[2];
        let johns_copy = async {
            let answer = one.admit(&john, &johns_phone(1), copy).await;
            answered_yet.store(true, Ordering::SeqCst);
            answer
        };
        let janes_relabels = async {
            let mut writes = 0;
            loop {
                let valve = Arc::new(Mutex::new(()));
                let held = Arc::clone(&valve).lock_owned().await;
                watch.pause("scopes.find", valve);
                let copy_answered = async {
                    while !answered_yet.load(Ordering::SeqCst) {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                };
                tokio::select! {
                    () = watch.reach_pause() => {}
                    () = copy_answered => return writes,
                }

                writes += 1;
                let server = Origin::Server { request: None };
                let relabelled = other.admit(&jane, &server, &relabel(janes_open, writes)).await;
                assert_eq!(answered(&relabelled.unwrap()), "ok");
                drop(held);
            }
        };
        let (johns, writes) = tokio::join!(johns_copy, janes_relabels);

        let reads = watch.calls().into_iter().filter(|call| *call == "rows.find_alive").count();
        assert_eq!(
            format!("{}", johns.unwrap_err()),
            "the admission rolled back and recorded nothing: transient moves (3 attempts each read scopes beside \
             heads that moved by their end; under the last: tree:b_00000003)"
        );
        assert_eq!((reads, writes), (3, 18));
    })
    .await;
}

// Rules by which a tag named as a tree reaches its writer's overlay of that tree.
struct ReachingTags;

impl ResolvedPart for ReachingTags {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Rules<T> for ReachingTags {
    async fn declare<D: Discovery<T>>(
        &self,
        intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let mut overlays = BTreeSet::new();
        for delta in intent.deltas() {
            let key = RecordKey::new(delta.type_decl().id(), delta.id().clone());
            let tree = key.governed_tree().and_then(|tree| tree.place().tree().cloned()).unwrap();
            let account = intent.caller().clone();
            overlays.insert(ScopeKey::named(&ScopePlace::Overlay { account, tree }));
        }
        Ok(Declared::new(overlays))
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[product::Change],
        _locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        Ok(Effects::new())
    }
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_target_that_closes_or_dies_before_it_is_locked_is_refused_as_one_that_was_so_before_the_call()
 {
    with_database("strangers_targets", async |options, pool| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let watch = Arc::new(Watch::default());
        let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
        let reaching = Binding::new(
            Arc::clone(&registry),
            ReachingTags,
            ProbeCommands::new(&registry).unwrap(),
            ProbeInverses::new(&registry).unwrap(),
            NothingElsewhere,
            ProbeProjection::new(&registry).unwrap(),
            ProbeBinding::REVISIONS_KEPT,
        ).unwrap();
        let runtime = TokioRuntime::new();
        let one =
            ProbeEngine::in_postgres(options.clone(), &state, now, &watch, reaching, runtime);
        let one = one.await.unwrap();
        let other_watch = Arc::new(Watch::default());
        let binding = ProbeBinding::new().unwrap().into_binding();
        let pools = PgPoolOptions::new();
        let runtime = TokioRuntime::new();
        let other = ProbeEngine::beside(options, pools, now, &other_watch, binding, runtime);
        let other = other.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let private = [Act::Create, Act::PlantOak];
        let open = [Act::Create, Act::PlantOak, Act::Open];
        let changes = [
            Change::new("Jane closes it", "Jane Doe", &open, &[Act::Close]),
            Change::new("he deletes his own", "John Doe", &private, &[Act::Delete]),
        ];

        let does = async |owner: &AccountId, acts: &[Act], tree: &str| {
            for act in acts {
                let done = other.admit(owner, &act.origin(tree), &act.intent(tree)).await.unwrap();
                assert_eq!(answered(&done), "ok");
            }
        };
        let by_server = Origin::Server { request: None };
        let reaches = async |tree: &str| {
            let tag = json(&format!(
                r#"{{"scope": "tree/b_00000004", "d": [{{"t": "tag", "id": "{tree}", "born": null, "life": ["alive", null],
                    "f": {{"label": ["Reach", null]}}}}]}}"#
            ));
            answered(&one.admit(&john, &by_server, &tag).await.unwrap())
        };

        let mut k = 0;
        let mut told = Vec::new();
        for change in &changes {
            let owner = AccountId::new(change.owner).unwrap();
            let mut grow = async || {
                k += 1;
                let tree = format!("b_c{k:07x}");
                does(&owner, &change.before, &tree).await;
                let [_, (_, marks), ..] = &johns_calls(&tree, k);
                let marked = other.admit(&john, &johns_phone(k), marks).await.unwrap();
                assert_eq!(answered(&marked), "ok");
                tree
            };

            let tree = grow().await;
            watch.clear();
            assert_eq!(reaches(&tree).await, "ok");
            let calls = watch.calls();

            let mut answers = Vec::new();
            for (nth, at) in calls.iter().copied().enumerate() {
                let tree = grow().await;
                let passes = calls[..nth].iter().filter(|call| **call == at).count();
                let before_call = Arc::new(Mutex::new(()));
                let held = Arc::clone(&before_call).lock_owned().await;
                watch.pause_after(passes, at, before_call);

                let owners_acts = async {
                    watch.reach_pause().await;
                    let mut acts = pin!(does(&owner, &change.then, &tree));
                    tokio::select! {
                        biased;
                        () = &mut acts => "",
                        () = let_go_at_a_lock_wait(&pool, &["advisory"], held) => {
                            acts.await;
                            ", and the change waits,"
                        }
                    }
                };
                let (answer, waits) = tokio::join!(reaches(&tree), owners_acts);
                answers.push((format!("{answer}{waits}"), format!("{at} {}", passes + 1)));
            }

            answers.dedup_by(|next, last| next.0 == last.0);
            for (answer, at) in answers {
                told.push(format!("{}: {answer} from {at}", change.name));
            }
        }

        assert_eq!(
            told,
            [
                "Jane closes it: not-found from write 1",
                "Jane closes it: ok from scopes.lock 3",
                "he deletes his own: scope-dead from write 1",
                "he deletes his own: ok, and the change waits, from scopes.find 1",
            ]
        );
    })
    .await;
}

// As an erased account leaves its trees.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_tree_gone_between_its_read_and_its_lock_is_absent_to_a_push_and_to_a_command() {
    with_database("strangers_erased", async |options, pool| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let watch = Arc::new(Watch::default());
        let binding = ProbeBinding::new().unwrap().into_binding();
        let runtime = TokioRuntime::new();
        let engine = ProbeEngine::in_postgres(options, &state, now, &watch, binding, runtime);
        let engine = engine.await.unwrap();
        let john = AccountId::new("John Doe").unwrap();

        let [_, _, (_, copies_hers), ..] = johns_calls("b_00000003", 1);
        let [(_, pushes_to_his_own), ..] = johns_calls("b_00000004", 2);
        let calls = [
            (1, "tree:b_00000003", copies_hers),
            (2, "tree:b_00000004", pushes_to_his_own),
        ];
        let mut answers = Vec::new();
        for (n, tree, call) in &calls {
            let before_lock = Arc::new(Mutex::new(()));
            let held = Arc::clone(&before_lock).lock_owned().await;
            watch.pause("scopes.lock", before_lock);

            let origin = johns_phone(*n);
            let johns = engine.admit(&john, &origin, call);
            let erasure = async {
                watch.reach_pause().await;
                for erased in [
                    "delete from sync.rows where scope_id = (select id from sync.scopes where key = $1)",
                    "delete from sync.scopes where key = $1",
                ] {
                    sqlx::query(erased).bind(tree).execute(&pool).await.unwrap();
                }
                drop(held);
            };
            let (answer, ()) = tokio::join!(johns, erasure);
            answers.push(answered(&answer.unwrap()));
        }

        assert_eq!(answers, ["not-found", "not-found"]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_intent_sent_again_once_its_tree_closed_or_died_gets_the_answer_stored_for_it() {
    with_database("strangers_resent", async |options, _| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let watch = Arc::new(Watch::default());
        let binding = ProbeBinding::new().unwrap().into_binding();
        let runtime = TokioRuntime::new();
        let engine = ProbeEngine::in_postgres(options, &state, now, &watch, binding, runtime);
        let engine = engine.await.unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();

        let [_, (_, on_hers), ..] = johns_calls("b_00000003", 1);
        let [(_, on_his_own), ..] = johns_calls("b_00000004", 2);
        let mut answers = Vec::new();
        for (n, intent) in [(1, &on_hers), (2, &on_his_own)] {
            answers.push(answered(
                &engine.admit(&john, &johns_phone(n), intent).await.unwrap(),
            ));
        }

        let of_hers = "b_00000003";
        let of_his = "b_00000004";
        for (owner, act, tree) in [(&jane, Act::Close, of_hers), (&john, Act::Delete, of_his)] {
            let done = engine.admit(owner, &act.origin(tree), &act.intent(tree)).await.unwrap();
            answers.push(answered(&done));
        }

        for (n, intent) in [
            (1, &on_hers),
            (2, &on_his_own),
            (3, &on_hers),
            (4, &on_his_own),
        ] {
            answers.push(answered(
                &engine.admit(&john, &johns_phone(n), intent).await.unwrap(),
            ));
        }
        assert_eq!(
            answers,
            [
                "ok",
                "ok",
                "ok",
                "ok",
                "stored ok",
                "stored ok",
                "not-found",
                "scope-dead"
            ]
        );
    })
    .await;
}
