use product_roadmap::agents::agent::{Agent, SentAgent, ServedKinds};
use product_roadmap::batch::{Batch, VersionedBatch};
use product_roadmap::ids::{AccountId, AgentId, FolderId};
use product_roadmap::repositories::{AgentRepository, BatchWriter};
use product_roadmap::time::EpochMillis;
use product_roadmap::values::AgentLabel;
use sqlx::PgPool;
use storage::agents::PgAgents;
use storage::batch::PgBatchWriter;

use crate::support::with_postgres;

fn john() -> AccountId {
    AccountId::new("john-doe")
}

fn laptop(name: &str) -> SentAgent {
    let folder = FolderId::new("f_0000000000000001").unwrap();
    SentAgent::new(
        AgentId::new("laptop").unwrap(),
        AgentLabel::new(name).unwrap(),
        ServedKinds::new(folder, &["Developer"]).unwrap(),
    )
}

async fn stored(tables: &PgPool) -> Vec<Agent> {
    let mut connection = tables.acquire().await.unwrap();

    PgAgents::new().find_by_owner(&mut *connection, &john()).await.unwrap()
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
async fn an_agent_is_changed_or_forgotten_only_as_it_was_loaded_and_made_only_where_none_stands() {
    with_postgres("agents_versions", async |_, tables| {
        let mut first = VersionedBatch::new(Batch::new());
        first.save_agent(Agent::new(
            john(),
            laptop("Big laptop"),
            EpochMillis::new(1_000),
        ));
        let made = save(tables, &first).await;
        let made_twice = save(tables, &first).await;

        let loaded = stored(tables).await.remove(0);
        let renewed = |name: &str| loaded.clone().renew(laptop(name), EpochMillis::new(2_000));
        let mut change = VersionedBatch::new(Batch::new());
        change.save_agent(renewed("Small laptop"));
        let mut late_change = VersionedBatch::new(Batch::new());
        late_change.save_agent(renewed("Late laptop"));
        let mut late_removal = VersionedBatch::new(Batch::new());
        late_removal.forget_agent(loaded.clone());
        let changed = save(tables, &change).await;
        let refused = [
            save(tables, &late_change).await,
            save(tables, &late_removal).await,
        ];

        let standing = stored(tables).await;
        let names: Vec<&str> = standing.iter().map(|agent| agent.name().as_str()).collect();
        let mut removal = VersionedBatch::new(Batch::new());
        removal.forget_agent(standing[0].clone());
        let removed = save(tables, &removal).await;

        assert_eq!([made, changed, removed], [Ok(()), Ok(()), Ok(())]);
        let taken =
            "the agent was new when it was made, and another write has taken its place since";
        let moved = "the agent was loaded at version 1, and another write has moved it since";
        assert_eq!(made_twice, Err(taken.to_owned()));
        assert_eq!(refused, [Err(moved.to_owned()), Err(moved.to_owned())]);
        assert_eq!(names, ["Small laptop"]);
        assert_eq!(stored(tables).await, []);
    })
    .await;
}
