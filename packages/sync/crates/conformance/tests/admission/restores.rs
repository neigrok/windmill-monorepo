use std::collections::BTreeSet;
use std::ops::Range;
use std::slice;
use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use sync_conformance::relay::Relay;
use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, ScopeKey, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_core::versions::Slot;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::result::Admitted;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, Inverses, Undo};
use sync_server::ports::product::{
    Binding, Change, Declared, Discovery, Effects, IntentView, Locked, Origin, ResolvedPart, Rules,
    ServerDelta, WriteStamp,
};
use sync_server::runtimes::{InlineRuntime, TokioRuntime};
use tokio::sync::Mutex;

use crate::commands::let_go_at_a_lock_wait;
use crate::database::with_database;
use crate::reads::four_trees;
use crate::watched::Watch;
use crate::{ProbeEngine, Unanswered, finished};

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn text(value: &Json) -> String {
    Canonical::new(value).as_str().to_string()
}

// A replica at one of its numbers.
fn replica(letter: char, n: u64) -> Origin {
    Origin::Replica {
        replica: ReplicaId::new(&format!("rp_{}", String::from(letter).repeat(32))).unwrap(),
        n: IntentNumber::new(n).unwrap(),
    }
}

// What a restore or an inverse says of each operation, or the code that refuses it.
fn outcomes(admitted: &Admitted) -> String {
    let result = admitted.to_json();
    if let Some(code) = result.get("code") {
        return format!("refused {}", code.as_str().unwrap());
    }

    let command = result.get("detail").and_then(|detail| detail.get("command")).unwrap();
    let outcomes = command.get("inverse").and_then(|inverse| inverse.get("outcomes")).unwrap();
    let outcomes = outcomes.as_array().unwrap().iter().map(|outcome| {
        let skipped = outcome.get("code").and_then(Json::as_str);
        skipped.or(outcome.get("s").and_then(Json::as_str)).unwrap().to_string()
    });
    outcomes.collect::<Vec<String>>().join(", ")
}

// The evidence a client keeps of its own act: what the receipt says it wrote, made and opened.
fn evidence(act: &Admitted) -> Json {
    let result = act.to_json();
    let kit = result.get("detail").and_then(|detail| detail.get("windmillKit")).unwrap();

    let mut owned = Vec::new();
    let mut records = Vec::new();
    let mut scopes = Vec::new();
    for effect in kit.get("effects").and_then(Json::as_array).unwrap() {
        let scope = effect.get("scope").unwrap();
        let is_new_scope = effect.get("beforeSeq") == Some(&Json::Null);
        if is_new_scope {
            let seq = text(effect.get("seq").unwrap());
            scopes.push(format!(r#"{{"scope": {}, "seq": {seq}}}"#, text(scope)));
            continue;
        }

        for row in effect.get("rows").and_then(Json::as_array).unwrap() {
            let record = format!(
                r#""scope": {}, "t": {}, "id": {}"#,
                text(scope),
                text(row.get("t").unwrap()),
                text(row.get("id").unwrap())
            );
            let slots = row.get("slots").unwrap();
            if row.get("beforeRowSeq") == Some(&Json::Null)
                && row.get("t") != Some(&json(r#""meta""#))
            {
                let row_seq = text(row.get("rowSeq").unwrap());
                records.push(format!(
                    r#"{{"record": {{{record}}}, "rowSeq": {row_seq}, "footprint": {}}}"#,
                    text(slots)
                ));
                continue;
            }
            for slot in slots.as_array().unwrap() {
                owned.push(format!(
                    r#"{{"target": {{{record}, "slot": {}}}, "version": {}}}"#,
                    text(slot.get("slot").unwrap()),
                    text(slot.get("version").unwrap())
                ));
            }
        }
    }

    json(&format!(
        r#"{{"expectedEpoch": "ep-1", "ownedFields": [{}], "unchangedCreatedRecords": [{}], "unchangedCreatedScopes": [{}]}}"#,
        owned.join(", "),
        records.join(", "),
        scopes.join(", ")
    ))
}

// John's board titled `Plan`, which every branch below retitles.
fn johns_plan() -> String {
    let zero = "0".repeat(64);
    format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 0, "counter": 0}}, "accounts": {{"John Doe": {{"name": "John Doe"}}}},
            "scopes": {{
                "acct:John Doe/probe": {{"kind": "product", "owner": "John Doe", "state": "alive", "seq": 2, "counters": {{"card": 1}}, "digest": "{zero}"}},
                "tree:b_00000001": {{"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {{}}, "digest": "{zero}",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}}}},
            "rows": {{
                "acct:John Doe/probe": [
                    {{"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv", "seq": 1, "rc": 1000, "ru": 1000}},
                    {{"t": "card", "id": "card0001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                      "f": {{"title": ["Small task", "1000:0:srv"]}}, "seq": 2, "rc": 1000, "ru": 1000}}],
                "tree:b_00000001": [
                    {{"t": "meta", "id": "meta", "f": {{"title": ["Plan", "1000:0:srv"]}}, "seq": 1, "rc": 1000, "ru": 1000}}]}}}}"#
    )
}

fn branch() -> Json {
    json(
        r#"{"scope": "self/probe", "cmd": {"name": "probe.branch", "args": {"parent": "b_00000001", "child": "b_00000002", "title": "Big plan"}}}"#,
    )
}

fn unbranch(evidence: &Json) -> Json {
    json(&format!(
        r#"{{"scope": "self/probe", "cmd": {{"name": "probe.unbranch",
            "args": {{"input": {{"parent": "b_00000001", "child": "b_00000002", "title": "Plan"}}, "evidence": {}}}}}}}"#,
        text(evidence)
    ))
}

// The card's title written back over the one at `expected`.
fn restore_title(title: &str, expected: &str) -> Json {
    json(&format!(
        r#"{{"scope": "self/probe", "cmd": {{"name": "probe.restore", "args": {{"expectedEpoch": "ep-1", "operations": [
            {{"kind": "field", "t": "card", "id": "card0001", "slot": {{"kind": "field", "name": "title"}},
              "expected": {{"kind": "stamp", "stamp": "{expected}"}}, "before": "{title}"}}]}}}}}}"#
    ))
}

