use product_roadmap::PRODUCT;
use product_roadmap::ids::TreeId;
use product_roadmap::refresh::{ListingRefresh, RefreshState, Staleness, Version};
use product_roadmap::repositories::RefreshRepository;
use product_roadmap::time::EpochMillis;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `roadmap.refreshes`: the worker's unit of work, one row per tree, every write at a new version of one sequence.
#[derive(Default)]
pub struct PgRefreshes;

impl PgRefreshes {
    pub fn new() -> PgRefreshes {
        PgRefreshes
    }

    // How many rows the table holds.
    pub async fn count(&self, connection: &mut PgConnection) -> Result<u64, StoreFault> {
        let counted: i64 = sqlx::query_scalar("select count(*) from roadmap.refreshes")
            .fetch_one(connection)
            .await
            .map_err(store_fault)?;

        Ok(counted.cast_unsigned())
    }

    pub fn stored_refresh(row: &PgRow) -> Result<ListingRefresh, StoreFault> {
        let tree: String = row.try_get("tree").map_err(store_fault)?;
        let state: String = row.try_get("state").map_err(store_fault)?;
        let counted: bool = row.try_get("counted").map_err(store_fault)?;
        let claimed_until: Option<i64> = row.try_get("claimed_until").map_err(store_fault)?;
        let version: i64 = row.try_get("version").map_err(store_fault)?;

        let tree = TreeId::new(&tree)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "roadmap.refreshes.tree", &tree))?;
        let staleness = match counted {
            true => Staleness::Counted,
            false => Staleness::Shown,
        };
        let state = match (state.as_str(), claimed_until) {
            ("stale", None) => RefreshState::Stale(staleness),
            ("claimed", Some(until)) => RefreshState::Claimed {
                staleness,
                until: EpochMillis::new(until.cast_unsigned()),
            },
            ("fresh", None) => RefreshState::Fresh,
            _ => {
                return Err(
                    UnreadColumn::quoted(PRODUCT, "roadmap.refreshes.state", &state).into(),
                );
            }
        };

        Ok(ListingRefresh::new(
            tree,
            state,
            Version::new(version.cast_unsigned()),
        ))
    }

    // Each tree stale at a new version, in tree order, keeping a counted mark and `stale_since` until a refresh ends.
    pub async fn mark_stale(
        &self,
        connection: &mut PgConnection,
        marks: &[(TreeId, Staleness)],
    ) -> Result<(), StoreFault> {
        if marks.is_empty() {
            return Ok(());
        }

        let trees: Vec<String> = marks.iter().map(|(tree, _)| tree.text()).collect();
        let counted: Vec<bool> =
            marks.iter().map(|(_, staleness)| *staleness == Staleness::Counted).collect();

        sqlx::query(
            "insert into roadmap.refreshes (tree, state, counted, claimed_until, version, stale_since)
             select tree, 'stale', counted, null, version, version
             from (
               select tree, counted, nextval('roadmap.refresh_versions') as version
               from unnest($1::text[], $2::boolean[]) as mark (tree, counted)
             ) marks
             order by tree
             on conflict (tree) do update set
               state = 'stale',
               counted = excluded.counted or (refreshes.state <> 'fresh' and refreshes.counted),
               claimed_until = null,
               version = excluded.version,
               stale_since = case when refreshes.state = 'fresh' then excluded.stale_since else refreshes.stale_since end",
        )
        .bind(trees)
        .bind(counted)
        .execute(connection)
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    // The refresh as it is now, if the store still holds it at the version it was loaded at; false where it does not.
    pub async fn save(
        &self,
        connection: &mut PgConnection,
        refresh: &ListingRefresh,
    ) -> Result<bool, StoreFault> {
        let (state, counted, claimed_until) = match refresh.state() {
            RefreshState::Stale(staleness) => ("stale", staleness == Staleness::Counted, None),
            RefreshState::Claimed { staleness, until } => (
                "claimed",
                staleness == Staleness::Counted,
                Some(until.millis().cast_signed()),
            ),
            RefreshState::Fresh => ("fresh", false, None),
        };

        let saved = sqlx::query(
            "update roadmap.refreshes
             set state = $2, counted = $3, claimed_until = $4, version = nextval('roadmap.refresh_versions'),
               stale_since = case when $2 = 'fresh' then null else stale_since end
             where tree = $1 and version = $5",
        )
        .bind(refresh.tree().text())
        .bind(state)
        .bind(counted)
        .bind(claimed_until)
        .bind(refresh.version().value().cast_signed())
        .execute(connection)
        .await
        .map_err(store_fault)?;

        Ok(saved.rows_affected() == 1)
    }

    // The refresh's row deleted, if the store still holds it at the version it was loaded at; false where it does not.
    pub async fn delete(
        &self,
        connection: &mut PgConnection,
        refresh: &ListingRefresh,
    ) -> Result<bool, StoreFault> {
        let deleted = sqlx::query("delete from roadmap.refreshes where tree = $1 and version = $2")
            .bind(refresh.tree().text())
            .bind(refresh.version().value().cast_signed())
            .execute(connection)
            .await
            .map_err(store_fault)?;

        Ok(deleted.rows_affected() == 1)
    }

    // Each tree's row deleted, every row locked first in tree order, as marks and saves take theirs.
    pub async fn purge(
        &self,
        connection: &mut PgConnection,
        trees: &[TreeId],
    ) -> Result<(), StoreFault> {
        let trees: Vec<String> = trees.iter().map(|tree| tree.text()).collect();

        sqlx::query(
            "select tree from roadmap.refreshes where tree = any($1::text[]) order by tree for update",
        )
        .bind(&trees)
        .execute(&mut *connection)
        .await
        .map_err(store_fault)?;

        sqlx::query("delete from roadmap.refreshes where tree = any($1::text[])")
            .bind(trees)
            .execute(connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

impl<H: PgHandle> RefreshRepository<H> for PgRefreshes {
    type Fault = StoreFault;

    async fn find(
        &self,
        handle: &mut H,
        tree: TreeId,
    ) -> Result<Option<ListingRefresh>, StoreFault> {
        let found = sqlx::query("select * from roadmap.refreshes where tree = $1")
            .bind(tree.text())
            .fetch_optional(handle.connection())
            .await
            .map_err(store_fault)?;

        found.as_ref().map(PgRefreshes::stored_refresh).transpose()
    }

    async fn find_claimable(
        &self,
        handle: &mut H,
        now: EpochMillis,
        limit: usize,
    ) -> Result<Vec<ListingRefresh>, StoreFault> {
        let found = sqlx::query(
            "select * from roadmap.refreshes
             where state = 'stale' or (state = 'claimed' and claimed_until <= $1)
             order by stale_since, tree
             limit $2",
        )
        .bind(now.millis().cast_signed())
        .bind(limit as i64)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(PgRefreshes::stored_refresh).collect()
    }
}
