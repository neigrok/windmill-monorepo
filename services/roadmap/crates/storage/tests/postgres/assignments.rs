use product_roadmap::agents::agent::{Agent, SentAgent, ServedKinds};
use product_roadmap::agents::assignments::Assignment;
use product_roadmap::batch::{Batch, VersionedBatch};
use product_roadmap::ids::{AccountId, AgentId, FolderId, StepId, TreeId};
use product_roadmap::records::Parent;
use product_roadmap::repositories::{AgentRepository, AssignmentRepository, BatchWriter};
use product_roadmap::time::EpochMillis;
use product_roadmap::values::AgentLabel;
use sqlx::PgPool;
use storage::agents::PgAgents;
use storage::assignments::PgAssignments;
use storage::batch::PgBatchWriter;

use crate::support::with_postgres;

fn asking(owner: &str, agent: &str) -> Agent {
    let folder = FolderId::new("f_0000000000000001").unwrap();
    let sent = SentAgent::new(
        AgentId::new(agent).unwrap(),
        AgentLabel::new(agent).unwrap(),
        ServedKinds::new(folder, &["Developer"]).unwrap(),
    );

    Agent::new(AccountId::new(owner), sent, EpochMillis::new(1_000))
}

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
async fn save(tables: &PgPool, batch: &VersionedBatch) -> Result<(), String> {
    let mut transaction = tables.begin().await.unwrap();
    let saved = PgBatchWriter::tables().save(&mut *transaction, batch).await;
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
        let mut first = VersionedBatch::new(Batch::new());
        first.save_agent(asking("john-doe", "laptop"));
        first.save_assignment(laptops.clone());
        let mut second = VersionedBatch::new(Batch::new());
        second.save_agent(asking("john-doe", "desktop"));
        second.save_assignment(desktops.clone());
        let first = save(tables, &first).await;
        let second = save(tables, &second).await;

        let read = stored(tables, "john-doe").await.remove(0);
        let mut handover = VersionedBatch::new(Batch::new());
        handover.save_agent(asking("john-doe", "desktop"));
        handover.forget_assignment(read.clone());
        handover.save_assignment(desktops);
        let mut late_handover = VersionedBatch::new(Batch::new());
        late_handover.forget_assignment(read);
        late_handover.save_assignment(laptops);
        let handed_over = save(tables, &handover).await;
        let handed_over_late = save(tables, &late_handover).await;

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
async fn what_was_taken_goes_with_its_agent_its_purged_roadmap_and_its_erased_account() {
    with_postgres("assignments_gone", async |_, tables| {
        let mut seeds = VersionedBatch::new(Batch::new());
        for (owner, agent) in [
            ("john-doe", "laptop"),
            ("john-doe", "desktop"),
            ("jane-doe", "laptop"),
        ] {
            seeds.save_agent(asking(owner, agent));
        }
        for assignment in [
            taken("john-doe", "laptop", 1, "big-task"),
            taken("john-doe", "laptop", 2, "big-task"),
            taken("john-doe", "desktop", 1, "small-task"),
            taken("john-doe", "desktop", 2, "small-task"),
            taken("jane-doe", "laptop", 3, "big-task"),
        ] {
            seeds.save_assignment(assignment);
        }
        let seeded = save(tables, &seeds).await;
        let write = async |batch: Batch| {
            let mut connection = tables.acquire().await.unwrap();
            PgBatchWriter::tables().write(&mut *connection, &batch).await.unwrap();
        };

        let mut connection = tables.acquire().await.unwrap();
        let johns = PgAgents::new()
            .find_by_owner(&mut *connection, &AccountId::new("john-doe"))
            .await
            .unwrap();
        drop(connection);
        let desktop = johns.into_iter().find(|agent| agent.id().as_str() == "desktop").unwrap();
        let mut replacement = VersionedBatch::new(Batch::new());
        replacement.forget_agent(desktop);
        let replaced = save(tables, &replacement).await;
        let after_replacement = told(tables).await;

        let mut purge = Batch::new();
        purge.purge(&[TreeId::derived(1)]);
        write(purge).await;
        let after_purge = told(tables).await;

        let mut erasure = Batch::new();
        erasure.erase(AccountId::new("john-doe"), &[]);
        write(erasure).await;
        let after_erasure = told(tables).await;

        assert_eq!([seeded, replaced], [Ok(()), Ok(())]);
        assert_eq!(
            after_replacement,
            [
                "laptop t_0000000000000001 big-task",
                "laptop t_0000000000000002 big-task",
                "laptop t_0000000000000003 big-task",
            ]
        );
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