#[test]
fn an_inverse_asks_the_store_the_same_of_a_tree_its_caller_cannot_read_as_of_an_absent_one() {
    let unreadable = ["b_00000001", "b_00000002", "b_00000009"];
    let johns_marked_overlay = r#""acct:John Doe/overlay/b_00000004": {"kind": "overlay", "owner": "John Doe", "state": "alive", "seq": 1,"#;
    let johns_unmarked_overlay = johns_marked_overlay.replace(r#""seq": 1,"#, r#""seq": 0,"#);
    let state = four_trees().replace(johns_marked_overlay, &johns_unmarked_overlay);
    let admitted = |child: &str, named: &str, owned: &str| {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::new(
            &state,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            InlineRuntime::new(),
        )
        .unwrap();
        let intent = format!(
            r#"{{"scope": "self/probe", "cmd": {{"name": "probe.unbranch", "args": {{
                "input": {{"parent": "b_0000000a", "child": "{child}", "title": "Plan"}},
                "evidence": {{"expectedEpoch": "ep-1",
                    "ownedFields": [{owned}],
                    "unchangedCreatedRecords": [{{"record": {{"scope": "self/probe", "t": "board", "id": "{child}"}}, "rowSeq": 1,
                        "footprint": [
                            {{"slot": {{"kind": "born"}}, "version": {{"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}}},
                            {{"slot": {{"kind": "life"}}, "version": {{"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}}}]}}],
                    "unchangedCreatedScopes": [{{"scope": "tree/{child}", "seq": 2}}, {{"scope": "tree/{named}", "seq": 2}}]}}}}}}}}"#
        );

        let john = AccountId::new("John Doe").unwrap();
        let server = Origin::Server { request: None };
        let admitted = finished(engine.admit(&john, &server, &json(&intent))).unwrap();
        let answer = text(&admitted.to_json()).replace(child, "child").replace(named, "named");
        (outcomes(&admitted), answer, watch.calls())
    };
    let label = |tree: &str| {
        format!(
            r#"{{"target": {{"scope": "tree/{tree}", "t": "tag", "id": "oak", "slot": {{"kind": "field", "name": "label"}}}},
                "version": {{"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}}}"#
        )
    };

    let as_target = unreadable.map(|tree| admitted(tree, tree, ""));
    let as_created = unreadable.map(|tree| admitted("b_00000004", tree, ""));
    let as_owned = unreadable.map(|tree| admitted("b_00000004", tree, &label(tree)));
    let in_an_open_tree = admitted("b_00000004", "b_00000003", &label("b_00000003"));

    for [private, dead, absent] in [&as_target, &as_created, &as_owned] {
        assert_eq!(private, absent);
        assert_eq!(dead, absent);
    }
    assert_eq!(
        [
            &as_target[2],
            &as_created[2],
            &as_owned[2],
            &in_an_open_tree
        ]
        .map(|answer| &*answer.0),
        [
            "record-changed",
            "scope-changed",
            "version-changed",
            "applied"
        ]
    );
}

// An inverse that asks for every row of the tree it undoes, and writes nothing.
struct Rummaging {
    registry: Arc<Registry>,
    tree: TreeId,
}

impl ResolvedPart for Rummaging {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.registry.fingerprint())
    }
}

impl<T: Send> Inverses<T> for Rummaging {
    async fn declare<D: Discovery<T>>(
        &self,
        _call: &InverseCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::new(BTreeSet::from([ScopeKey::tree(&self.tree)])))
    }

    fn proves(&self, _call: &InverseCall<'_>) -> bool {
        true
    }

    async fn undo<L: Locked<T>>(
        &self,
        _call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        let tag = self.registry.type_decl("tag").unwrap();
        let oak = RecordId::named("oak");
        let tree = locked.declared(&ScopeKey::tree(&self.tree))?;

        locked.find_alive_rows(&tree).await?;
        locked.find_stored(&tree, tag, slice::from_ref(&oak)).await?;
        locked.find_children(&[(tree, RecordKey::new(tag.id(), oak))], tag).await?;

        Ok(Undo::Applied {
            effects: Effects::new(),
            write: Vec::new(),
        })
    }
}

#[test]
fn an_inverse_reads_no_row_twice_and_none_of_a_tree_its_caller_cannot_read_whatever_its_product_asks()
 {
    let asked = |tree: &str, guard: &str, owned: &str| {
        let watch = Arc::new(Watch::default());
        let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
        let rummaging = Rummaging {
            registry: Arc::clone(&registry),
            tree: TreeId::new(tree).unwrap(),
        };
        let engine = ProbeEngine::new(
            &four_trees(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            Binding::new(
                Arc::clone(&registry),
                ProbeRules::new(&registry).unwrap(),
                ProbeCommands::new(&registry).unwrap(),
                rummaging,
                ProbeElsewhere::new(),
                ProbeProjection::new(&registry).unwrap(),
                ProbeBinding::REVISIONS_KEPT,
            )
            .unwrap(),
            InlineRuntime::new(),
        )
        .unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let server = Origin::Server { request: None };
        let unbranch = json(&format!(
            r#"{{"scope": "self/probe", "guard": [{guard}], "cmd": {{"name": "probe.unbranch", "args": {{
                "input": {{"parent": "b_00000001", "child": "b_00000002", "title": "Plan"}},
                "evidence": {{"expectedEpoch": "ep-1", "ownedFields": [{owned}],
                    "unchangedCreatedRecords": [], "unchangedCreatedScopes": []}}}}}}}}"#
        ));
        let admitted = finished(engine.admit(&john, &server, &unbranch)).unwrap();
        let calls = watch.calls().into_iter();
        let row_reads = calls.filter(|call| call.starts_with("rows.") && *call != "rows.lock_ids");
        (outcomes(&admitted), row_reads.collect::<Vec<&str>>())
    };
    let label = |tree: &str| {
        format!(
            r#"{{"target": {{"scope": "tree/{tree}", "t": "tag", "id": "oak", "slot": {{"kind": "field", "name": "label"}}}},
                "version": {{"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}}}"#
        )
    };

    let unplaced_board = r#"{"t": "board", "id": "b_00000004", "field": "parent", "stamp": null}"#;
    let boards_birth = r#"{"target": {"scope": "self/probe", "t": "board", "id": "b_00000004", "slot": {"kind": "born"}},
        "version": {"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}"#;

    let private = "b_00000001";
    let johns_own = "b_00000004";
    assert_eq!(
        [
            asked(private, "", ""),
            asked(private, "", &label(private)),
            asked(private, unplaced_board, boards_birth),
            asked(johns_own, "", ""),
            asked(johns_own, "", &label(johns_own)),
        ],
        [
            ("applied".to_string(), vec![]),
            ("version-changed".to_string(), vec![]),
            ("applied".to_string(), vec!["rows.lock"]),
            (
                "applied".to_string(),
                vec!["rows.find_alive", "rows.lock", "rows.find_children"]
            ),
            (
                "applied".to_string(),
                vec!["rows.lock", "rows.find_alive", "rows.find_children"]
            ),
        ]
    );
}

// An unbranch sent in an overlay locks the evidence of its caller's own tree, and reads another's beside its head once.
#[test]
fn an_inverse_sent_in_an_overlay_holds_the_tree_still_only_where_its_caller_owns_it() {
    let probe = include_str!("../../../../../api-contract/sync/probe.registry.json");
    let probe = text(&json(probe));
    let (before, unbranch) = probe.split_once(r#""name":"probe.unbranch""#).unwrap();
    let unbranch = unbranch.replacen(r#""scope":"product:probe""#, r#""scope":"overlay""#, 1);
    let registry = json(&format!(r#"{before}"name":"probe.unbranch"{unbranch}"#));
    let registry = Arc::new(Registry::load(&registry).unwrap());

    let asked = |tree: &str| {
        let watch = Arc::new(Watch::default());
        let rummaging = Rummaging {
            registry: Arc::clone(&registry),
            tree: TreeId::new("b_0000000b").unwrap(),
        };
        let engine = ProbeEngine::new(
            &four_trees(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            Binding::new(
                Arc::clone(&registry),
                ProbeRules::new(&registry).unwrap(),
                ProbeCommands::new(&registry).unwrap(),
                rummaging,
                ProbeElsewhere::new(),
                ProbeProjection::new(&registry).unwrap(),
                ProbeBinding::REVISIONS_KEPT,
            )
            .unwrap(),
            InlineRuntime::new(),
        )
        .unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let unbranch = json(&format!(
            r#"{{"scope": "self/overlay/{tree}", "cmd": {{"name": "probe.unbranch", "args": {{
                "input": {{"parent": "b_0000000a", "child": "b_0000000b", "title": "Plan"}},
                "evidence": {{"expectedEpoch": "ep-1",
                    "ownedFields": [{{"target": {{"scope": "tree/{tree}", "t": "tag", "id": "oak", "slot": {{"kind": "field", "name": "label"}}}},
                        "version": {{"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}}}],
                    "unchangedCreatedRecords": [], "unchangedCreatedScopes": []}}}}}}}}"#
        ));
        let admitted = finished(engine.admit(&john, &replica('a', 1), &unbranch)).unwrap();
        (outcomes(&admitted), watch.calls())
    };

    let johns_own = "b_00000004";
    let janes_open = "b_00000003";
    assert_eq!(
        [johns_own, janes_open].map(asked),
        [
            (
                "applied".to_string(),
                vec![
                    "write",
                    "replicas.bind",
                    "scopes.find",
                    "scopes.lock",
                    "scopes.lock",
                    "scopes.find",
                    "rows.lock_ids",
                    "scopes.find",
                    "scopes.lock",
                    "rows.lock",
                    "product.write",
                    "commit"
                ]
            ),
            (
                "applied".to_string(),
                vec![
                    "write",
                    "replicas.bind",
                    "scopes.find",
                    "scopes.lock",
                    "scopes.lock",
                    "scopes.find",
                    "rows.lock_ids",
                    "scopes.find",
                    "rows.find",
                    "product.write",
                    "commit"
                ]
            ),
        ]
    );
}

#[test]
fn a_restore_reads_its_records_in_the_one_call_of_step_5_and_an_inverse_its_scopes_then_its_rows() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        &johns_plan(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();

    let restored = finished(engine.admit(
        &john,
        &replica('a', 1),
        &restore_title("Big task", "1000:0:srv"),
    ));
    let restores_calls = watch.calls();

    let branched = finished(engine.admit(&john, &replica('a', 2), &branch())).unwrap();
    watch.clear();
    let unbranched = unbranch(&evidence(&branched));
    let undone = finished(engine.admit(&john, &replica('a', 3), &unbranched));
    let inverses_calls = watch.calls();

    assert_eq!(
        [restored, undone].map(|undo| outcomes(&undo.unwrap())),
        ["applied"; 2]
    );
    assert_eq!(
        restores_calls,
        [
            "write",
            "replicas.bind",
            "scopes.lock",
            "rows.lock",
            "product.write",
            "commit",
        ]
    );
    assert_eq!(
        inverses_calls,
        [
            "write",
            "replicas.bind",
            "scopes.lock",
            "scopes.find",
            "scopes.lock",
            "scopes.lock",
            "rows.lock",
            "scopes.lock",
            "scopes.lock_governed",
            "product.write",
            "commit",
        ]
    );
}

// Rules that follow a restore: a card's title it writes back becomes the title of the tree of `board`.
struct Following {
    board: TreeId,
    binding: ProbeBinding,
}

impl ResolvedPart for Following {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.binding.registry().fingerprint())
    }
}

impl<T: Send> Rules<T> for Following {
    async fn declare<D: Discovery<T>>(
        &self,
        intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let card = self.binding.registry().type_decl("card").unwrap().id();
        let title = Slot::Field("title".into());
        let retitles_a_card = intent
            .restorable_slots()
            .iter()
            .any(|(record, slot)| record.type_id() == card && *slot == title);

        let tree = retitles_a_card.then(|| ScopeKey::tree(&self.board));
        Ok(Declared::new(tree.into_iter().collect()))
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        joined: &[Change],
        _locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        let mut effects = Effects::new();
        for change in joined {
            let meta = self.binding.registry().type_decl("meta").unwrap();
            let title = change.after().type_decl().field("title").unwrap();
            let title = change.after().record().lattices().register(title).unwrap();
            let titled = ServerDelta::new(Arc::clone(meta), RecordId::named("meta"))
                .with_register(
                    meta.field("title").unwrap(),
                    title.value().clone(),
                    WriteStamp::Minted,
                )
                .unwrap();
            effects.push(ScopeKey::tree(&self.board), titled);
        }
        Ok(effects)
    }
}

#[test]
fn a_rule_declares_the_scopes_a_restore_reaches_as_it_does_for_the_deltas_of_an_intent() {
    let binding = ProbeBinding::new().unwrap();
    let registry = Arc::clone(binding.registry());
    let rules = Following {
        board: TreeId::new("b_00000001").unwrap(),
        binding,
    };
    let engine = ProbeEngine::new(
        &johns_plan(),
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        Binding::new(
            Arc::clone(&registry),
            rules,
            ProbeCommands::new(&registry).unwrap(),
            ProbeInverses::new(&registry).unwrap(),
            ProbeElsewhere::new(),
            ProbeProjection::new(&registry).unwrap(),
            ProbeBinding::REVISIONS_KEPT,
        )
        .unwrap(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();

    let restored = finished(engine.admit(
        &john,
        &replica('a', 1),
        &restore_title("Big task", "1000:0:srv"),
    ));

    let dumped = json(&engine.dumped().unwrap());
    let rows = dumped.get("rows").and_then(|rows| rows.get("tree:b_00000001")).unwrap();
    let titles = rows.as_array().unwrap().iter().map(|row| text(row.get("f").unwrap()));
    assert_eq!(outcomes(&restored.unwrap()), "applied");
    assert_eq!(
        titles.collect::<Vec<String>>(),
        [r#"{"title":["Big task","1000000:1:srv"]}"#]
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn restores_and_inverses_leave_in_postgres_the_answers_and_the_state_they_leave_in_memory() {
    with_database("restores_parity", async |options, _| {
        let state = johns_plan();
        let now = EpochMs::new(1_000_000).unwrap();
        let watch = Arc::new(Watch::default());
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let in_memory =
            ProbeEngine::new(&state, now, &watch, binding(), InlineRuntime::new()).unwrap();
        let in_postgres = ProbeEngine::in_postgres(
            options,
            &state,
            now,
            &watch,
            binding(),
            InlineRuntime::new(),
        );
        let in_postgres = in_postgres.await.unwrap();
        let john = AccountId::new("John Doe").unwrap();

        let branched = in_memory.admit(&john, &replica('a', 1), &branch()).await.unwrap();
        let branched_there = in_postgres.admit(&john, &replica('a', 1), &branch()).await.unwrap();
        assert_eq!(branched_there, branched);

        let unbranch = unbranch(&evidence(&branched));
        let calls = [
            unbranch.clone(),
            unbranch,
            restore_title("Big task", "1000:0:srv"),
            json(
                r#"{"scope": "self/probe", "cmd": {"name": "probe.restore", "args": {"expectedEpoch": "ep-1", "operations": [
                    {"kind": "createRecord", "t": "card", "id": "card0002", "values": {"f": {"title": "New task"}}},
                    {"kind": "createRecord", "t": "card", "id": "card0001", "values": {"f": {"title": "New task"}}}]}}}"#,
            ),
            json(
                r#"{"scope": "self/probe", "cmd": {"name": "probe.restore", "args": {"expectedEpoch": "ep-1", "operations": [
                    {"kind": "createdRecord", "t": "card", "id": "card0002", "rowSeq": 6, "footprint": [
                        {"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000000:3:srv"}},
                        {"slot": {"kind": "life"}, "version": {"kind": "stamp", "stamp": "1000000:3:srv"}},
                        {"slot": {"kind": "field", "name": "title"}, "version": {"kind": "stamp", "stamp": "1000000:3:srv"}}]}]}}}"#,
            ),
        ];
        let mut memory_answers = Vec::new();
        let mut postgres_answers = Vec::new();
        for (call, n) in calls.iter().zip(2..) {
            memory_answers.push(in_memory.admit(&john, &replica('a', n), call).await.unwrap());
            postgres_answers.push(in_postgres.admit(&john, &replica('a', n), call).await.unwrap());
        }

        let lines: Vec<String> = memory_answers.iter().map(outcomes).collect();
        assert_eq!(
            lines,
            [
                "applied",
                "refused scope-dead",
                "applied",
                "applied, record-present",
                "applied",
            ]
        );
        assert_eq!(postgres_answers, memory_answers);
        assert_eq!(
            in_postgres.dumped().await.unwrap(),
            in_memory.dumped().unwrap()
        );
    })
    .await;
}

// Two servers over one database: the phone's call holds at its commit until the laptop's waits for its lock.
async fn raced(
    database: &str,
    calls: impl FnOnce(&Json) -> [Json; 2],
) -> ([Result<Admitted, Unanswered>; 2], Json) {
    let mut left = None;
    with_database(database, async |options, pool| {
        let state = johns_plan();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let first_watch = Arc::new(Watch::default());
        let first_server = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &first_watch,
            binding(),
            TokioRuntime::new(),
        );
        let first_server = first_server.await.unwrap();
        let second_watch = Arc::new(Watch::default());
        let runtime = TokioRuntime::new();
        let second_server = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            now,
            &second_watch,
            binding(),
            runtime,
        );
        let second_server = second_server.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let branched = first_server.admit(&john, &replica('a', 1), &branch()).await.unwrap();
        let [phones_call, laptops_call] = calls(&evidence(&branched));
        first_watch.clear();

        let before_commit = Arc::new(Mutex::new(()));
        let held = Arc::clone(&before_commit).lock_owned().await;
        first_watch.pause("commit", before_commit);

        let phones_origin = replica('a', 2);
        let phone = first_server.admit(&john, &phones_origin, &phones_call);
        let laptop = async {
            first_watch.reach_pause().await;
            second_server.admit(&john, &replica('b', 1), &laptops_call).await
        };
        let (phone, laptop, ()) = tokio::join!(
            phone,
            laptop,
            let_go_at_a_lock_wait(&pool, &["advisory"], held)
        );

        let state = json(&second_server.dumped().await.unwrap());
        left = Some(([phone, laptop], state));
    })
    .await;
    left.unwrap()
}

