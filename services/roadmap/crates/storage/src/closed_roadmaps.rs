use std::collections::BTreeSet;

use domain::PRODUCT;
use domain::closed_roadmaps::ClosedRoadmap;
use domain::ids::{AccountId, TreeId};
use domain::repositories::ClosedRoadmapRepository;
use domain::time::EpochMillis;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `roadmap.closed_roadmaps`: one row for each top-level roadmap closed over a report.
#[derive(Default)]
pub struct PgClosedRoadmaps;

impl PgClosedRoadmaps {
    pub fn new() -> PgClosedRoadmaps {
        PgClosedRoadmaps
    }

    // How many rows the table holds.
    pub async fn count(&self, connection: &mut PgConnection) -> Result<u64, StoreFault> {
        let counted: i64 = sqlx::query_scalar("select count(*) from roadmap.closed_roadmaps")
            .fetch_one(connection)
            .await
            .map_err(store_fault)?;

        Ok(counted.cast_unsigned())
    }

    pub fn stored_closing(row: &PgRow) -> Result<ClosedRoadmap, StoreFault> {
        let root: String = row.try_get("root").map_err(store_fault)?;
        let owner: String = row.try_get("owner").map_err(store_fault)?;
        let at: i64 = row.try_get("at").map_err(store_fault)?;

        let root = TreeId::new(&root)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "roadmap.closed_roadmaps.root", &root))?;

        Ok(ClosedRoadmap::new(
            root,
            AccountId::new(&owner),
            EpochMillis::new(at.cast_unsigned()),
        ))
    }

    // A roadmap closed already keeps the closing that stands, and its date.
    pub async fn put(
        &self,
        connection: &mut PgConnection,
        closed: &[ClosedRoadmap],
    ) -> Result<(), StoreFault> {
        for closing in closed {
            sqlx::query(
                "insert into roadmap.closed_roadmaps (root, owner, at) values ($1, $2, $3)
                 on conflict (root) do nothing",
            )
            .bind(closing.root().text())
            .bind(closing.owner().as_str())
            .bind(closing.at().millis().cast_signed())
            .execute(&mut *connection)
            .await
            .map_err(store_fault)?;
        }

        Ok(())
    }

    // The closings of these roots, opened again or purged.
    pub async fn remove(
        &self,
        connection: &mut PgConnection,
        roots: &BTreeSet<TreeId>,
    ) -> Result<(), StoreFault> {
        if roots.is_empty() {
            return Ok(());
        }

        let roots: Vec<String> = roots.iter().map(|root| root.text()).collect();

        sqlx::query("delete from roadmap.closed_roadmaps where root = any($1::text[])")
            .bind(roots)
            .execute(connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }

    pub async fn erase(
        &self,
        connection: &mut PgConnection,
        owners: &[&AccountId],
    ) -> Result<(), StoreFault> {
        if owners.is_empty() {
            return Ok(());
        }

        let owners: Vec<&str> = owners.iter().map(|owner| owner.as_str()).collect();

        sqlx::query("delete from roadmap.closed_roadmaps where owner = any($1::text[])")
            .bind(owners)
            .execute(connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

impl<H: PgHandle> ClosedRoadmapRepository<H> for PgClosedRoadmaps {
    type Fault = StoreFault;

    async fn find(
        &self,
        handle: &mut H,
        roots: &[TreeId],
    ) -> Result<Vec<ClosedRoadmap>, StoreFault> {
        let roots: Vec<String> = roots.iter().map(|root| root.text()).collect();

        let found = sqlx::query(
            "select root, owner, at from roadmap.closed_roadmaps
             where root = any($1::text[]) order by root",
        )
        .bind(roots)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(PgClosedRoadmaps::stored_closing).collect()
    }
}
