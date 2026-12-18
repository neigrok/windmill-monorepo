use sqlx::PgPool;
use sync_conformance::families::admit::AdmitVector;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::relay::Break;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_server::ports::product::Origin;

use crate::support::{ProjectedAdmission, admit_corpus, with_postgres};

async fn activity(tables: &PgPool) -> Vec<(String, i64, Option<String>, String, String)> {
    sqlx::query_as(
        "select tree, seq, gesture, actor, deeds::text from roadmap.activity order by tree, seq",
    )
    .fetch_all(tables)
    .await
    .unwrap()
}

async fn forks(tables: &PgPool) -> Vec<(String, String, String)> {
    sqlx::query_as("select fork, source, owner from roadmap.forks order by fork")
        .fetch_all(tables)
        .await
        .unwrap()
}

async fn refreshes(tables: &PgPool) -> Vec<(String, String, bool)> {
    sqlx::query_as("select tree, state, counted from roadmap.refreshes order by tree")
        .fetch_all(tables)
        .await
        .unwrap()
}

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn ok(seq: u64) -> (Box<str>, Json) {
    (
        Box::from("result"),
        json(&format!(r#"{{"s": "ok", "seq": {seq}}}"#)),
    )
}

fn replica(n: u64) -> Origin {
    Origin::Replica {
        replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
        n: IntentNumber::new(n).unwrap(),
    }
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_admission_writes_its_deeds_and_marks_the_trees_it_touched_stale() {
    with_postgres("projection_admitted", async |stores, tables| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let admission = AdmitVector::new(&file, vector).unwrap();
        let seeded = admission.engine(&ProjectedAdmission, stores).await.unwrap();

        let admitted = admission.sent().admit(seeded.engine()).await;

        let expected = vector.expect().get("result").unwrap().clone();
        assert_eq!(AdmitVector::answer(&admitted), (Box::from("result"), expected));
        assert_eq!(
            activity(tables).await,
            [(
                "t_0000000000000001".to_owned(),
                5,
                None,
                "A".to_owned(),
                r#"[{"hue": "sky", "deed": "kindRecolored", "kind": "learn"}]"#.to_owned()
            )]
        );
        assert_eq!(
            refreshes(tables).await,
            [("t_0000000000000001".to_owned(), "stale".to_owned(), true)]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn one_gesture_s_intents_in_one_tree_fold_into_one_row_at_the_later_seq() {
    with_postgres("projection_gesture", async |stores, tables| {
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let renamed = r#"{"scope": "tree/t_0000000000000004", "gestureId": "drag-1", "d": [{"t": "node", "id": "rust", "born": "1000:0:r_aaaaaaaaaaaa", "f": {"label": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#;
        let renamed_again = r#"{"scope": "tree/t_0000000000000004", "gestureId": "drag-1", "d": [{"t": "node", "id": "other", "born": "1000:0:r_aaaaaaaaaaaa", "f": {"label": ["Small task", "6000:0:r_aaaaaaaaaaaa"]}}]}"#;

        let file = admit_corpus();
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let ann = AccountId::new("A").unwrap();

        let renamed = json(renamed);
        let admitted = SentIntent::new(&ann, &replica(1), &renamed).admit(seeded.engine()).await;
        let rows_after_first = activity(tables).await;

        let renamed_again = json(renamed_again);
        let admitted_again = SentIntent::new(&ann, &replica(2), &renamed_again).admit(seeded.engine()).await;

        assert_eq!(AdmitVector::answer(&admitted), ok(2));
        assert_eq!(AdmitVector::answer(&admitted_again), ok(3));
        assert_eq!(
            rows_after_first,
            [(
                "t_0000000000000004".to_owned(),
                2,
                Some("drag-1".to_owned()),
                "A".to_owned(),
                r#"[{"deed": "stepRenamed", "step": "rust", "label": "Big task"}]"#.to_owned()
            )]
        );
        assert_eq!(
            activity(tables).await,
            [(
                "t_0000000000000004".to_owned(),
                3,
                Some("drag-1".to_owned()),
                "A".to_owned(),
                r#"[{"deed": "stepRenamed", "step": "rust", "label": "Big task"}, {"deed": "stepRenamed", "step": "other", "label": "Small task"}]"#.to_owned()
            )]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_refused_intent_writes_no_activity_and_marks_nothing() {
    with_postgres("projection_refused", async |stores, tables| {
        let file = admit_corpus();
        let refused = "recolourKind of a kind the roadmap never held is refused unknown-record";
        let vector = file
            .vectors()
            .unwrap()
            .iter()
            .find(|vector| vector.name().as_str() == refused)
            .unwrap();
        let admission = AdmitVector::new(&file, vector).unwrap();
        let seeded = admission.engine(&ProjectedAdmission, stores).await.unwrap();

        let admitted = admission.sent().admit(seeded.engine()).await;

        let refusal = json(r#"{"s": "refused", "code": "unknown-record"}"#);
        assert_eq!(
            AdmitVector::answer(&admitted),
            (Box::from("result"), refusal)
        );
        assert_eq!(activity(tables).await, []);
        assert_eq!(refreshes(tables).await, []);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_admission_whose_commit_fails_takes_its_activity_and_marks_with_it() {
    with_postgres("projection_rolled_back", async |stores, tables| {
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let file = admit_corpus();
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let admission = AdmitVector::new(&file, vector).unwrap();

        let engine = admission.engine(&ProjectedAdmission, stores).await.unwrap();
        stores.relay().take();
        admission.sent().admit(engine.engine()).await.unwrap();
        let statements = stores.relay().take().statements();
        let written = activity(tables).await.len() + refreshes(tables).await.len();
        sqlx::query("truncate roadmap.activity, roadmap.refreshes").execute(tables).await.unwrap();

        let engine = admission.engine(&ProjectedAdmission, stores).await.unwrap();
        stores.relay().break_at(statements, Break::Failed("40001"));
        let admitted = admission.sent().admit(engine.engine()).await;

        assert_eq!(written, 2);
        let rolled_back = "error: the admission rolled back and recorded nothing: transient serialization failure (postgres: 40001 a statement broken on its way)";
        assert_eq!(AdmitVector::answer(&admitted), (Box::from("result"), Json::String(rolled_back.into())));
        assert_eq!(activity(tables).await, []);
        assert_eq!(refreshes(tables).await, []);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_s_birth_writes_its_row_and_its_death_deletes_it_each_marking_its_source() {
    with_postgres("projection_fork", async |stores, tables| {
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let planted = r#"{"scope": "self/roadmap", "d": [{"t": "tree", "id": "t_00000000000000f1", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"]}]}"#;
        let forked = r#"{"scope": "tree/t_00000000000000f1", "d": [{"t": "meta", "id": "meta", "f": {"title": ["Fork of reading", null], "forkedFrom": ["t_0000000000000004", null]}}]}"#;
        let died = r#"{"scope": "self/roadmap", "d": [{"t": "tree", "id": "t_00000000000000f1", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["dead", "6000:0:r_aaaaaaaaaaaa"]}]}"#;

        let file = admit_corpus();
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let ann = AccountId::new("A").unwrap();
        let door = Origin::Server { request: None };

        let planted = json(planted);
        let planting = SentIntent::new(&ann, &replica(1), &planted).admit(seeded.engine()).await;

        let forked = json(forked);
        let forking = SentIntent::new(&ann, &door, &forked).admit(seeded.engine()).await;

        let forks_born = forks(tables).await;
        let marked_at_birth = refreshes(tables).await;
        sqlx::query("truncate roadmap.refreshes").execute(tables).await.unwrap();

        let died = json(died);
        let dying = SentIntent::new(&ann, &replica(2), &died).admit(seeded.engine()).await;

        assert_eq!(AdmitVector::answer(&planting), ok(7));
        assert_eq!(AdmitVector::answer(&forking), ok(1));
        assert_eq!(
            forks_born,
            [("t_00000000000000f1".to_owned(), "t_0000000000000004".to_owned(), "A".to_owned())]
        );
        assert_eq!(
            marked_at_birth,
            [
                ("t_0000000000000004".to_owned(), "stale".to_owned(), false),
                ("t_00000000000000f1".to_owned(), "stale".to_owned(), true),
            ]
        );
        assert_eq!(AdmitVector::answer(&dying), ok(8));
        assert_eq!(forks(tables).await, []);
        assert_eq!(
            refreshes(tables).await,
            [
                ("t_0000000000000004".to_owned(), "stale".to_owned(), false),
                ("t_00000000000000f1".to_owned(), "stale".to_owned(), true),
            ]
        );
    })
    .await;
}