// A field of a record in a state's scope, as its row holds it.
fn held_field(state: &Json, scope: &str, id: &str, name: &str) -> String {
    let rows = state.get("rows").and_then(|rows| rows.get(scope)).unwrap().as_array().unwrap();
    let row = rows.iter().find(|row| row.get("id").and_then(Json::as_str) == Some(id)).unwrap();
    text(row.get("f").and_then(|fields| fields.get(name)).unwrap())
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_undo_racing_another_devices_write_to_its_slot_holds_and_is_joined_or_skips_after_it() {
    let undo = restore_title("Earlier task", "1000:0:srv");
    let write = json(
        r#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "1000:0:srv",
            "f": {"title": ["Later task", "1000001:0:r_bbbbbbbbbbbb"]}}]}"#,
    );

    let (undone_first, after_undo) =
        raced("undo_then_write", |_| [undo.clone(), write.clone()]).await;
    let (written_first, after_write) = raced("write_then_undo", |_| [write, undo]).await;

    let [undone, written] = undone_first.map(Result::unwrap);
    assert_eq!(outcomes(&undone), "applied");
    assert_eq!(written.code(), "ok");

    let [written, undone] = written_first.map(Result::unwrap);
    assert_eq!(written.code(), "ok");
    assert_eq!(outcomes(&undone), "version-changed");

    let titles = [&after_undo, &after_write]
        .map(|state| held_field(state, "acct:John Doe/probe", "card0001", "title"));
    assert_eq!(titles, [r#"["Later task","1000001:0:r_bbbbbbbbbbbb"]"#; 2]);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_unbranch_racing_a_write_into_its_tree_kills_the_tree_before_it_or_skips_after_it() {
    let write = json(
        r#"{"scope": "tree/b_00000002", "d": [{"t": "tag", "id": "oak", "born": "5000:0:r_bbbbbbbbbbbb",
            "life": ["alive", "5000:0:r_bbbbbbbbbbbb"], "f": {"label": ["Oak", "5000:0:r_bbbbbbbbbbbb"]}}]}"#,
    );

    let (undone_first, after_undo) = raced("unbranch_then_write", |evidence| {
        [unbranch(evidence), write.clone()]
    })
    .await;
    let (written_first, after_write) = raced("write_then_unbranch", |evidence| {
        [write.clone(), unbranch(evidence)]
    })
    .await;

    let [undone, written] = undone_first.map(Result::unwrap);
    assert_eq!(outcomes(&undone), "applied");
    assert_eq!(written.code(), "scope-dead");

    let [written, undone] = written_first.map(Result::unwrap);
    assert_eq!(written.code(), "ok");
    assert_eq!(outcomes(&undone), "scope-changed");

    let trees = [&after_undo, &after_write].map(|state| {
        let scopes = state.get("scopes").unwrap();
        let child = scopes.get("tree:b_00000002").and_then(|tree| tree.get("state")).unwrap();
        let title = held_field(state, "tree:b_00000001", "meta", "title");
        format!("{} under {title}", child.as_str().unwrap())
    });
    assert_eq!(
        trees,
        [
            r#"dead under ["Plan","1000000:1:srv"]"#,
            r#"alive under ["Big plan","1000000:0:srv"]"#
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_unbranch_racing_its_owners_mark_in_the_tree_kills_the_tree_before_it_or_skips_after_it()
{
    let mark = json(
        r#"{"scope": "self/overlay/b_00000002", "d": [{"t": "mark", "id": "oak",
            "f": {"done": [true, "5000:0:r_bbbbbbbbbbbb"]}}]}"#,
    );

    let (undone_first, after_undo) = raced("unbranch_then_mark", |evidence| {
        [unbranch(evidence), mark.clone()]
    })
    .await;
    let (marked_first, after_mark) = raced("mark_then_unbranch", |evidence| {
        [mark.clone(), unbranch(evidence)]
    })
    .await;

    let [undone, marked] = undone_first.map(Result::unwrap);
    assert_eq!(outcomes(&undone), "applied");
    assert_eq!(marked.code(), "scope-dead");

    let [marked, undone] = marked_first.map(Result::unwrap);
    assert_eq!(marked.code(), "ok");
    assert_eq!(outcomes(&undone), "scope-changed");

    let left = [&after_undo, &after_mark].map(|state| {
        let scopes = state.get("scopes").unwrap();
        let tree = scopes.get("tree:b_00000002").and_then(|tree| tree.get("state")).unwrap();
        let overlay = scopes.get("acct:John Doe/overlay/b_00000002").map_or_else(
            || "no overlay".to_string(),
            |overlay| format!("its overlay at seq {}", text(overlay.get("seq").unwrap())),
        );
        format!("{} with {overlay}", tree.as_str().unwrap())
    });
    assert_eq!(
        left,
        ["dead with no overlay", "alive with its overlay at seq 1"]
    );
}

