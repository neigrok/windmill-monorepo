use copy::report::{CopyReport, Mode};
use serde_json::json;
use sqlx::Executor;

use crate::support::{told_steps, with_databases};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_fixture_copies_with_every_check_passing() {
    with_databases("fixture", async |databases| {
        let mut report = CopyReport::new(Mode::Copy);

        databases.copy().run(&mut report).await.unwrap();

        assert_eq!(
            report.to_json(),
            json!({
                "mode": "copy",
                "outcome": "committed",
                "steps": [
                    {"step": "refuse", "outcome": "passed"},
                    {"step": "read", "outcome": "passed"},
                    {"step": "prove", "outcome": "passed"},
                    {"step": "map", "outcome": "passed"},
                    {"step": "write", "outcome": "passed"},
                    {"step": "verify", "outcome": "passed"},
                    {"step": "commit", "outcome": "passed"},
                ],
                "counts": {
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_53549a8a0c9aa34b": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_543a4fa6658b62bb": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_7ab2fcb8f88c0ce9": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_c32fb07f3ffcf55f": {
                        "pointer": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "progress": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "stepLink": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "stepNote": {"alive": 1, "dead": 0, "spent": 0, "revisions": 1},
                        "subtask": {"alive": 2, "dead": 0, "spent": 1, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_dfcb30b3d166e4fe": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000a/roadmap": {
                        "coachMessage": {"alive": 2, "dead": 0, "spent": 0, "revisions": 0},
                        "coachProposal": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "coachThread": {"alive": 2, "dead": 0, "spent": 1, "revisions": 0},
                        "coachWriteFate": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "tree": {"alive": 4, "dead": 1, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_543a4fa6658b62bb": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_5ce35584ac37fe6b": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_c32fb07f3ffcf55f": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000b/roadmap": {
                        "tree": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_1ff22f0216c508b0": {
                        "edge": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 6, "dead": 1, "spent": 0, "revisions": 0},
                    },
                    "tree:t_53549a8a0c9aa34b": {
                        "edge": {"alive": 2, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 2, "dead": 3, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_543a4fa6658b62bb": {
                        "edge": {"alive": 2, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_5ce35584ac37fe6b": {
                        "edge": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_7ab2fcb8f88c0ce9": {
                        "edge": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_84efce266270e521": {
                        "edge": {"alive": 2, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 2, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_b1955ef927d020dc": {
                        "edge": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_c32fb07f3ffcf55f": {
                        "edge": {"alive": 4, "dead": 2, "spent": 0, "revisions": 0},
                        "kind": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 6, "dead": 1, "spent": 0, "revisions": 0},
                    },
                    "tree:t_dfcb30b3d166e4fe": {
                        "edge": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                    },
                },
                "proven": [
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_53549a8a0c9aa34b",
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_543a4fa6658b62bb",
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_7ab2fcb8f88c0ce9",
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_c32fb07f3ffcf55f",
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_dfcb30b3d166e4fe",
                    "acct:00000000-0000-4000-8000-00000000000a/roadmap",
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_543a4fa6658b62bb",
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_5ce35584ac37fe6b",
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_c32fb07f3ffcf55f",
                    "acct:00000000-0000-4000-8000-00000000000b/roadmap",
                    "tree:t_1ff22f0216c508b0",
                    "tree:t_53549a8a0c9aa34b",
                    "tree:t_543a4fa6658b62bb",
                    "tree:t_5ce35584ac37fe6b",
                    "tree:t_7ab2fcb8f88c0ce9",
                    "tree:t_84efce266270e521",
                    "tree:t_b1955ef927d020dc",
                    "tree:t_c32fb07f3ffcf55f",
                    "tree:t_dfcb30b3d166e4fe",
                ],
                "audit": {"scopes": 19, "rows": 132, "findings": 0},
                "projected": {"activity": 24, "droppedOps": 0, "forks": 3, "listings": 4},
                "getTree": {"compared": 8, "differences": []},
            })
        );
        assert_eq!(databases.held().await, (19, 24, 3, 4));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_target_that_holds_a_scope_is_refused_before_the_source_is_read() {
    with_databases("occupied", async |databases| {
        let mut first = CopyReport::new(Mode::Copy);
        databases.copy().run(&mut first).await.unwrap();

        let mut second = CopyReport::new(Mode::Copy);
        let refused = databases.copy().run(&mut second).await.unwrap_err();

        assert_eq!(
            refused.to_string(),
            "the target's sync schema holds a scope; a copy fills a store that holds none"
        );
        assert_eq!(
            second.to_json(),
            json!({
                "mode": "copy",
                "outcome": "stopped",
                "steps": [
                    {"step": "refuse", "outcome": "stopped", "code": "target-holds-scopes"},
                    {"step": "read", "outcome": "not run"},
                    {"step": "prove", "outcome": "not run"},
                    {"step": "map", "outcome": "not run"},
                    {"step": "write", "outcome": "not run"},
                    {"step": "verify", "outcome": "not run"},
                    {"step": "commit", "outcome": "not run"},
                ],
                "counts": {},
                "proven": [],
                "audit": null,
                "projected": null,
                "getTree": {"compared": 0, "differences": []},
            })
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_tampered_row_stops_the_copy_naming_its_scope() {
    with_databases("tampered", async |databases| {
        let mut source = databases.source_connection().await;
        let tamper = "update roadmap_nodes set label = 'Tampered label' \
                      where scope_key = 'tree:t_c32fb07f3ffcf55f' and id = 'knots'";
        source.execute(tamper).await.unwrap();

        let mut report = CopyReport::new(Mode::Copy);
        let refused = databases.copy().run(&mut report).await.unwrap_err();

        assert_eq!(
            refused.to_string(),
            "tree:t_c32fb07f3ffcf55f's rows rebuilt come to digest \
             44142ce602ae5511beb4bae0127c3dfe62c465ea363d4299834391c6a26efa39, \
             not the f546c69258890cff70cc4a70fbda5ae92e6aef6d33a331441c04a86a0065bb63 the C++ server stored"
        );
        assert_eq!(
            told_steps(&report),
            ["passed", "passed", "stopped unproven", "not run", "not run", "not run", "not run"]
        );
        assert_eq!(report.to_json()["proven"].as_array().unwrap().len(), 17);
        assert_eq!(databases.held().await, (0, 0, 0, 0));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_overlay_without_its_tree_stops_the_copy_naming_the_overlay() {
    with_databases("orphan", async |databases| {
        let mut source = databases.source_connection().await;
        let orphan = "insert into sync_scopes (key, kind, owner, governed_by, state, seq) values (\
                      'acct:00000000-0000-4000-8000-00000000000a/overlay/t_00000000000000f1', 'overlay', \
                      '00000000-0000-4000-8000-00000000000a', 'tree:t_00000000000000f1', 'alive', 1)";
        source.execute(orphan).await.unwrap();

        let mut report = CopyReport::new(Mode::Copy);
        let refused = databases.copy().run(&mut report).await.unwrap_err();

        assert_eq!(
            refused.to_string(),
            "acct:00000000-0000-4000-8000-00000000000a/overlay/t_00000000000000f1 is an overlay of a tree the source \
             does not hold"
        );
        assert_eq!(
            told_steps(&report),
            ["passed", "passed", "passed", "stopped overlay-without-tree", "not run", "not run", "not run"]
        );
        assert_eq!(databases.held().await, (0, 0, 0, 0));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_rehearsal_passes_every_check_and_leaves_the_target_empty() {
    with_databases("rehearsal", async |databases| {
        let mut report = CopyReport::new(Mode::Rehearsal);

        databases.copy().run(&mut report).await.unwrap();

        assert_eq!(report.outcome(), "rehearsed");
        assert_eq!(told_steps(&report), ["passed"; 7]);
        assert_eq!(databases.held().await, (0, 0, 0, 0));
    })
    .await;
}
