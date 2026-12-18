use std::fs;

use sync_conformance::corpus::{CorpusFile, Document};
use sync_conformance::families::admit::{AdmitVector, admitted};
use sync_conformance::names::CorpusPath;
use sync_conformance::postgres::InPostgres;
use sync_conformance::relay::Sent;
use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::support::{RailsAdmission, replaced, with_postgres};

// The one vector of this text admitted, beside what it sent through the relay: the seeding and the dump go around it.
async fn admitted_counted(stores: &InPostgres, vectors: &str) -> (Sent, Json) {
    let path = CorpusPath::new("reads.json");
    let file = CorpusFile::new(
        path.clone(),
        Document::new(&path, vectors.as_bytes()).unwrap(),
    );
    let vector = &file.vectors().unwrap()[0];
    let admission = AdmitVector::new(&file, vector).unwrap();

    stores.relay().take();
    let answer = admitted(&RailsAdmission, &admission, vector, stores).await;
    (stores.relay().take(), answer)
}

// thread0001's death on an account of so many threads, each of 100 messages, a proposal and a write fate.
fn thread_death(threads: usize) -> String {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let born = format!(
        r#""life": ["alive", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100"#
    );

    let mut messages = Vec::new();
    let mut proposals = Vec::new();
    let mut threads_held = Vec::new();
    let mut write_fates = Vec::new();
    for thread in 1..=threads {
        for message in 1..=100 {
            messages.push(format!(
                r#"{{"t": "coachMessage", "id": "message{thread:03}{message:03}", {born}, "f": {{"at": [1000, "{stamp}"], "role": ["person", "{stamp}"], "text": ["Plan my week", "{stamp}"], "threadId": ["thread{thread:04}", "{stamp}"]}}}}"#
            ));
        }
        proposals.push(format!(
            r#"{{"t": "coachProposal", "id": "proposal{thread:03}", {born}, "f": {{"messageId": ["message{thread:03}100", "{stamp}"], "threadId": ["thread{thread:04}", "{stamp}"], "treeId": ["t_0000000000000001", "{stamp}"]}}}}"#
        ));
        threads_held.push(format!(
            r#"{{"t": "coachThread", "id": "thread{thread:04}", {born}, "f": {{"title": ["Big plan", "{stamp}"], "treeId": [null, "{stamp}"]}}}}"#
        ));
        write_fates.push(format!(
            r#"{{"t": "coachWriteFate", "id": "fate{thread:04}", {born}, "f": {{"fate": ["undone", "{stamp}"], "messageId": ["message{thread:03}100", "{stamp}"], "receipt": [0, "{stamp}"]}}}}"#
        ));
    }
    let rows = [messages, proposals, threads_held, write_fates].concat().join(", ");

    format!(
        r#"[{{"name": "thread0001 dies", "expect": {{}}, "input": {{
            "state": {{"epoch": "ep-1", "clock": {{"ms": 3000, "counter": 0}}, "accounts": {{"A": {{"name": "John Doe"}}}},
                "scopes": {{"acct:A/roadmap": {{"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000"}}}},
                "rows": {{"acct:A/roadmap": [{rows}]}}}},
            "origin": {{"kind": "replica", "account": "A", "replica": "rp_0000000000000000000000000000000a", "n": 1}},
            "intent": {{"scope": "self/roadmap", "d": [
                {{"t": "coachThread", "id": "thread0001", "born": "{stamp}", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]}}
            ]}},
            "serverNow": 10000
        }}}}]"#
    )
}