// John's open boards, b_00000002 branched off b_00000001, and Bob, who reads them.
fn johns_open_boards() -> String {
    let zero = "0".repeat(64);
    format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 0, "counter": 0}},
            "accounts": {{"John Doe": {{"name": "John Doe"}}, "Bob Doe": {{"name": "Bob Doe"}}}},
            "scopes": {{
                "acct:John Doe/probe": {{"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {{}}, "digest": "{zero}"}},
                "tree:b_00000001": {{"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {{}}, "digest": "{zero}",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}},
                "tree:b_00000002": {{"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {{}}, "digest": "{zero}",
                    "governedBy": "acct:John Doe/probe#board#b_00000002"}}}},
            "rows": {{
                "acct:John Doe/probe": [
                    {{"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv", "seq": 1, "rc": 1000, "ru": 1000}},
                    {{"t": "board", "id": "b_00000002", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv", "seq": 1, "rc": 1000, "ru": 1000}}],
                "tree:b_00000001": [
                    {{"t": "meta", "id": "meta", "f": {{"title": ["Plan", "1000:0:srv"], "visibility": ["public", "1000:0:srv"]}},
                      "seq": 1, "rc": 1000, "ru": 1000}}],
                "tree:b_00000002": [
                    {{"t": "meta", "id": "meta", "f": {{"title": ["Big plan", "1000:0:srv"], "visibility": ["public", "1000:0:srv"]}},
                      "seq": 1, "rc": 1000, "ru": 1000}}]}}}}"#
    )
}

// The deadlocks PostgreSQL has counted in the test's database, once every backend has reported its own.
async fn deadlocks(pool: &PgPool) -> i64 {
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let counted = sqlx::query_scalar(
        "select deadlocks from pg_stat_database where datname = current_database()",
    );
    counted.fetch_one(pool).await.unwrap()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_strangers_branch_naming_the_trees_an_unbranch_holds_is_answered_without_waiting_for_it()
{
    let undo = unbranch(&json(
        r#"{"expectedEpoch": "ep-1", "ownedFields": [],
            "unchangedCreatedRecords": [{"record": {"scope": "self/probe", "t": "board", "id": "b_00000002"}, "rowSeq": 1,
                "footprint": [{"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000:0:srv"}},
                              {"slot": {"kind": "life"}, "version": {"kind": "stamp", "stamp": "1000:0:srv"}}]}],
            "unchangedCreatedScopes": [{"scope": "tree/b_00000002", "seq": 1}]}"#,
    ));
    let strangers_branch = json(
        r#"{"scope": "self/probe", "cmd": {"name": "probe.branch",
            "args": {"parent": "b_00000001", "child": "b_00000002", "title": "Copy"}}}"#,
    );

    let mut left = None;
    with_database("unbranch_and_strangers_branch", async |options, pool| {
        let boards = johns_open_boards();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let johns_watch = Arc::new(Watch::default());
        let johns_server = ProbeEngine::in_postgres(
            options.clone(),
            &boards,
            now,
            &johns_watch,
            binding(),
            TokioRuntime::new(),
        );
        let johns_server = johns_server.await.unwrap();
        let bobs_watch = Arc::new(Watch::default());
        let bobs_server = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            now,
            &bobs_watch,
            binding(),
            TokioRuntime::new(),
        );
        let bobs_server = bobs_server.await.unwrap();
        let deadlocks_before = deadlocks(&pool).await;

        let past_the_trees = Arc::new(Mutex::new(()));
        let held = Arc::clone(&past_the_trees).lock_owned().await;
        johns_watch.pause_after(2, "scopes.lock", past_the_trees);

        let john = AccountId::new("John Doe").unwrap();
        let bob = AccountId::new("Bob Doe").unwrap();
        let johns_origin = replica('a', 1);
        let johns = johns_server.admit(&john, &johns_origin, &undo);
        let bobs = async {
            johns_watch.reach_pause().await;
            let bobs = bobs_server.admit(&bob, &replica('b', 1), &strangers_branch).await;
            drop(held);
            bobs
        };
        let (johns, bobs) = tokio::join!(johns, bobs);

        let deadlocks_after = deadlocks(&pool).await;
        left = Some((
            [johns, bobs],
            johns_watch.calls(),
            deadlocks_after - deadlocks_before,
        ));
    })
    .await;
    let ([johns, bobs], johns_calls, deadlocks) = left.unwrap();

    assert_eq!(outcomes(&johns.unwrap()), "applied");
    assert_eq!(bobs.unwrap().code(), "forbidden");
    assert_eq!(
        johns_calls,
        [
            "write",
            "replicas.bind",
            "scopes.lock",
            "scopes.find",
            "scopes.lock",
            "scopes.lock",
            "rows.lock",
            "scopes.lock",
            "scopes.lock_governed",
            "product.write",
            "commit"
        ]
    );
    assert_eq!(deadlocks, 0);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_inverse_holds_the_evidence_its_caller_owns_alone_and_waits_for_no_tree_it_may_not_write()
 {
    with_database("evidence_locks", async |options, pool| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let first_watch = Arc::new(Watch::default());
        let first_server = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &first_watch,
            binding(),
            TokioRuntime::new(),
        );
        let first_server = first_server.await.unwrap();
        let second_watch = Arc::new(Watch::default());
        let runtime = TokioRuntime::new();
        let second_server = ProbeEngine::beside(options, PgPoolOptions::new(), now, &second_watch, binding(), runtime);
        let second_server = second_server.await.unwrap();

        // An inverse into `parent` and a tree no scope holds, its evidence naming the boards and oaks of `trees`.
        let names = |parent: &str, trees: &[&str]| {
            let owned = trees.iter().map(|tree| {
                format!(
                    r#"{{"target": {{"scope": "tree/{tree}", "t": "tag", "id": "oak", "slot": {{"kind": "field", "name": "label"}}}},
                        "version": {{"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}}}"#
                )
            });
            let boards = trees.iter().chain(&["b_0000000b"]).map(|tree| {
                format!(
                    r#"{{"record": {{"scope": "self/probe", "t": "board", "id": "{tree}"}}, "rowSeq": 1,
                        "footprint": [{{"slot": {{"kind": "born"}}, "version": {{"kind": "stamp", "stamp": "1000:0:srv"}}}}]}}"#
                )
            });
            let scopes = trees.iter().chain(&["b_0000000b"]);
            let scopes = scopes.map(|tree| format!(r#"{{"scope": "tree/{tree}", "seq": 2}}"#));
            json(&format!(
                r#"{{"scope": "self/probe", "cmd": {{"name": "probe.unbranch", "args": {{
                    "input": {{"parent": "{parent}", "child": "b_0000000b", "title": "Plan"}},
                    "evidence": {{"expectedEpoch": "ep-1", "ownedFields": [{}],
                        "unchangedCreatedRecords": [{}], "unchangedCreatedScopes": [{}]}}}}}}}}"#,
                owned.collect::<Vec<String>>().join(", "),
                boards.collect::<Vec<String>>().join(", "),
                scopes.collect::<Vec<String>>().join(", ")
            ))
        };
        let relabels = |tree: &str| {
            json(&format!(
                r#"{{"scope": "tree/{tree}", "d": [{{"t": "tag", "id": "oak", "born": "1000:0:r_bbbbbbbbbbbb",
                    "f": {{"label": ["Old oak", "5000:0:r_bbbbbbbbbbbb"]}}}}]}}"#
            ))
        };
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();

        let before_commit = Arc::new(Mutex::new(()));
        let held = Arc::clone(&before_commit).lock_owned().await;
        first_watch.pause("commit", before_commit);
        let johns_origin = replica('a', 1);
        let names_janes = names("b_00000001", &["b_00000001", "b_00000003"]);
        let johns_call = first_server.admit(&john, &johns_origin, &names_janes);
        let janes_calls = async {
            first_watch.reach_pause().await;
            let private = relabels("b_00000001");
            let open = relabels("b_00000003");
            let from_open = json(
                r#"{"scope": "self/probe", "cmd": {"name": "probe.branch", "args": {
                    "parent": "b_00000003", "child": "b_00000005", "title": "Big plan"}}}"#,
            );
            let private = second_server.admit(&jane, &replica('c', 1), &private).await;
            let open = second_server.admit(&jane, &replica('c', 2), &open).await;
            let from_open = second_server.admit(&jane, &replica('c', 3), &from_open).await;
            drop(held);
            [private, open, from_open]
        };
        let (johns, janes) = tokio::join!(johns_call, janes_calls);
        assert_eq!(outcomes(&johns.unwrap()), "version-changed");
        assert_eq!(janes.map(|answer| answer.unwrap().code().to_string()), ["ok"; 3]);

        let before_commit = Arc::new(Mutex::new(()));
        let held = Arc::clone(&before_commit).lock_owned().await;
        first_watch.pause("commit", before_commit);
        let phones_origin = replica('a', 2);
        let names_his_own = names("b_0000000a", &["b_00000004"]);
        let phone = first_server.admit(&john, &phones_origin, &names_his_own);
        let laptop = async {
            first_watch.reach_pause().await;
            second_server.admit(&john, &replica('b', 1), &relabels("b_00000004")).await
        };
        let (phone, laptop, ()) = tokio::join!(phone, laptop, let_go_at_a_lock_wait(&pool, &["advisory"], held));
        assert_eq!(outcomes(&phone.unwrap()), "record-changed");
        assert_eq!(laptop.unwrap().code(), "ok");

        let before_commit = Arc::new(Mutex::new(()));
        let held = Arc::clone(&before_commit).lock_owned().await;
        first_watch.pause("commit", before_commit);
        let closes = json(
            r#"{"scope": "tree/b_00000003", "d": [{"t": "meta", "id": "meta",
                "f": {"visibility": ["private", null]}}]}"#,
        );
        let janes_server = Origin::Server { request: None };
        let janes_call = first_server.admit(&jane, &janes_server, &closes);
        let johns_calls = async {
            first_watch.reach_pause().await;
            let into_janes = names("b_00000003", &["b_00000004"]);
            let while_open = second_server.admit(&john, &replica('b', 2), &into_janes).await;
            drop(held);
            while_open
        };
        let (janes, johns) = tokio::join!(janes_call, johns_calls);
        assert_eq!(janes.unwrap().code(), "ok");
        assert_eq!(johns.unwrap().code(), "forbidden");

        let into_janes = names("b_00000003", &["b_00000004"]);
        let once_closed = second_server.admit(&john, &replica('b', 3), &into_janes).await;
        assert_eq!(outcomes(&once_closed.unwrap()), "version-changed");
    })
    .await;
}

