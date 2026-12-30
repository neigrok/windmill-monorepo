use domain::PRODUCT;
use domain::gallery::Fork;
use domain::ids::{AccountId, TreeId};
use domain::repositories::ForkRepository;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `roadmap.forks`: one row per fork, keyed by the copy.
#[derive(Default)]
pub struct PgForks;

impl PgForks {
    pub fn new() -> PgForks {
        PgForks
    }

    // How many rows the table holds.
    pub async fn count(&self, connection: &mut PgConnection) -> Result<u64, StoreFault> {
        let counted: i64 = sqlx::query_scalar("select count(*) from roadmap.forks")
            .fetch_one(connection)
            .await
            .map_err(store_fault)?;

        Ok(counted.cast_unsigned())
    }

    // Every fork, by the copy's id.
    pub async fn find_all(&self, connection: &mut PgConnection) -> Result<Vec<Fork>, StoreFault> {
        let rows = sqlx::query(
            "select fork, source, owner from roadmap.forks order by fork collate \"C\"",
        )
        .fetch_all(connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(PgForks::stored_fork).collect()
    }

    pub fn stored_fork(row: &PgRow) -> Result<Fork, StoreFault> {
        let fork: String = row.try_get("fork").map_err(store_fault)?;
        let source: String = row.try_get("source").map_err(store_fault)?;
        let owner: String = row.try_get("owner").map_err(store_fault)?;

        let fork = TreeId::new(&fork)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "roadmap.forks.fork", &fork))?;
        let source = TreeId::new(&source)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "roadmap.forks.source", &source))?;

        Ok(Fork::new(fork, source, AccountId::new(&owner)))
    }

    pub async fn put(
        &self,
        connection: &mut PgConnection,
        forks: &[&Fork],
    ) -> Result<(), StoreFault> {
        if forks.is_empty() {
            return Ok(());
        }

        let copies: Vec<String> = forks.iter().map(|fork| fork.fork().text()).collect();
        let sources: Vec<String> = forks.iter().map(|fork| fork.source().text()).collect();
        let owners: Vec<&str> = forks.iter().map(|fork| fork.owner().as_str()).collect();

        sqlx::query(
            "insert into roadmap.forks (fork, source, owner)
             select fork, source, owner from unnest($1::text[], $2::text[], $3::text[]) as row (fork, source, owner)
             order by fork
             on conflict (fork) do update set source = excluded.source, owner = excluded.owner",
        )
        .bind(copies)
        .bind(sources)
        .bind(owners)
        .execute(connection)
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    // The forks named, and those whose copies are named; a purge passes the trees it took.
    pub async fn remove(
        &self,
        connection: &mut PgConnection,
        forks: &[TreeId],
    ) -> Result<(), StoreFault> {
        if forks.is_empty() {
            return Ok(());
        }

        let copies: Vec<String> = forks.iter().map(|fork| fork.text()).collect();

        sqlx::query("delete from roadmap.forks where fork = any($1::text[])")
            .bind(copies)
            .execute(connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

impl<H: PgHandle> ForkRepository<H> for PgForks {
    type Fault = StoreFault;

    async fn find(&self, handle: &mut H, forks: &[TreeId]) -> Result<Vec<Fork>, StoreFault> {
        if forks.is_empty() {
            return Ok(Vec::new());
        }

        let copies: Vec<String> = forks.iter().map(|fork| fork.text()).collect();

        let found = sqlx::query(
            "select fork, source, owner from roadmap.forks where fork = any($1::text[]) order by fork",
        )
        .bind(copies)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(PgForks::stored_fork).collect()
    }

    async fn find_by_owner(
        &self,
        handle: &mut H,
        owner: &AccountId,
    ) -> Result<Vec<Fork>, StoreFault> {
        let found = sqlx::query(
            "select fork, source, owner from roadmap.forks where owner = $1 order by fork",
        )
        .bind(owner.as_str())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(PgForks::stored_fork).collect()
    }

    async fn find_by_source(
        &self,
        handle: &mut H,
        source: TreeId,
    ) -> Result<Vec<Fork>, StoreFault> {
        let found = sqlx::query(
            "select fork, source, owner from roadmap.forks where source = $1 order by fork",
        )
        .bind(source.text())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(PgForks::stored_fork).collect()
    }

    async fn count_by_source(&self, handle: &mut H, source: TreeId) -> Result<usize, StoreFault> {
        let count: i64 = sqlx::query_scalar("select count(*) from roadmap.forks where source = $1")
            .bind(source.text())
            .fetch_one(handle.connection())
            .await
            .map_err(store_fault)?;

        let count = usize::try_from(count).map_err(|_| {
            UnreadColumn::quoted(PRODUCT, "count(roadmap.forks)", &count.to_string())
        })?;

        Ok(count)
    }
}
