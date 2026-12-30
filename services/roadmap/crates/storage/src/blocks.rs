use std::collections::BTreeSet;

use domain::PRODUCT;
use domain::blocks::Block;
use domain::ids::{AccountId, TreeId};
use domain::repositories::BlockRepository;
use domain::time::EpochMillis;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `roadmap.blocks`: one row for each owner a reader blocked, and the roadmap they pressed it on.
#[derive(Default)]
pub struct PgBlocks;

impl PgBlocks {
    pub fn new() -> PgBlocks {
        PgBlocks
    }

    // How many rows the table holds.
    pub async fn count(&self, connection: &mut PgConnection) -> Result<u64, StoreFault> {
        let counted: i64 = sqlx::query_scalar("select count(*) from roadmap.blocks")
            .fetch_one(connection)
            .await
            .map_err(store_fault)?;

        Ok(counted.cast_unsigned())
    }

    pub fn stored_block(row: &PgRow) -> Result<Block, StoreFault> {
        let reader: String = row.try_get("reader").map_err(store_fault)?;
        let owner: String = row.try_get("owner").map_err(store_fault)?;
        let tree: String = row.try_get("tree").map_err(store_fault)?;
        let at: i64 = row.try_get("at").map_err(store_fault)?;

        let tree = TreeId::new(&tree)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "roadmap.blocks.tree", &tree))?;

        Ok(Block::new(
            AccountId::new(&reader),
            AccountId::new(&owner),
            tree,
            EpochMillis::new(at.cast_unsigned()),
        ))
    }

    // An owner the reader blocked already keeps the block that stands, on the roadmap it was pressed on.
    pub async fn put(
        &self,
        connection: &mut PgConnection,
        blocks: &[Block],
    ) -> Result<(), StoreFault> {
        for block in blocks {
            sqlx::query(
                "insert into roadmap.blocks (reader, owner, tree, at) values ($1, $2, $3, $4)
                 on conflict (reader, owner) do nothing",
            )
            .bind(block.reader().as_str())
            .bind(block.owner().as_str())
            .bind(block.tree().text())
            .bind(block.at().millis().cast_signed())
            .execute(&mut *connection)
            .await
            .map_err(store_fault)?;
        }

        Ok(())
    }

    // The very blocks named: one pressed since on another roadmap of the owner's stays.
    pub async fn remove(
        &self,
        connection: &mut PgConnection,
        blocks: &[Block],
    ) -> Result<(), StoreFault> {
        for block in blocks {
            sqlx::query(
                "delete from roadmap.blocks where reader = $1 and owner = $2 and tree = $3",
            )
            .bind(block.reader().as_str())
            .bind(block.owner().as_str())
            .bind(block.tree().text())
            .execute(&mut *connection)
            .await
            .map_err(store_fault)?;
        }

        Ok(())
    }

    // The blocks these accounts hold, and those on them.
    pub async fn erase(
        &self,
        connection: &mut PgConnection,
        accounts: &[&AccountId],
    ) -> Result<(), StoreFault> {
        if accounts.is_empty() {
            return Ok(());
        }

        let accounts: Vec<&str> = accounts.iter().map(|account| account.as_str()).collect();

        sqlx::query(
            "delete from roadmap.blocks where reader = any($1::text[]) or owner = any($1::text[])",
        )
        .bind(accounts)
        .execute(connection)
        .await
        .map_err(store_fault)?;

        Ok(())
    }
}

impl<H: PgHandle> BlockRepository<H> for PgBlocks {
    type Fault = StoreFault;

    async fn find_by_reader(
        &self,
        handle: &mut H,
        reader: &AccountId,
    ) -> Result<Vec<Block>, StoreFault> {
        let found = sqlx::query(
            "select reader, owner, tree, at from roadmap.blocks where reader = $1 order by owner",
        )
        .bind(reader.as_str())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(PgBlocks::stored_block).collect()
    }

    async fn find_blocked(
        &self,
        handle: &mut H,
        reader: &AccountId,
        owners: &BTreeSet<AccountId>,
    ) -> Result<BTreeSet<AccountId>, StoreFault> {
        let owners: Vec<&str> = owners.iter().map(AccountId::as_str).collect();

        let blocked: Vec<String> = sqlx::query_scalar(
            "select owner from roadmap.blocks where reader = $1 and owner = any($2::text[])",
        )
        .bind(reader.as_str())
        .bind(owners)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(blocked.iter().map(|owner| AccountId::new(owner)).collect())
    }
}
