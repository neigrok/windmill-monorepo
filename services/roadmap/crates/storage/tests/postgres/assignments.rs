use domain::agents::assignments::Assignment;
use domain::batch::{Batch, VersionedBatch};
use domain::ids::{AccountId, AgentId, StepId, TreeId};
use domain::records::Parent;
use domain::repositories::{AssignmentRepository, BatchWriter};
use domain::time::EpochMillis;
use sqlx::PgPool;
use storage::assignments::PgAssignments;
use storage::batch::PgBatchWriter;

use crate::support::with_postgres;

fn taken(owner: &str, agent: &str, tree: u64, step: &str) -> Assignment {
    Assignment::new(
        AccountId::new(owner),
        AgentId::new(agent).unwrap(),
        Parent::new(TreeId::derived(tree), StepId::new(step).unwrap()),
        EpochMillis::new(1_000),
    )
}

async fn stored(tables: &PgPool, owner: &str) -> Vec<Assignment> {
    let mut connection = tables.acquire().await.unwrap();

    PgAssignments::new().find_by_owner(&mut *connection, &AccountId::new(owner)).await.unwrap()
}

// Who took what of John's and then of Jane's, a line for each step.
async fn told(tables: &PgPool) -> Vec<String> {
    let mut all = stored(tables, "john-doe").await;
    all.extend(stored(tables, "jane-doe").await);

    all.iter()
        .map(|assignment| {
            let place = assignment.place();
            format!(
                "{} {} {}",
                assignment.agent().as_str(),
                place.tree().text(),
                place.step().as_str()
            )
        })
        .collect()
}

// Saves in a transaction of its own, committed where the save stood and rolled back where not, as `commit_batch` does.
async fn save(
    tables: &PgPool,
    forgotten: &[&Assignment],
    taken: &[&Assignment],
) -> Result<(), String> {
    let mut batch = VersionedBatch::new(Batch::new());
    for assignment in forgotten {
        batch.forget_assignment((*assignment).clone());
    }
    for assignment in taken {
        batch.save_assignment((*assignment).clone());
    }

    let mut transaction = tables.begin().await.unwrap();
    let saved = PgBatchWriter::tables().save(&mut *transaction, &batch).await;
    match &saved {
        Ok(()) => transaction.commit().await.unwrap(),
        Err(_) => transaction.rollback().await.unwrap(),
    }

    saved.map_err(|error| error.to_string())
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_step_is_one_agent_s_and_goes_to_another_only_from_the_one_it_was_read_with() {
    with_postgres("assignments_versions", async |_, tables| {
        let laptops = taken("john-doe", "laptop", 1, "big-task");
        let desktops = taken("john-doe", "desktop", 1, "big-task");
        let first = save(tables, &[], &[&laptops]).await;
        let second = save(tables, &[], &[&desktops]).await;

        let read = stored(tables, "john-doe").await.remove(0);
        let handed_over = save(tables, &[&read], &[&desktops]).await;
        let handed_over_late = save(tables, &[&read], &[&laptops]).await;

        assert_eq!([first, handed_over], [Ok(()), Ok(())]);
        assert_eq!(
            [second, handed_over_late],
            [
                Err("the hold of a step in t_0000000000000001 was new when it was made, and another write has taken its \
                     place since"
                    .to_owned()),
                Err("the hold of a step in t_0000000000000001 was loaded at version 1, and another write has moved it since"
                    .to_owned()),
            ]
        );
        assert_eq!(told(tables).await, ["desktop t_0000000000000001 big-task"]);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_purged_roadmap_s_assignments_go_with_it_and_an_erased_account_s_with_the_account() {
    with_postgres("assignments_gone", async |_, tables| {
        let seeded = save(
            tables,
            &[],
            &[
                &taken("john-doe", "laptop", 1, "big-task"),
                &taken("john-doe", "laptop", 1, "small-task"),
                &taken("john-doe", "laptop", 2, "big-task"),
                &taken("jane-doe", "laptop", 3, "big-task"),
            ],
        )
        .await;
        let write = async |batch: Batch| {
            let mut connection = tables.acquire().await.unwrap();
            PgBatchWriter::tables().write(&mut *connection, &batch).await.unwrap();
        };

        let mut purge = Batch::new();
        purge.purge(&[TreeId::derived(1)]);
        write(purge).await;
        let after_purge = told(tables).await;

        let mut erasure = Batch::new();
        erasure.erase(AccountId::new("john-doe"), &[]);
        write(erasure).await;
        let after_erasure = told(tables).await;

        assert_eq!(seeded, Ok(()));
        assert_eq!(
            after_purge,
            [
                "laptop t_0000000000000002 big-task",
                "laptop t_0000000000000003 big-task",
            ]
        );
        assert_eq!(after_erasure, ["laptop t_0000000000000003 big-task"]);
    })
    .await;
}
