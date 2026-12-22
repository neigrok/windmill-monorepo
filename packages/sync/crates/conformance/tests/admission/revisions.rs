use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::seq::IntentNumber;
use sync_memory::store::MemoryStore;
use sync_memory::tables::Tables;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::ports::product::{Binding, Origin, RevisionsKept};
use sync_server::ports::store::Revision;
use sync_server::revisions::RevisionBudget;
use sync_server::runtimes::InlineRuntime;

use crate::watched::Watch;
use crate::{ProbeEngine, finished};

// The probe as a product that keeps its replaced texts within a budget.
pub(crate) fn budgeted(
    budget: RevisionBudget,
) -> Binding<ProbeRules, ProbeCommands, ProbeInverses, ProbeElsewhere, ProbeProjection> {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    Binding::new(
        Arc::clone(&registry),
        ProbeRules::new(&registry).unwrap(),
        ProbeCommands::new(&registry).unwrap(),
        ProbeInverses::new(&registry).unwrap(),
        ProbeElsewhere::new(),
        ProbeProjection::new(&registry).unwrap(),
        RevisionsKept::Within(budget),
    )
    .unwrap()
}

// A write of John's memo of a tag of his one tree, over the base told.
pub(crate) fn memo(tag: &str, text: &str, base: &str) -> Json {
    let intent = format!(
        r#"{{"scope": "self/overlay/b_00000001", "d": [{{"t": "mark", "id": "{tag}",
            "x": {{"memo": {{"text": "{text}", "base": {base}}}}}}}]}}"#
    );
    Json::parse(intent.as_bytes()).unwrap()
}

// Each kept revision as `tag rev, its text, when it was replaced`, by tag and rev.
pub(crate) fn kept_memos(revisions: &[Revision]) -> Vec<String> {
    let kept = revisions.iter().map(|revision| {
        let key = revision.key();
        let tag = key.field().row().key().id().to_json();
        format!(
            "{} {}: {} at {}",
            tag.as_str().unwrap(),
            key.rev().get(),
            revision.text(),
            revision.archived_at().get()
        )
    });
    kept.collect()
}

// John's one tree and his memos of its tags, over the memory store.
pub(crate) struct Memos {
    engine: ProbeEngine<
        MemoryStore<MemoryProbeTables>,
        ProbeRules,
        ProbeCommands,
        ProbeInverses,
        ProbeElsewhere,
        ProbeProjection,
        InlineRuntime,
    >,
    last_n: AtomicU64,
}

impl Memos {
    pub(crate) fn new(budget: RevisionBudget) -> Self {
        let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John"}}}"#;
        let engine = ProbeEngine::new(
            state,
            EpochMs::new(1000).unwrap(),
            &Arc::new(Watch::default()),
            budgeted(budget),
            InlineRuntime::new(),
        );
        let memos = Self {
            engine: engine.unwrap(),
            last_n: AtomicU64::new(0),
        };

        let board = br#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_00000001",
            "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"]}]}"#;
        let opened = memos.admit(1000, &Json::parse(board).unwrap());
        assert_eq!(opened, r#"{"s":"ok","seq":1}"#);
        memos
    }

    // The answer to John's phone, admitted by a server clock at `now`.
    pub(crate) fn admit(&self, now: u64, intent: &Json) -> String {
        let n = self.last_n.fetch_add(1, Ordering::Relaxed) + 1;
        let phone = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(n).unwrap(),
        };
        let john = AccountId::new("John Doe").unwrap();

        self.engine.wall().set(EpochMs::new(now).unwrap());
        let admitted = finished(self.engine.admit(&john, &phone, intent)).unwrap();
        Canonical::new(&admitted.to_json()).as_str().to_string()
    }

    pub(crate) fn registry(&self) -> &Arc<Registry> {
        self.engine.engine().binding().registry()
    }

    pub(crate) fn tables(&self) -> Tables<MemoryProbeTables> {
        self.engine.engine().store().store().snapshot().unwrap()
    }

    pub(crate) fn kept(&self) -> Vec<String> {
        let revisions: Vec<Revision> = self.tables().revisions().all().cloned().collect();
        kept_memos(&revisions)
    }
}

