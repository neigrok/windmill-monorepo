use domain::PRODUCT;
use domain::account::Counts;
use domain::gallery::{Cover, Listing, RankCursor, Ranking};
use domain::ids::{AccountId, TreeId};
use domain::records::{Hue, Visibility};
use domain::repositories::ListingRepository;
use domain::time::EpochMillis;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `roadmap.listings`: one row per listed tree, what the gallery shows of it and what ranks it.
#[derive(Default)]
pub struct PgListings;

impl PgListings {
    // Every public listing, from `listings_public` alone wherever the visibility map covers it, less the hidden owners'.
    pub const PUBLIC_COUNT: &str = "select
           (select count(*) from roadmap.listings where reach = 'public')
         - (select count(*) from roadmap.listings where owner = any($1::text[]) and reach = 'public')";

    pub const FIRST_PUBLIC_PAGE: &str = "select * from roadmap.listings
         where reach = 'public' and owner <> all($2::text[])
         order by forks desc, updated_at desc, tree limit $1";

    // The row comparison bounds `listings_gallery`'s scan at the cursor, so a page reads what it holds and no more.
    pub const PUBLIC_PAGE_PAST: &str = "select * from roadmap.listings
         where reach = 'public'
           and (forks, updated_at) <= ($1, $2)
           and not (forks = $1 and updated_at = $2 and tree <= $3)
           and owner <> all($5::text[])
         order by forks desc, updated_at desc, tree limit $4";

    pub fn new() -> PgListings {
        PgListings
    }

    // How many rows the table holds.
    pub async fn count(&self, connection: &mut PgConnection) -> Result<u64, StoreFault> {
        let counted: i64 = sqlx::query_scalar("select count(*) from roadmap.listings")
            .fetch_one(connection)
            .await
            .map_err(store_fault)?;

        Ok(counted.cast_unsigned())
    }

    // Every listing, by its tree.
    pub async fn find_all(
        &self,
        connection: &mut PgConnection,
    ) -> Result<Vec<Listing>, StoreFault> {
        let rows = sqlx::query(
            "select tree, owner, title, done, total, dominant_kind, forks, updated_at, source, reach
             from roadmap.listings order by tree collate \"C\"",
        )
        .fetch_all(connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(PgListings::stored_listing).collect()
    }

    pub fn stored_listing(row: &PgRow) -> Result<Listing, StoreFault> {
        let tree: String = row.try_get("tree").map_err(store_fault)?;
        let owner: String = row.try_get("owner").map_err(store_fault)?;
        let title: String = row.try_get("title").map_err(store_fault)?;
        let done: i64 = row.try_get("done").map_err(store_fault)?;
        let total: i64 = row.try_get("total").map_err(store_fault)?;
        let dominant_kind: Option<String> = row.try_get("dominant_kind").map_err(store_fault)?;
        let forks: i64 = row.try_get("forks").map_err(store_fault)?;
        let updated_at: i64 = row.try_get("updated_at").map_err(store_fault)?;
        let source: Option<String> = row.try_get("source").map_err(store_fault)?;
        let reach: String = row.try_get("reach").map_err(store_fault)?;

        let tree = TreeId::new(&tree)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "roadmap.listings.tree", &tree))?;
        let dominant_kind = match dominant_kind {
            None => None,
            Some(name) => {
                let hue = Hue::palette().into_iter().find(|hue| hue.name() == name);
                Some(hue.ok_or_else(|| {
                    UnreadColumn::quoted(PRODUCT, "roadmap.listings.dominant_kind", &name)
                })?)
            }
        };
        let source = source
            .map(|source| {
                TreeId::new(&source)
                    .map_err(|_| UnreadColumn::quoted(PRODUCT, "roadmap.listings.source", &source))
            })
            .transpose()?;
        let reach = match reach.as_str() {
            "private" => Visibility::Private,
            "public" => Visibility::Public,
            _ => {
                return Err(UnreadColumn::quoted(PRODUCT, "roadmap.listings.reach", &reach).into());
            }
        };
        let done = usize::try_from(done).map_err(|_| {
            UnreadColumn::quoted(PRODUCT, "roadmap.listings.done", &done.to_string())
        })?;
        let total = usize::try_from(total).map_err(|_| {
            UnreadColumn::quoted(PRODUCT, "roadmap.listings.total", &total.to_string())
        })?;
        let forks = usize::try_from(forks).map_err(|_| {
            UnreadColumn::quoted(PRODUCT, "roadmap.listings.forks", &forks.to_string())
        })?;