// A root's death one step of a second roadmap opens, beside more roadmaps, his overlays holding pointers at a third.
fn roadmap_death(roadmaps: usize, pointers: usize) -> String {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let alive = format!(r#""life": ["alive", "{stamp}"], "seq": 1, "rc": 100, "ru": 100"#);
    let born = format!(r#"{alive}, "born": "{stamp}""#);
    let zero = "0".repeat(64);

    let trees: Vec<String> = (1..=3 + roadmaps).map(|tree| format!("t_{tree:016x}")).collect();
    let tree_records: Vec<String> =
        trees.iter().map(|tree| format!(r#"{{"t": "tree", "id": "{tree}", {born}}}"#)).collect();
    let tree_scopes: Vec<String> = trees
        .iter()
        .map(|tree| {
            let nodes = if tree == "t_0000000000000002" { r#"{"node": 1}"# } else { "{}" };
            format!(
                r#""tree:{tree}": {{"kind": "tree", "owner": "A", "state": "alive", "seq": 1, "counters": {nodes},
                    "digest": "{zero}", "governedBy": "acct:A/roadmap#tree#{tree}"}}"#
            )
        })
        .collect();

    let opener = format!(
        r#"{{"t": "pointer", "id": "opener", {alive}, "f": {{"opens": ["t_0000000000000001", "{stamp}"]}}}}"#
    );
    let others: Vec<String> = (1..=pointers)
        .map(|step| {
            format!(
                r#"{{"t": "pointer", "id": "step{step:03}", {alive}, "f": {{"opens": ["t_0000000000000003", "{stamp}"]}}}}"#
            )
        })
        .collect();
    let crowded_trees = match pointers {
        0 => &trees[..0],
        _ => &trees[3..],
    };
    let overlaid =
        ["t_0000000000000002"].into_iter().chain(crowded_trees.iter().map(String::as_str));
    let overlays: Vec<String> = overlaid
        .clone()
        .map(|tree| {
            format!(
                r#""acct:A/overlay/{tree}": {{"kind": "overlay", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                    "digest": "{zero}", "governedBy": "tree:{tree}"}}"#
            )
        })
        .collect();
    let overlay_rows: Vec<String> = overlaid
        .map(|tree| {
            let held: Vec<&str> = match tree {
                "t_0000000000000002" => {
                    [opener.as_str()].into_iter().chain(others.iter().map(String::as_str)).collect()
                }
                _ => others.iter().map(String::as_str).collect(),
            };
            format!(r#""acct:A/overlay/{tree}": [{}]"#, held.join(", "))
        })
        .collect();

    format!(
        r#"[{{"name": "t_0000000000000001 dies", "expect": {{}}, "input": {{
            "state": {{"epoch": "ep-1", "clock": {{"ms": 3000, "counter": 0}}, "accounts": {{"A": {{"name": "John Doe"}}}},
                "scopes": {{
                    "acct:A/roadmap": {{"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                        "digest": "{zero}"}},
                    {}, {}}},
                "rows": {{
                    {},
                    "acct:A/roadmap": [{}],
                    "tree:t_0000000000000002": [{{"t": "node", "id": "opener", {born}, "f": {{"label": ["Big task", "{stamp}"]}}}}]}}}},
            "origin": {{"kind": "replica", "account": "A", "replica": "rp_0000000000000000000000000000000a", "n": 1}},
            "intent": {{"scope": "self/roadmap", "d": [
                {{"t": "tree", "id": "t_0000000000000001", "born": "{stamp}", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]}}
            ]}},
            "serverNow": 10000
        }}}}]"#,
        overlays.join(", "),
        tree_scopes.join(", "),
        overlay_rows.join(", "),
        tree_records.join(", "),
    )
}

// A folder written on this tree of an account holding a root, a subtree of it, and so many dead roadmaps.
fn folder_write(tree: &str, dead: usize) -> String {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let held = format!(r#""seq": 1, "rc": 100, "ru": 100, "born": "{stamp}""#);

    let deleted = (1..=dead).map(|tree| {
        format!(r#"{{"t": "tree", "id": "t_000000000000d{tree:03}", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], {held}}}"#)
    });
    let standing = [
        format!(
            r#"{{"t": "tree", "id": "t_0000000000000001", "life": ["alive", "{stamp}"], {held}}}"#
        ),
        format!(
            r#"{{"t": "tree", "id": "t_0000000000000002", "life": ["alive", "{stamp}"], {held}, "f": {{"parent": [{{"tree": "t_0000000000000001", "step": "big"}}, "{stamp}"]}}}}"#
        ),
    ];
    let folder = format!(
        r#"{{"t": "folder", "id": "f_0000000000000001", "life": ["alive", "{stamp}"], {held}, "f": {{"name": ["Work", "{stamp}"]}}}}"#
    );
    let rows: Vec<String> = [folder].into_iter().chain(standing).chain(deleted).collect();
    let rows = rows.join(", ");

    format!(
        r#"[{{"name": "a folder written on {tree}", "expect": {{}}, "input": {{
            "state": {{"epoch": "ep-1", "clock": {{"ms": 3000, "counter": 0}}, "accounts": {{"A": {{"name": "John Doe"}}}},
                "scopes": {{"acct:A/roadmap": {{"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000"}}}},
                "rows": {{"acct:A/roadmap": [{rows}]}}}},
            "origin": {{"kind": "replica", "account": "A", "replica": "rp_0000000000000000000000000000000a", "n": 1}},
            "intent": {{"scope": "self/roadmap", "d": [
                {{"t": "tree", "id": "{tree}", "born": "{stamp}", "f": {{"folder": ["f_0000000000000001", "5000:0:r_aaaaaaaaaaaa"]}}}}
            ]}},
            "serverNow": 10000
        }}}}]"#
    )
}

