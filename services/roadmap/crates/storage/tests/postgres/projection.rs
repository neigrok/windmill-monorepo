use sqlx::PgPool;
use sync_conformance::families::admit::AdmitVector;
use sync_conformance::postgres::InPostgres;
use sync_conformance::relay::Break;

use crate::support::{ProjectedAdmission, admit_corpus, with_postgres};

async fn activity(tables: &PgPool) -> Vec<(String, i64, String, String)> {
    sqlx::query_as("select tree, seq, actor, deeds::text from roadmap.activity order by tree, seq")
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

async fn admit(stores: &InPostgres, name: &str) -> String {
    let file = admit_corpus();
    let vector =
        file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == name).unwrap();
    let admission = AdmitVector::new(&file, vector).unwrap();
    let engine = admission.engine(&ProjectedAdmission, stores).await.unwrap();

    let admitted = admission.sent().admit(engine.engine()).await;

    format!("{:?}", admitted.map(|admitted| admitted.to_json()))
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_admission_writes_its_deeds_and_marks_the_trees_it_touched_stale() {
    with_postgres("projection_admitted", async |stores, tables| {
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let answer = admit(stores, recoloured).await;

        assert!(answer.starts_with("Ok("), "{answer}");
        assert_eq!(
            activity(tables).await,
            [(
                "t_0000000000000001".to_owned(),
                5,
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
async fn a_refused_intent_writes_no_activity_and_marks_nothing() {
    with_postgres("projection_refused", async |stores, tables| {
        let refused = "recolourKind of a kind the roadmap never held is refused unknown-record";
        let answer = admit(stores, refused).await;

        assert!(answer.contains("unknown-record"), "{answer}");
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
        assert!(admitted.is_err() || format!("{admitted:?}").contains("internal"), "{admitted:?}");
        assert_eq!(activity(tables).await, []);
        assert_eq!(refreshes(tables).await, []);
    })
    .await;
}