        Ok(Listing::new(
            tree,
            AccountId::new(&owner),
            Cover::new(title, Counts::new(done, total), dominant_kind),
            Ranking::new(forks, EpochMillis::new(updated_at.cast_unsigned())),
            source,
            reach,
        ))
    }

    pub async fn put(
        &self,
        connection: &mut PgConnection,
        listings: &[&Listing],
    ) -> Result<(), StoreFault> {
        if listings.is_empty() {
            return Ok(());
        }

        let trees: Vec<String> = listings.iter().map(|listing| listing.tree().text()).collect();
        let owners: Vec<&str> = listings.iter().map(|listing| listing.owner().as_str()).collect();
        let titles: Vec<&str> = listings.iter().map(|listing| listing.cover().title()).collect();
        let done: Vec<i64> =
            listings.iter().map(|listing| listing.cover().counts().done() as i64).collect();
        let totals: Vec<i64> =
            listings.iter().map(|listing| listing.cover().counts().total() as i64).collect();
        let dominant_kinds: Vec<Option<&str>> =
            listings.iter().map(|listing| listing.cover().dominant_kind().map(Hue::name)).collect();
        let forks: Vec<i64> =
            listings.iter().map(|listing| listing.ranking().forks() as i64).collect();
        let updated_at: Vec<i64> = listings
            .iter()
            .map(|listing| listing.ranking().updated_at().millis().cast_signed())
            .collect();
        let sources: Vec<Option<String>> =
            listings.iter().map(|listing| listing.source().map(TreeId::text)).collect();
        let reaches: Vec<&str> = listings.iter().map(|listing| listing.reach().name()).collect();

        sqlx::query(
            "insert into roadmap.listings
               (tree, owner, title, done, total, dominant_kind, forks, updated_at, source, reach)
             select * from unnest(
               $1::text[], $2::text[], $3::text[], $4::bigint[], $5::bigint[], $6::text[], $7::bigint[],
               $8::bigint[], $9::text[], $10::text[]
             ) as row (tree, owner, title, done, total, dominant_kind, forks, updated_at, source, reach)
             order by tree
             on conflict (tree) do update set
               owner = excluded.owner, title = excluded.title, done = excluded.done, total = excluded.total,
               dominant_kind = excluded.dominant_kind, forks = excluded.forks, updated_at = excluded.updated_at,
               source = excluded.source, reach = excluded.reach",
        )
        .bind(trees)
        .bind(owners)
        .bind(titles)
        .bind(done)
        .bind(totals)
        .bind(dominant_kinds)
        .bind(forks)
        .bind(updated_at)
        .bind(sources)
        .bind(reaches)
        .execute(connection)
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    pub async fn remove(
        &self,
        connection: &mut PgConnection,
        trees: &[TreeId],
    ) -> Result<(), StoreFault> {
        if trees.is_empty() {
            return Ok(());
        }

        let trees: Vec<String> = trees.iter().map(|tree| tree.text()).collect();

        sqlx::query("delete from roadmap.listings where tree = any($1::text[])")
            .bind(trees)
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

        sqlx::query("delete from roadmap.listings where owner = any($1::text[])")
            .bind(owners)
            .execute(connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

impl<H: PgHandle> ListingRepository<H> for PgListings {
    type Fault = StoreFault;

    async fn count_public(
        &self,
        handle: &mut H,
        hidden: &[&AccountId],
    ) -> Result<usize, StoreFault> {
        let hidden: Vec<&str> = hidden.iter().map(|owner| owner.as_str()).collect();

        let counted: i64 = sqlx::query_scalar(PgListings::PUBLIC_COUNT)
            .bind(hidden)
            .fetch_one(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(counted.cast_unsigned() as usize)
    }

    async fn find_public_after(
        &self,
        handle: &mut H,
        after: Option<RankCursor>,
        limit: usize,
        hidden: &[&AccountId],
    ) -> Result<Vec<Listing>, StoreFault> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let hidden: Vec<&str> = hidden.iter().map(|owner| owner.as_str()).collect();
        let query = match after {
            None => sqlx::query(PgListings::FIRST_PUBLIC_PAGE).bind(limit).bind(hidden),
            // A cursor's numbers fit these columns: `RankCursor::new` refuses any past them.
            Some(cursor) => {
                let ranking = cursor.ranking();
                sqlx::query(PgListings::PUBLIC_PAGE_PAST)
                    .bind(ranking.forks() as i64)
                    .bind(ranking.updated_at().millis().cast_signed())
                    .bind(cursor.tree().text())
                    .bind(limit)
                    .bind(hidden)
            }
        };

        let found = query.fetch_all(handle.connection()).await.map_err(store_fault)?;
        found.iter().map(PgListings::stored_listing).collect()
    }
}