// The rails corpus's first planting, on an account holding so many more dead roadmaps.
fn planting(dead: usize) -> String {
    let corpus = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/roadmap/sync/corpus/admit.json"
    );
    let vectors = Json::parse(&fs::read(corpus).unwrap()).unwrap();
    let name = "createSubtree plants a subtree: its record and place, its meta one deeper with the reach above, the genesis kinds and the step's branch";
    let vector = vectors
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| vector.get("name").and_then(Json::as_str) == Some(name))
        .unwrap();

    let path = ["input", "state", "rows", "acct:A/roadmap"];
    let held =
        path.iter().try_fold(vector, |json, member| json.get(member)).and_then(Json::as_array);
    let deleted = (1..=dead).map(|tree| {
        let row = format!(
            r#"{{"t": "tree", "id": "t_000000000000d{tree:03}", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 100, "ru": 100}}"#
        );
        Json::parse(row.as_bytes()).unwrap()
    });
    let rows: Vec<Json> = held.unwrap().iter().cloned().chain(deleted).collect();

    let planted = replaced(vector, &path, Json::Array(rows.into()));
    Canonical::new(&Json::Array(vec![planted].into())).as_str().to_owned()
}

#[tokio::test]
async fn a_thread_s_death_reads_its_own_conversation_however_many_the_account_holds() {
    let (alone, lone_answer) = with_postgres("lone_thread", async |stores| {
        admitted_counted(stores, &thread_death(1)).await
    })
    .await;
    let (crowded, crowded_answer) = with_postgres("crowded_threads", async |stores| {
        admitted_counted(stores, &thread_death(100)).await
    })
    .await;

    let result =
        |answer: &Json| Canonical::new(answer.get("result").unwrap_or(answer)).as_str().to_owned();
    let spent = |answer: &Json| -> Vec<String> {
        let spent = answer.get("state").and_then(|state| state.get("spent"));
        let account = spent.and_then(|spent| spent.get("acct:A/roadmap")).and_then(Json::as_array);
        let ids = account.unwrap().iter().map(|row| row.get("id").and_then(Json::as_str).unwrap());
        ids.map(str::to_owned).collect()
    };
    let messages = (1..=100).map(|message| format!("message001{message:03}"));
    let ended: Vec<String> =
        messages.chain(["proposal001", "thread0001", "fate0001"].map(str::to_owned)).collect();

    assert_eq!(result(&lone_answer), r#"{"s":"ok","seq":2}"#);
    assert_eq!(result(&crowded_answer), r#"{"s":"ok","seq":2}"#);

    // The other 99 threads hold 9,900 messages, and the death reads none of them.
    assert_eq!(crowded, alone);

    assert_eq!(spent(&lone_answer), ended);
    assert_eq!(spent(&crowded_answer), ended);
}

#[tokio::test]
async fn a_lost_roadmap_s_openers_are_read_by_the_pointers_that_open_it() {
    let (alone, lone_answer) = with_postgres("lone_pointer", async |stores| {
        admitted_counted(stores, &roadmap_death(100, 0)).await
    })
    .await;
    let (crowded, crowded_answer) = with_postgres("crowded_pointers", async |stores| {
        admitted_counted(stores, &roadmap_death(100, 100)).await
    })
    .await;

    let result =
        |answer: &Json| Canonical::new(answer.get("result").unwrap_or(answer)).as_str().to_owned();
    let dead_steps = |answer: &Json| -> Vec<String> {
        let rows = answer.get("state").and_then(|state| state.get("rows"));
        let steps =
            rows.and_then(|rows| rows.get("tree:t_0000000000000002")).and_then(Json::as_array);
        let dead = steps.unwrap().iter().filter(|row| {
            let life = row.get("life").and_then(Json::as_array);
            life.and_then(|life| life.first()).and_then(Json::as_str) == Some("dead")
        });
        dead.map(|row| row.get("id").and_then(Json::as_str).unwrap().to_owned()).collect()
    };

    assert_eq!(result(&lone_answer), r#"{"s":"ok","seq":2}"#);
    assert_eq!(result(&crowded_answer), r#"{"s":"ok","seq":2}"#);

    // His overlays of 101 roadmaps that stay hold 100 pointers each opening a third, and the death reads none of them.
    assert_eq!(crowded, alone);

    assert_eq!(dead_steps(&lone_answer), ["opener"]);
    assert_eq!(dead_steps(&crowded_answer), ["opener"]);
}

#[tokio::test]
async fn a_subtree_s_write_reads_his_trees_dead_ones_included_and_a_root_s_reads_none() {
    let (lone_subtree, lone_subtree_answer) = with_postgres("lone_subtree", async |stores| {
        admitted_counted(stores, &folder_write("t_0000000000000002", 0)).await
    })
    .await;
    let (crowded_subtree, crowded_subtree_answer) =
        with_postgres("crowded_subtree", async |stores| {
            admitted_counted(stores, &folder_write("t_0000000000000002", 100)).await
        })
        .await;
    let (lone_root, lone_root_answer) = with_postgres("lone_root", async |stores| {
        admitted_counted(stores, &folder_write("t_0000000000000001", 0)).await
    })
    .await;
    let (crowded_root, crowded_root_answer) = with_postgres("crowded_root", async |stores| {
        admitted_counted(stores, &folder_write("t_0000000000000001", 100)).await
    })
    .await;

    let result =
        |answer: &Json| Canonical::new(answer.get("result").unwrap_or(answer)).as_str().to_owned();
    let refused = r#"{"code":"not-a-root","s":"refused"}"#;

    assert_eq!(result(&lone_subtree_answer), refused);
    assert_eq!(result(&crowded_subtree_answer), refused);
    assert_eq!(result(&lone_root_answer), r#"{"s":"ok","seq":2}"#);
    assert_eq!(result(&crowded_root_answer), r#"{"s":"ok","seq":2}"#);

    // Only his branches name the root a subtree's refusal is worded by; a root's write reads none of his trees.
    assert_eq!(crowded_subtree.statements(), lone_subtree.statements());
    assert_eq!(crowded_subtree.rows() - lone_subtree.rows(), 100);
    assert_eq!(crowded_root, lone_root);
}

#[tokio::test]
async fn a_planting_s_check_reads_none_of_his_trees_beside_discovery_and_the_command() {
    let (alone, lone_answer) = with_postgres("lone_planting", async |stores| {
        admitted_counted(stores, &planting(0)).await
    })
    .await;
    let (crowded, crowded_answer) = with_postgres("crowded_planting", async |stores| {
        admitted_counted(stores, &planting(100)).await
    })
    .await;

    let result =
        |answer: &Json| Canonical::new(answer.get("result").unwrap_or(answer)).as_str().to_owned();
    let vectors = Json::parse(planting(0).as_bytes()).unwrap();
    let expected = vectors.as_array().unwrap()[0].get("expect").unwrap();

    assert_eq!(result(&lone_answer), result(expected));
    assert_eq!(result(&crowded_answer), result(expected));

    // Discovery and the command each read his trees, dead ones included, for the step's subtree; the check reads none.
    assert_eq!(crowded.statements(), alone.statements());
    assert_eq!(crowded.rows() - alone.rows(), 200);
}