// John's inverse over the oak of Jane's open tree, which she closes between his seeing it and reading the oak.
async fn answered_as_its_tree_closes(database: &str, write: Option<&Json>) -> String {
    let mut answered = None;
    with_database(database, async |options, _| {
        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let johns_watch = Arc::new(Watch::default());
        let johns_server = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &johns_watch,
            binding(),
            TokioRuntime::new(),
        );
        let johns_server = johns_server.await.unwrap();
        let janes_watch = Arc::new(Watch::default());
        let runtime = TokioRuntime::new();
        let janes_server = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            now,
            &janes_watch,
            binding(),
            runtime,
        );
        let janes_server = janes_server.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let undo = json(
            r#"{"scope": "self/probe", "cmd": {"name": "probe.unbranch", "args": {
                "input": {"parent": "b_0000000a", "child": "b_00000004", "title": "Plan"},
                "evidence": {"expectedEpoch": "ep-1",
                    "ownedFields": [{"target": {"scope": "tree/b_00000003", "t": "tag", "id": "oak", "slot": {"kind": "born"}},
                        "version": {"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}],
                    "unchangedCreatedRecords": [
                        {"record": {"scope": "tree/b_00000003", "t": "tag", "id": "oak"}, "rowSeq": 2, "footprint": [
                            {"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}},
                            {"slot": {"kind": "life"}, "version": {"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}},
                            {"slot": {"kind": "field", "name": "label"}, "version": {"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}]},
                        {"record": {"scope": "self/probe", "t": "board", "id": "b_00000004"}, "rowSeq": 1, "footprint": [
                            {"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}]}],
                    "unchangedCreatedScopes": [{"scope": "tree/b_00000004", "seq": 2}]}}}}"#,
        );
        let closes = json(
            r#"{"scope": "tree/b_00000003", "d": [{"t": "meta", "id": "meta", "f": {"visibility": ["private", null]}}]}"#,
        );

        let before_rows = Arc::new(Mutex::new(()));
        let held = Arc::clone(&before_rows).lock_owned().await;
        johns_watch.pause("rows.find", before_rows);
        let johns_origin = replica('a', 1);
        let johns_call = johns_server.admit(&john, &johns_origin, &undo);
        let janes_calls = async {
            johns_watch.reach_pause().await;
            let janes_origin = Origin::Server { request: None };
            for write in [Some(&closes), write].into_iter().flatten() {
                let written = janes_server.admit(&jane, &janes_origin, write).await;
                assert_eq!(written.unwrap().code(), "ok");
            }
            drop(held);
        };
        let (undone, ()) = tokio::join!(johns_call, janes_calls);
        answered = Some(outcomes(&undone.unwrap()));
    })
    .await;
    answered.unwrap()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_inverse_never_tells_what_was_written_into_a_tree_once_it_closed() {
    let relabels = json(
        r#"{"scope": "tree/b_00000003", "d": [{"t": "tag", "id": "oak", "born": "1000:0:r_bbbbbbbbbbbb", "f": {"label": ["Old oak", null]}}]}"#,
    );

    let closed = answered_as_its_tree_closes("closed_alone", None).await;
    let relabelled = answered_as_its_tree_closes("closed_then_relabelled", Some(&relabels)).await;

    assert_eq!([closed, relabelled], ["version-changed"; 2]);
}

// An inverse that reads the alive rows of its overlay's tree again in its undo, and writes nothing.
struct Rereading {
    tree: TreeId,
}

impl ResolvedPart for Rereading {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Inverses<T> for Rereading {
    async fn declare<D: Discovery<T>>(
        &self,
        _call: &InverseCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::new(BTreeSet::new()))
    }

    fn proves(&self, _call: &InverseCall<'_>) -> bool {
        true
    }

    async fn undo<L: Locked<T>>(
        &self,
        _call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        let tree = locked.readable(&self.tree)?;
        locked.find_alive_rows(&tree).await?;

        Ok(Undo::Applied {
            effects: Effects::new(),
            write: Vec::new(),
        })
    }
}

// John's inverse in his overlay of Jane's open tree, its evidence her oak and the tree's seq, as she retitles it at `at`.
async fn answered_as_its_owner_retitles(database: &str, at: &'static str) -> String {
    let mut answered = None;
    with_database(database, async |options, _| {
        let probe = include_str!("../../../../../api-contract/sync/probe.registry.json");
        let probe = text(&json(probe));
        let (before, unbranch) = probe.split_once(r#""name":"probe.unbranch""#).unwrap();
        let unbranch = unbranch.replacen(r#""scope":"product:probe""#, r#""scope":"overlay""#, 1);
        let registry = json(&format!(r#"{before}"name":"probe.unbranch"{unbranch}"#));
        let registry = Arc::new(Registry::load(&registry).unwrap());
        let binding = || {
            let rereading = Rereading {
                tree: TreeId::new("b_00000003").unwrap(),
            };
            Binding::new(
                Arc::clone(&registry),
                ProbeRules::new(&registry).unwrap(),
                ProbeCommands::new(&registry).unwrap(),
                rereading,
                ProbeElsewhere::new(),
                ProbeProjection::new(&registry).unwrap(),
                ProbeBinding::REVISIONS_KEPT,
            ).unwrap()
        };

        let state = four_trees();
        let now = EpochMs::new(1_000_000).unwrap();
        let johns_watch = Arc::new(Watch::default());
        let johns_server = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &johns_watch,
            binding(),
            TokioRuntime::new(),
        );
        let johns_server = johns_server.await.unwrap();
        let janes_watch = Arc::new(Watch::default());
        let janes_server = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            now,
            &janes_watch,
            binding(),
            TokioRuntime::new(),
        );
        let janes_server = janes_server.await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let undo = json(
            r#"{"scope": "self/overlay/b_00000003", "cmd": {"name": "probe.unbranch", "args": {
                "input": {"parent": "b_0000000a", "child": "b_0000000b", "title": "Plan"},
                "evidence": {"expectedEpoch": "ep-1",
                    "ownedFields": [{"target": {"scope": "tree/b_00000003", "t": "tag", "id": "oak", "slot": {"kind": "field", "name": "label"}},
                        "version": {"kind": "stamp", "stamp": "1000:0:r_bbbbbbbbbbbb"}}],
                    "unchangedCreatedRecords": [], "unchangedCreatedScopes": [{"scope": "tree/b_00000003", "seq": 2}]}}}}"#,
        );
        let retitles = json(
            r#"{"scope": "tree/b_00000003", "d": [{"t": "meta", "id": "meta", "f": {"title": ["Grove", null]}}]}"#,
        );

        let valve = Arc::new(Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        johns_watch.pause(at, valve);
        let johns_origin = replica('a', 1);
        let johns_call = johns_server.admit(&john, &johns_origin, &undo);
        let janes_call = async {
            johns_watch.reach_pause().await;
            let janes_origin = Origin::Server { request: None };
            let written = janes_server.admit(&jane, &janes_origin, &retitles).await;
            assert_eq!(written.unwrap().code(), "ok");
            drop(held);
        };
        let (undone, ()) = tokio::join!(johns_call, janes_call);
        answered = Some(outcomes(&undone.unwrap()));
    })
    .await;
    answered.unwrap()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_inverse_answers_as_of_the_read_of_its_evidence_whether_the_owner_writes_before_it_or_after()
 {
    let before_the_evidence =
        answered_as_its_owner_retitles("retitled_before_evidence", "rows.find").await;
    let before_the_undo_reads =
        answered_as_its_owner_retitles("retitled_before_undo", "rows.find_alive").await;

    assert_eq!(
        [before_the_evidence, before_the_undo_reads],
        ["scope-changed"; 2]
    );
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_restore_of_fifty_operations_and_an_inverse_owning_fifty_fields_send_the_statements_of_one()
 {
    with_database("restore_statements", async |options, _| {
        let card = |n: u64| {
            format!(
                r#"{{"t": "card", "id": "task{n:04}", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                    "f": {{"title": ["Task {n}", "1000:0:srv"]}}, "seq": 2, "rc": 1000, "ru": 1000}}"#
            )
        };
        let cards: Vec<String> = (1..=102).map(card).collect();
        let other_cards = format!(r#"{}, {{"t": "card", "id": "card0001""#, cards.join(", "));
        let state = johns_plan()
            .replace(r#"{"t": "card", "id": "card0001""#, &other_cards)
            .replace(r#""counters": {"card": 1}"#, r#""counters": {"card": 103}"#);

        let relay = Relay::new(&options).await.unwrap();
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            relay.options().clone(),
            &state,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            InlineRuntime::new(),
        );
        let engine = engine.await.unwrap();
        let pool = engine.engine().store().store().pool();

        let restore = |tasks: Range<u64>| {
            let operations = tasks.map(|n| {
                format!(
                    r#"{{"kind": "field", "t": "card", "id": "task{n:04}", "slot": {{"kind": "field", "name": "title"}},
                        "expected": {{"kind": "stamp", "stamp": "1000:0:srv"}}, "before": "Earlier {n}"}}"#
                )
            });
            let operations: Vec<String> = operations.collect();
            json(&format!(
                r#"{{"scope": "self/probe", "cmd": {{"name": "probe.restore", "args": {{"expectedEpoch": "ep-1", "operations": [{}]}}}}}}"#,
                operations.join(", ")
            ))
        };
        let undo = |tasks: Range<u64>| {
            let owned = tasks.map(|n| {
                format!(
                    r#"{{"target": {{"scope": "self/probe", "t": "card", "id": "task{n:04}", "slot": {{"kind": "field", "name": "title"}}}},
                        "version": {{"kind": "stamp", "stamp": "900:0:srv"}}}}"#
                )
            });
            let owned: Vec<String> = owned.collect();
            unbranch(&json(&format!(
                r#"{{"expectedEpoch": "ep-1", "ownedFields": [{}],
                    "unchangedCreatedRecords": [{{"record": {{"scope": "self/probe", "t": "board", "id": "b_00000002"}}, "rowSeq": 1,
                        "footprint": [{{"slot": {{"kind": "born"}}, "version": {{"kind": "stamp", "stamp": "1000:0:srv"}}}}]}}],
                    "unchangedCreatedScopes": [{{"scope": "tree/b_00000002", "seq": 1}}]}}"#,
                owned.join(", ")
            )))
        };

        let john = AccountId::new("John Doe").unwrap();
        let calls = [restore(1..2), restore(4..54), undo(1..2), undo(1..51)];
        relay.take_once_idle(pool).await.unwrap();

        let mut answered = Vec::new();
        let mut statements = Vec::new();
        for (call, n) in calls.iter().zip(1..) {
            let answer = engine.admit(&john, &replica('a', n), call).await.unwrap();
            statements.push(relay.take_once_idle(pool).await.unwrap().statements());

            let outcomes = outcomes(&answer);
            let first = outcomes.split(", ").next().unwrap();
            answered.push(format!("{} {first}", outcomes.split(", ").count()));
        }

        assert_eq!(
            answered,
            ["1 applied", "50 applied", "1 version-changed", "1 version-changed"]
        );
        assert_eq!(statements[1], statements[0]);
        assert_eq!(statements[3], statements[2]);
    })
    .await;
}
