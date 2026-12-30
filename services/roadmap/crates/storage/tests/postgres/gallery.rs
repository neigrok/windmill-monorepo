use std::time::Duration;

use domain::account::Counts;
use domain::gallery::{Cover, Listing, RankCursor, Ranking};
use domain::ids::{AccountId, TreeId};
use domain::records::{Hue, Visibility};
use domain::repositories::ListingRepository;
use domain::time::EpochMillis;
use storage::listings::PgListings;

use crate::support::with_postgres;

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_gallery_seeks_public_listings_page_by_page_in_rank_order_through_ties_and_leaves_hidden_owners_out()
 {
    with_postgres("gallery_order", async |_, tables| {
        let listing = |tree: u64, title: &str, forks: usize, updated_at: u64, reach: Visibility| {
            let owner = if tree < 6 { "John Doe" } else { "Jane Doe" };
            Listing::new(
                TreeId::derived(tree),
                AccountId::new(owner),
                Cover::new(title.to_owned(), Counts::new(1, 3), Some(Hue::Sky)),
                Ranking::new(forks, EpochMillis::new(updated_at)),
                None,
                reach,
            )
        };
        let listings = [
            listing(1, "Quiet plan", 0, 1000, Visibility::Public),
            listing(2, "Popular plan", 20, 1000, Visibility::Public),
            listing(3, "Fresh popular plan", 20, 2000, Visibility::Public),
            listing(
                4,
                "Twin of fresh popular plan",
                20,
                2000,
                Visibility::Public,
            ),
            listing(5, "Private plan", 50, 3000, Visibility::Private),
            listing(6, "Recent plan", 10, 3000, Visibility::Public),
            listing(7, "Jane's private plan", 10, 3000, Visibility::Private),
        ];
        let listings_repo = PgListings::new();
        let mut connection = tables.acquire().await.unwrap();
        listings_repo.put(&mut connection, &listings.iter().collect::<Vec<_>>()).await.unwrap();

        let first_page =
            listings_repo.find_public_after(&mut *connection, None, 1, &[]).await.unwrap();
        let first_cursor = first_page.last().map(RankCursor::from);
        let after_twin_tie =
            listings_repo.find_public_after(&mut *connection, first_cursor, 2, &[]).await.unwrap();
        let twin_cursor = after_twin_tie.last().map(RankCursor::from);
        let last_page =
            listings_repo.find_public_after(&mut *connection, twin_cursor, 3, &[]).await.unwrap();
        let count = listings_repo.count_public(&mut *connection, &[]).await.unwrap();

        let jane = AccountId::new("Jane Doe");
        let without_jane =
            listings_repo.find_public_after(&mut *connection, None, 9, &[&jane]).await.unwrap();
        let without_jane_past = listings_repo
            .find_public_after(&mut *connection, first_cursor, 9, &[&jane])
            .await
            .unwrap();
        let count_without_jane =
            listings_repo.count_public(&mut *connection, &[&jane]).await.unwrap();

        let mut ranked: Vec<&Listing> =
            listings.iter().filter(|listing| listing.reach() == Visibility::Public).collect();
        ranked.sort_by_key(|listing| listing.rank());
        let ranked_titles: Vec<&str> =
            ranked.iter().map(|listing| listing.cover().title()).collect();
        let paged_titles: Vec<&str> = first_page
            .iter()
            .chain(&after_twin_tie)
            .chain(&last_page)
            .map(|listing| listing.cover().title())
            .collect();
        assert_eq!(
            ranked_titles,
            [
                "Fresh popular plan",
                "Twin of fresh popular plan",
                "Popular plan",
                "Recent plan",
                "Quiet plan"
            ]
        );
        assert_eq!(paged_titles, ranked_titles);
        assert_eq!(first_page[0], listings[2]);
        assert_eq!(count, 5);

        let titles = |listed: &[Listing]| -> Vec<String> {
            listed.iter().map(|listing| listing.cover().title().to_owned()).collect()
        };
        assert_eq!(
            titles(&without_jane),
            [
                "Fresh popular plan",
                "Twin of fresh popular plan",
                "Popular plan",
                "Quiet plan"
            ]
        );
        assert_eq!(
            titles(&without_jane_past),
            ["Twin of fresh popular plan", "Popular plan", "Quiet plan"]
        );
        assert_eq!(count_without_jane, 4);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_gallery_page_reads_the_index_from_its_cursor_on_and_the_count_reads_its_own_index_once_analyzed()
 {
    with_postgres("gallery_plans", async |_, tables| {
        let mut connection = tables.acquire().await.unwrap();
        sqlx::query("alter table roadmap.listings set (autovacuum_enabled = false)")
            .execute(&mut *connection)
            .await
            .unwrap();
        sqlx::query(
            "insert into roadmap.listings
             select 't_' || lpad(to_hex(n), 16, '0'), 'u' || (n % 900), 'Big plan ' || n, 0, 3, null,
                    case when n % 10 = 0 then n % 37 else 0 end, 1700000000000 + (n * 7919) % 5000000, null,
                    case when n % 4 = 0 then 'private' else 'public' end
             from generate_series(1, 8000) n",
        )
        .execute(&mut *connection)
        .await
        .unwrap();

        let listings_repo = PgListings::new();
        let deep = listings_repo.find_public_after(&mut *connection, None, 4000, &[]).await.unwrap();
        let cursor = deep.last().map(RankCursor::from).unwrap();
        let statements = [
            format!("prepare first_page(bigint, text[]) as {}", PgListings::FIRST_PUBLIC_PAGE),
            format!("prepare page_past(bigint, bigint, text, bigint, text[]) as {}", PgListings::PUBLIC_PAGE_PAST),
            format!("prepare public_count(text[]) as {}", PgListings::PUBLIC_COUNT),
        ];
        for statement in statements {
            sqlx::query(sqlx::AssertSqlSafe(statement)).execute(&mut *connection).await.unwrap();
        }
        let executions = [
            "first_page(61, '{u901}')".to_owned(),
            format!(
                "page_past({}, {}, '{}', 61, '{{u901}}')",
                cursor.ranking().forks(),
                cursor.ranking().updated_at().millis(),
                cursor.tree().text()
            ),
            "public_count('{u901}')".to_owned(),
        ];
        let plans = async |connection: &mut sqlx::PgConnection, mode: &str| {
            let set = format!("set plan_cache_mode = {mode}");
            sqlx::query(sqlx::AssertSqlSafe(set)).execute(&mut *connection).await.unwrap();

            let mut plans = Vec::new();
            for execution in &executions {
                let explain = format!("explain (analyze, costs off, timing off, summary off) execute {execution}");
                let lines: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(explain))
                    .fetch_all(&mut *connection)
                    .await
                    .unwrap();
                let told: Vec<String> = lines
                    .iter()
                    .map(|line| line.trim().trim_start_matches("->").trim())
                    .filter_map(|line| match line.split_once(':') {
                        Some((label @ ("Index Cond" | "Filter" | "Recheck Cond"), _)) => Some(label.to_owned()),
                        Some(("Rows Removed by Filter" | "Heap Fetches", _)) | None => Some(line.to_owned()),
                        Some(_) => None,
                    })
                    .collect();
                plans.push(told.join(" / "));
            }
            plans
        };

        let unanalyzed = [
            plans(&mut connection, "force_custom_plan").await,
            plans(&mut connection, "force_generic_plan").await,
        ];
        let mut pages = (1, 0);
        for _ in 0..50 {
            sqlx::query("vacuum analyze roadmap.listings").execute(&mut *connection).await.unwrap();
            pages = sqlx::query_as(
                "select relpages, relallvisible from pg_class where oid = 'roadmap.listings'::regclass",
            )
            .fetch_one(&mut *connection)
            .await
            .unwrap();
            if pages.0 == pages.1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let analyzed = [
            plans(&mut connection, "force_custom_plan").await,
            plans(&mut connection, "force_generic_plan").await,
        ];

        let first_page = "Limit (actual rows=61 loops=1) / Index Scan using listings_gallery on listings (actual rows=61 loops=1) / Filter";
        let page_past = "Limit (actual rows=61 loops=1) / Index Scan using listings_gallery on listings (actual rows=61 loops=1) / Index Cond / Filter / Rows Removed by Filter: 1";
        let unanalyzed_count = "Result (actual rows=1 loops=1) / InitPlan 1 (returns $0) / Aggregate (actual rows=1 loops=1) / Bitmap Heap Scan on listings (actual rows=6000 loops=1) / Recheck Cond / Bitmap Index Scan on listings_public (actual rows=6000 loops=1) / InitPlan 2 (returns $1) / Aggregate (actual rows=1 loops=1) / Bitmap Heap Scan on listings listings_1 (actual rows=0 loops=1) / Recheck Cond / BitmapAnd (actual rows=0 loops=1) / Bitmap Index Scan on listings_public (actual rows=6000 loops=1) / Bitmap Index Scan on listings_owner (actual rows=0 loops=1) / Index Cond";
        let analyzed_count = "Result (actual rows=1 loops=1) / InitPlan 1 (returns $0) / Aggregate (actual rows=1 loops=1) / Index Only Scan using listings_public on listings (actual rows=6000 loops=1) / Heap Fetches: 0 / InitPlan 2 (returns $1) / Aggregate (actual rows=1 loops=1) / Bitmap Heap Scan on listings listings_1 (actual rows=0 loops=1) / Recheck Cond / Filter / Bitmap Index Scan on listings_owner (actual rows=0 loops=1) / Index Cond";
        assert_eq!(
            unanalyzed,
            [
                [
                    "Limit (actual rows=61 loops=1) / Sort (actual rows=61 loops=1) / Bitmap Heap Scan on listings (actual rows=6000 loops=1) / Recheck Cond / Filter / Bitmap Index Scan on listings_public (actual rows=6000 loops=1)",
                    "Limit (actual rows=61 loops=1) / Sort (actual rows=61 loops=1) / Bitmap Heap Scan on listings (actual rows=2000 loops=1) / Recheck Cond / Filter / Rows Removed by Filter: 1 / Bitmap Index Scan on listings_gallery (actual rows=2001 loops=1) / Index Cond",
                    unanalyzed_count,
                ],
                [first_page, page_past, unanalyzed_count],
            ]
        );
        assert_eq!(pages, (115, 115));
        assert_eq!(
            analyzed,
            [[first_page, page_past, analyzed_count], [first_page, page_past, analyzed_count]]
        );
    })
    .await;
}