#[test]
fn a_text_replaced_eleven_times_keeps_its_last_ten_and_a_merge_over_the_dropped_one_has_no_base() {
    let ninety_days = Duration::from_secs(90 * 24 * 60 * 60);
    let memos = Memos::new(RevisionBudget::new(
        10,
        500,
        ByteCount::new(8 << 20),
        ninety_days,
    ));

    memos.admit(2000, &memo("oak", "Draft 1", r#"{"text": ""}"#));
    for draft in 2..=12 {
        let over = format!(r#"{{"rev": {}}}"#, draft - 1);
        let written = memos.admit(2000 + draft, &memo("oak", &format!("Draft {draft}"), &over));
        assert_eq!(written, format!(r#"{{"s":"ok","seq":{draft}}}"#));
    }

    assert_eq!(
        memos.kept(),
        [
            "oak 2: Draft 2 at 2003",
            "oak 3: Draft 3 at 2004",
            "oak 4: Draft 4 at 2005",
            "oak 5: Draft 5 at 2006",
            "oak 6: Draft 6 at 2007",
            "oak 7: Draft 7 at 2008",
            "oak 8: Draft 8 at 2009",
            "oak 9: Draft 9 at 2010",
            "oak 10: Draft 10 at 2011",
            "oak 11: Draft 11 at 2012",
        ]
    );

    let over_dropped = memos.admit(3000, &memo("oak", "Draft 12", r#"{"rev": 1}"#));
    let over_kept = memos.admit(3000, &memo("oak", "Draft 12", r#"{"rev": 2}"#));
    assert_eq!(over_dropped, r#"{"code":"base-unknown","s":"refused"}"#);
    assert_eq!(over_kept, r#"{"s":"ok","seq":12}"#);
}

#[test]
fn two_rows_of_one_scope_share_its_count_and_its_bytes() {
    let whole_time = Duration::from_millis(u64::MAX);
    let kept_within = |latest_per_scope: usize, bytes_per_scope: usize| {
        let bytes_per_scope = ByteCount::new(bytes_per_scope);
        let budget = RevisionBudget::new(10, latest_per_scope, bytes_per_scope, whole_time);
        let memos = Memos::new(budget);

        memos.admit(2001, &memo("oak", "Oak 1", r#"{"text": ""}"#));
        memos.admit(2002, &memo("elm", "Elm 2", r#"{"text": ""}"#));
        memos.admit(2003, &memo("oak", "Oak 3", r#"{"rev": 1}"#));
        memos.admit(2004, &memo("elm", "Elm 4", r#"{"rev": 2}"#));
        memos.admit(2005, &memo("oak", "Oak 5", r#"{"rev": 3}"#));
        memos.admit(2006, &memo("elm", "Elm 6", r#"{"rev": 4}"#));
        memos.kept()
    };

    let newest_three = [
        "elm 2: Elm 2 at 2004",
        "elm 4: Elm 4 at 2006",
        "oak 3: Oak 3 at 2005",
    ];
    assert_eq!(kept_within(3, 1000), newest_three);
    assert_eq!(kept_within(500, 15), newest_three);
}

#[test]
fn an_admission_that_replaces_two_texts_prunes_both() {
    let both = |text: &str, base: &str| {
        let intent = format!(
            r#"{{"scope": "self/overlay/b_00000001", "d": [
                {{"t": "mark", "id": "oak", "x": {{"memo": {{"text": "Oak {text}", "base": {base}}}}}}},
                {{"t": "mark", "id": "elm", "x": {{"memo": {{"text": "Elm {text}", "base": {base}}}}}}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let kept_within = |latest_per_field: usize, latest_per_scope: usize| {
        let whole_time = Duration::from_millis(u64::MAX);
        let bytes_per_scope = ByteCount::new(1000);
        let budget = RevisionBudget::new(
            latest_per_field,
            latest_per_scope,
            bytes_per_scope,
            whole_time,
        );
        let memos = Memos::new(budget);

        memos.admit(2001, &both("1", r#"{"text": ""}"#));
        memos.admit(2002, &both("2", r#"{"rev": 1}"#));
        memos.admit(2003, &both("3", r#"{"rev": 2}"#));
        memos.kept()
    };

    assert_eq!(
        kept_within(1, 500),
        ["elm 2: Elm 2 at 2003", "oak 2: Oak 2 at 2003"]
    );
    assert_eq!(
        kept_within(10, 3),
        [
            "elm 1: Elm 1 at 2002",
            "elm 2: Elm 2 at 2003",
            "oak 2: Oak 2 at 2003",
        ]
    );
}

// The last write replaces no text, so however late it comes it prunes nothing.
#[test]
fn a_replaced_text_goes_past_its_age_and_only_as_another_is_replaced() {
    let budget = RevisionBudget::new(10, 500, ByteCount::new(1000), Duration::from_millis(1000));
    let memos = Memos::new(budget);

    memos.admit(2000, &memo("oak", "Oak 1", r#"{"text": ""}"#));
    memos.admit(2000, &memo("oak", "Oak 2", r#"{"rev": 1}"#));
    memos.admit(3000, &memo("oak", "Oak 3", r#"{"rev": 2}"#));
    let at_its_age = memos.kept();
    memos.admit(3001, &memo("oak", "Oak 4", r#"{"rev": 3}"#));
    let past_its_age = memos.kept();
    memos.admit(9000, &memo("elm", "Elm 5", r#"{"text": ""}"#));
    let after_a_first_text = memos.kept();

    assert_eq!(at_its_age, ["oak 1: Oak 1 at 2000", "oak 2: Oak 2 at 3000"]);
    assert_eq!(
        past_its_age,
        ["oak 2: Oak 2 at 3000", "oak 3: Oak 3 at 3001"]
    );
    assert_eq!(after_a_first_text, past_its_age);
}
