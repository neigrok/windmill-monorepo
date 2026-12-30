use std::collections::BTreeSet;

use domain::batch::Batch;
use domain::blocks::Block;
use domain::ids::{AccountId, TreeId};
use domain::repositories::{BatchWriter, BlockRepository};
use domain::time::EpochMillis;
use sqlx::PgConnection;
use storage::batch::PgBatchWriter;
use storage::blocks::PgBlocks;

use crate::support::with_postgres;

fn block(reader: &str, owner: &str, tree: u64, at: u64) -> Block {
    Block::new(
        AccountId::new(reader),
        AccountId::new(owner),
        TreeId::derived(tree),
        EpochMillis::new(at),
    )
}

// Every block of the readers named, as the repository reads them back.
async fn held(connection: &mut PgConnection, readers: &[&str]) -> Vec<Block> {
    let mut held = Vec::new();
    for reader in readers {
        let found = PgBlocks::new().find_by_reader(connection, &AccountId::new(reader)).await;
        held.extend(found.unwrap());
    }

    held
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_owner_is_blocked_once_by_each_reader_and_an_erasure_takes_the_blocks_it_holds_and_those_on_it()
 {
    with_postgres("blocks", async |_, tables| {
        let writer = PgBatchWriter::tables();
        let mut connection = tables.acquire().await.unwrap();

        let mut pressed = Batch::new();
        pressed.put_block(block("Jane", "John", 1, 1_000));
        pressed.put_block(block("Jane", "John", 2, 2_000));
        pressed.put_block(block("Jane", "Bob", 3, 2_000));
        pressed.put_block(block("John", "Jane", 4, 3_000));
        pressed.put_block(block("Bob", "John", 1, 4_000));
        writer.write(&mut *connection, &pressed).await.unwrap();
        let blocked = held(&mut connection, &["Jane", "John", "Bob"]).await;

        let named = ["John", "Tim"].map(AccountId::new);
        let hidden = PgBlocks::new()
            .find_blocked(
                &mut *connection,
                &AccountId::new("Jane"),
                &BTreeSet::from(named),
            )
            .await
            .unwrap();

        let mut taken_back = Batch::new();
        taken_back.remove_block(block("Jane", "John", 2, 2_000));
        taken_back.remove_block(block("Jane", "Bob", 3, 2_000));
        writer.write(&mut *connection, &taken_back).await.unwrap();
        let left = held(&mut connection, &["Jane", "John", "Bob"]).await;

        let mut erased = Batch::new();
        erased.erase(AccountId::new("Jane"), &[]);
        writer.write(&mut *connection, &erased).await.unwrap();
        let without_jane = held(&mut connection, &["Jane", "John", "Bob"]).await;

        assert_eq!(
            blocked,
            [
                block("Jane", "Bob", 3, 2_000),
                block("Jane", "John", 1, 1_000),
                block("John", "Jane", 4, 3_000),
                block("Bob", "John", 1, 4_000),
            ]
        );
        assert_eq!(hidden, BTreeSet::from([AccountId::new("John")]));
        assert_eq!(
            left,
            [
                block("Jane", "John", 1, 1_000),
                block("John", "Jane", 4, 3_000),
                block("Bob", "John", 1, 4_000),
            ]
        );
        assert_eq!(without_jane, [block("Bob", "John", 1, 4_000)]);
    })
    .await;
}
