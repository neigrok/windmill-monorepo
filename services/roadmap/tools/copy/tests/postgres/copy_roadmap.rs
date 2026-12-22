use std::fs;

use copy::report::{CopyReport, Mode};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Connection, Executor};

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
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_0cb416243bc6c826": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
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
                        "coachMessage": {"alive": 10, "dead": 0, "spent": 0, "revisions": 0},
                        "coachProposal": {"alive": 2, "dead": 0, "spent": 0, "revisions": 0},
                        "coachThread": {"alive": 3, "dead": 0, "spent": 1, "revisions": 0},
                        "coachWriteFate": {"alive": 2, "dead": 0, "spent": 0, "revisions": 0},
                        "tree": {"alive": 5, "dead": 1, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_543a4fa6658b62bb": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_568d379ea244d07f": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_5ce35584ac37fe6b": {
                        "pointer": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_c32fb07f3ffcf55f": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000b/roadmap": {
                        "tree": {"alive": 7, "dead": 1, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000c/overlay/t_4f8cb5b948d9424d": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000c/roadmap": {
                        "tree": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000d/overlay/t_f36d6c71760ffedb": {
                        "progress": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000000d/roadmap": {
                        "tree": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "acct:00000000-0000-4000-8000-00000000d3e0/roadmap": {
                        "tree": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_0cb416243bc6c826": {
                        "edge": {"alive": 5, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 5, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_1ff22f0216c508b0": {
                        "edge": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 6, "dead": 1, "spent": 0, "revisions": 0},
                    },
                    "tree:t_1ff52b2dd8f2b58b": {
                        "edge": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 2, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_2fa1e4144310c9bc": {
                        "edge": {"alive": 2, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_4f8cb5b948d9424d": {
                        "edge": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 5, "dead": 0, "spent": 0, "revisions": 0},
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
                    "tree:t_568d379ea244d07f": {
                        "edge": {"alive": 5, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 6, "dead": 1, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 6, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_5ce35584ac37fe6b": {
                        "edge": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 4, "dead": 1, "spent": 0, "revisions": 0},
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
                    "tree:t_9e407a96b5330ebe": {
                        "edge": {"alive": 22, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 17, "dead": 0, "spent": 0, "revisions": 0},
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
                    "tree:t_d056ee147259c4e7": {
                        "edge": {"alive": 5, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 5, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_dfcb30b3d166e4fe": {
                        "edge": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                    },
                    "tree:t_f36d6c71760ffedb": {
                        "edge": {"alive": 4, "dead": 0, "spent": 0, "revisions": 0},
                        "kind": {"alive": 3, "dead": 0, "spent": 0, "revisions": 0},
                        "meta": {"alive": 1, "dead": 0, "spent": 0, "revisions": 0},
                        "node": {"alive": 5, "dead": 0, "spent": 0, "revisions": 0},
                    },
                },
                "proven": [
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_0cb416243bc6c826",
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_53549a8a0c9aa34b",
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_543a4fa6658b62bb",
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_7ab2fcb8f88c0ce9",
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_c32fb07f3ffcf55f",
                    "acct:00000000-0000-4000-8000-00000000000a/overlay/t_dfcb30b3d166e4fe",
                    "acct:00000000-0000-4000-8000-00000000000a/roadmap",
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_1ff52b2dd8f2b58b",
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_543a4fa6658b62bb",
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_568d379ea244d07f",
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_5ce35584ac37fe6b",
                    "acct:00000000-0000-4000-8000-00000000000b/overlay/t_c32fb07f3ffcf55f",
                    "acct:00000000-0000-4000-8000-00000000000b/roadmap",
                    "acct:00000000-0000-4000-8000-00000000000c/overlay/t_4f8cb5b948d9424d",
                    "acct:00000000-0000-4000-8000-00000000000c/roadmap",
                    "acct:00000000-0000-4000-8000-00000000000d/overlay/t_f36d6c71760ffedb",
                    "acct:00000000-0000-4000-8000-00000000000d/roadmap",
                    "acct:00000000-0000-4000-8000-00000000d3e0/overlay/t_9e407a96b5330ebe",
                    "acct:00000000-0000-4000-8000-00000000d3e0/roadmap",
                    "tree:t_0cb416243bc6c826",
                    "tree:t_1ff22f0216c508b0",
                    "tree:t_1ff52b2dd8f2b58b",
                    "tree:t_2fa1e4144310c9bc",
                    "tree:t_4f8cb5b948d9424d",
                    "tree:t_53549a8a0c9aa34b",
                    "tree:t_543a4fa6658b62bb",
                    "tree:t_568d379ea244d07f",
                    "tree:t_5ce35584ac37fe6b",
                    "tree:t_7ab2fcb8f88c0ce9",
                    "tree:t_84efce266270e521",
                    "tree:t_9e407a96b5330ebe",
                    "tree:t_b1955ef927d020dc",
                    "tree:t_c32fb07f3ffcf55f",
                    "tree:t_d056ee147259c4e7",
                    "tree:t_dfcb30b3d166e4fe",
                    "tree:t_f36d6c71760ffedb",
                ],
                "audit": {"scopes": 36, "rows": 290, "findings": 0, "first": []},
                "projected": {
                    "activity": 41,
                    "forks": 5,
                    "listings": 8,
                    "untoldOps": 7,
                    "treelessOps": 0,
                    "skippedOps": {"off-palette-colour": 2, "off-palette-hue": 2},
                },
                "held": {
                    "sync.scopes": 36,
                    "sync.accounts": 5,
                    "roadmap.activity": 41,
                    "roadmap.forks": 5,
                    "roadmap.listings": 8,
                },
                "compared": {"get_tree": 15, "list_trees": 5, "activity": 15, "gallery": 6},
                "differences": [],
                "departures": [
                    {
                        "read": "list_trees",
                        "key": "00000000-0000-4000-8000-00000000000c",
                        "path": "/0/trees/0/dominantKind",
                        "reason": "tie-broken-without-links",
                    },
                ],
            })
        );
        assert_eq!(databases.held().await, (36, 41, 5, 8));
        let dead_heads = [
            (
                "acct:00000000-0000-4000-8000-00000000000a/overlay/t_543a4fa6658b62bb".to_owned(),
                1_797_605_995_138,
            ),
            (
                "acct:00000000-0000-4000-8000-00000000000b/overlay/t_1ff52b2dd8f2b58b".to_owned(),
                1_797_605_995_145,
            ),
            (
                "acct:00000000-0000-4000-8000-00000000000b/overlay/t_543a4fa6658b62bb".to_owned(),
                1_797_605_995_138,
            ),
            ("tree:t_1ff52b2dd8f2b58b".to_owned(), 1_797_605_995_145),
            ("tree:t_543a4fa6658b62bb".to_owned(), 1_797_605_995_138),
        ];
        assert_eq!(databases.source_dead_heads().await, dead_heads);
        assert_eq!(databases.dead_heads().await, dead_heads);

        // The source keeps no time of its one replaced note, so the copy's own clock dates it.
        assert_eq!(databases.replaced_at().await, [1_797_700_000_000]);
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
                "held": {},
                "compared": {},
                "differences": [],
                "departures": [],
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
             1a9ddfc3165664c8b59830700eb516abe1891da42fc8967c1bfaeb3683c5bff9, \
             not the f948285248ef2ac996d9160cf18d103f415d95a6f6500c08a7a56d7fc28a264a the C++ server stored"
        );
        assert_eq!(
            told_steps(&report),
            ["passed", "passed", "stopped unproven", "not run", "not run", "not run", "not run"]
        );
        assert_eq!(
            report.to_json()["proven"],
            json!([
                "acct:00000000-0000-4000-8000-00000000000a/overlay/t_0cb416243bc6c826",
                "acct:00000000-0000-4000-8000-00000000000a/overlay/t_53549a8a0c9aa34b",
                "acct:00000000-0000-4000-8000-00000000000a/overlay/t_543a4fa6658b62bb",
                "acct:00000000-0000-4000-8000-00000000000a/overlay/t_7ab2fcb8f88c0ce9",
                "acct:00000000-0000-4000-8000-00000000000a/overlay/t_c32fb07f3ffcf55f",
                "acct:00000000-0000-4000-8000-00000000000a/overlay/t_dfcb30b3d166e4fe",
                "acct:00000000-0000-4000-8000-00000000000a/roadmap",
                "acct:00000000-0000-4000-8000-00000000000b/overlay/t_1ff52b2dd8f2b58b",
                "acct:00000000-0000-4000-8000-00000000000b/overlay/t_543a4fa6658b62bb",
                "acct:00000000-0000-4000-8000-00000000000b/overlay/t_568d379ea244d07f",
                "acct:00000000-0000-4000-8000-00000000000b/overlay/t_5ce35584ac37fe6b",
                "acct:00000000-0000-4000-8000-00000000000b/overlay/t_c32fb07f3ffcf55f",
                "acct:00000000-0000-4000-8000-00000000000b/roadmap",
                "acct:00000000-0000-4000-8000-00000000000c/overlay/t_4f8cb5b948d9424d",
                "acct:00000000-0000-4000-8000-00000000000c/roadmap",
                "acct:00000000-0000-4000-8000-00000000000d/overlay/t_f36d6c71760ffedb",
                "acct:00000000-0000-4000-8000-00000000000d/roadmap",
                "acct:00000000-0000-4000-8000-00000000d3e0/overlay/t_9e407a96b5330ebe",
                "acct:00000000-0000-4000-8000-00000000d3e0/roadmap",
                "tree:t_0cb416243bc6c826",
                "tree:t_1ff22f0216c508b0",
                "tree:t_1ff52b2dd8f2b58b",
                "tree:t_2fa1e4144310c9bc",
                "tree:t_4f8cb5b948d9424d",
                "tree:t_53549a8a0c9aa34b",
                "tree:t_543a4fa6658b62bb",
                "tree:t_568d379ea244d07f",
                "tree:t_5ce35584ac37fe6b",
                "tree:t_7ab2fcb8f88c0ce9",
                "tree:t_84efce266270e521",
                "tree:t_9e407a96b5330ebe",
                "tree:t_b1955ef927d020dc",
            ])
        );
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

// One label edited in the C++ answers is a difference of the service's read the copy stops at, before it commits.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_edited_cpp_answer_stops_the_copy_naming_the_tree_and_the_field() {
    with_databases("edited", async |databases| {
        let captured = fs::read(databases.fixture().join("get_tree.json")).unwrap();
        let mut get_tree: Value = serde_json::from_slice(&captured).unwrap();
        get_tree["t_c32fb07f3ffcf55f"][1]["tree"]["nodes"][0]["label"] = json!("Edited label");
        let answers = databases.answers_with("edited", "get_tree.json", &get_tree);

        let mut report = CopyReport::new(Mode::Copy);
        let refused = databases.copy_with_answers(answers.clone()).run(&mut report).await.unwrap_err();
        fs::remove_dir_all(&answers).unwrap();

        assert_eq!(
            refused.to_string(),
            "the service's get_tree differs from the C++ server's for 1 keys, at 1 field paths"
        );
        assert_eq!(
            told_steps(&report),
            ["passed", "passed", "passed", "passed", "passed", "stopped trees-differ", "not run"]
        );
        assert_eq!(
            report.to_json()["differences"],
            json!([{"read": "get_tree", "key": "t_c32fb07f3ffcf55f", "path": "/1/tree/nodes/0/label"}])
        );
        assert_eq!(databases.held().await, (0, 0, 0, 0));
    })
    .await;
}

// A gallery captured for nobody compares nothing; the copy refuses it rather than pass, and keeps nothing.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_empty_gallery_capture_stops_the_copy_naming_an_asker_it_lacks() {
    with_databases("gallery", async |databases| {
        let answers = databases.answers_with("gallery", "gallery.json", &json!({}));

        let mut report = CopyReport::new(Mode::Copy);
        let refused = databases.copy_with_answers(answers.clone()).run(&mut report).await.unwrap_err();
        fs::remove_dir_all(&answers).unwrap();

        assert_eq!(
            refused.to_string(),
            "the C++ gallery answers hold none for 00000000-0000-4000-8000-00000000000a, which the copy holds"
        );
        assert_eq!(
            told_steps(&report),
            ["passed", "passed", "passed", "passed", "passed", "stopped no-answer", "not run"]
        );
        assert_eq!(databases.held().await, (0, 0, 0, 0));
    })
    .await;
}

// A legacy subtree deleted before the move, as Adoption.cpp left it, copies as an empty dead scope, its death kept.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_adopted_deleted_tree_copies_as_an_empty_dead_scope() {
    with_databases("adopted", async |databases| {
        let house = "acct:00000000-0000-4000-8000-00000000d3e0/roadmap";
        let mut source = databases.source_connection().await;
        source
            .execute(AssertSqlSafe(format!(
                "insert into roadmap_trees (scope_key, id, seq, rc, ru, born, life, life_stamp)
                 values ('{house}', 't_5eed00000000dead', 2, 1743465600000, 1748736000000, '0:0:srv', 'dead', '0:0:srv');
                 update sync_scopes set seq = 2 where key = '{house}';
                 insert into sync_scopes (key, kind, owner, governed_by, state, seq, counters, digest, open, dead_at)
                 values ('tree:t_5eed00000000dead', 'tree', '00000000-0000-4000-8000-00000000d3e0',
                         '{house}#tree#t_5eed00000000dead', 'dead', 0, '{{}}',
                         decode(repeat('00', 32), 'hex'), false, 1748736000000);"
            )))
            .await
            .unwrap();
        source.close().await.unwrap();

        let mut report = CopyReport::new(Mode::Copy);
        databases.copy().run(&mut report).await.unwrap();

        let told = report.to_json();
        assert_eq!(report.outcome(), "committed");
        assert_eq!(told["counts"][house]["tree"], json!({"alive": 1, "dead": 1, "spent": 0, "revisions": 0}));
        let proven: Vec<&str> = told["proven"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(proven.iter().filter(|scope| scope.contains("5eed")).collect::<Vec<_>>(), [&"tree:t_5eed00000000dead"]);
        assert_eq!(told["held"]["sync.scopes"], json!(37));
        let dead_trees: Vec<(String, u64)> = databases
            .dead_heads()
            .await
            .into_iter()
            .filter(|(key, _)| key.starts_with("tree:"))
            .collect();
        assert_eq!(
            dead_trees,
            [
                ("tree:t_1ff52b2dd8f2b58b".to_owned(), 1_797_605_995_145),
                ("tree:t_543a4fa6658b62bb".to_owned(), 1_797_605_995_138),
                ("tree:t_5eed00000000dead".to_owned(), 1_748_736_000_000),
            ]
        );
    })
    .await;
}

// A death the target dates a minute late as the import writes it, which no digest covers, stops the copy uncommitted.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_head_the_target_writes_otherwise_stops_the_copy_naming_its_field() {
    with_databases("redated", async |databases| {
        let target = databases.target();
        target
            .pool()
            .execute(
                "create function redate() returns trigger language plpgsql as $$
                 begin new.dead_at := new.dead_at + 60000; return new; end $$;
                 create trigger redate before insert on sync.scopes
                 for each row when (new.key = 'tree:t_1ff52b2dd8f2b58b') execute function redate();",
            )
            .await
            .unwrap();
        target.pool().close().await;

        let mut report = CopyReport::new(Mode::Copy);
        let refused = databases.copy().run(&mut report).await.unwrap_err();

        assert_eq!(
            refused.to_string(),
            "tree:t_1ff52b2dd8f2b58b's head was written with another state than the source held"
        );
        assert_eq!(
            told_steps(&report),
            ["passed", "passed", "passed", "passed", "passed", "stopped head-otherwise", "not run"]
        );
        assert_eq!(report.to_json()["audit"]["findings"], json!(0));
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
