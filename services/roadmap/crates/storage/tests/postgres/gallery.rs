use domain::account::Counts;
use domain::gallery::{Cover, Listing, Ranking};
use domain::ids::{AccountId, TreeId};
use domain::records::{Hue, Visibility};
use domain::repositories::ListingRepository;
use domain::time::EpochMillis;
use storage::listings::PgListings;

use crate::support::with_postgres;

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_gallery_pages_public_listings_in_rank_order() {
    with_postgres("gallery_order", async |_, tables| {
        let listing = |tree: u64, title: &str, forks: usize, updated_at: u64, reach: Visibility| {
            Listing::new(
                TreeId::derived(tree),
                AccountId::new("John Doe"),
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
        ];
        let listings_repo = PgListings::new();
        let mut connection = tables.acquire().await.unwrap();
        listings_repo.put(&mut connection, &listings.iter().collect::<Vec<_>>()).await.unwrap();

        let first_page = listings_repo.find_public_page(&mut *connection, 0, 3).await.unwrap();
        let second_page = listings_repo.find_public_page(&mut *connection, 3, 3).await.unwrap();

        let mut ranked: Vec<&Listing> =
            listings.iter().filter(|listing| listing.reach() == Visibility::Public).collect();
        ranked.sort_by_key(|listing| listing.rank());
        let ranked_titles: Vec<&str> =
            ranked.iter().map(|listing| listing.cover().title()).collect();
        let paged_titles: Vec<&str> =
            first_page.iter().chain(&second_page).map(|listing| listing.cover().title()).collect();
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
    })
    .await;
}
