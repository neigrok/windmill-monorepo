use domain::batch::Batch;
use domain::closed_roadmaps::ClosedRoadmap;
use domain::ids::{AccountId, TreeId};
use domain::repositories::{BatchWriter, ClosedRoadmapRepository};
use domain::time::EpochMillis;
use sqlx::PgConnection;
use storage::batch::PgBatchWriter;
use storage::closed_roadmaps::PgClosedRoadmaps;

use crate::support::with_postgres;

fn closed(root: u64, owner: &str, at: u64) -> ClosedRoadmap {
    ClosedRoadmap::new(
        TreeId::derived(root),
        AccountId::new(owner),
        EpochMillis::new(at),
    )
}

// The closings of roots 1 to 4, as the repository reads them back.
async fn held(connection: &mut PgConnection) -> Vec<ClosedRoadmap> {
    let roots = [1, 2, 3, 4].map(TreeId::derived);
    PgClosedRoadmaps::new().find(connection, &roots).await.unwrap()
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_root_closed_twice_keeps_its_first_date_and_its_closing_goes_when_it_is_opened_purged_or_its_owner_erased()
 {
    with_postgres("closed_roadmaps", async |_, tables| {
        let writer = PgBatchWriter::tables();
        let mut connection = tables.acquire().await.unwrap();

        let mut closings = Batch::new();
        closings.close_roadmap(closed(1, "John", 1_000));
        closings.close_roadmap(closed(2, "John", 2_000));
        closings.close_roadmap(closed(3, "Jane", 3_000));
        closings.close_roadmap(closed(5, "Jane", 5_000));
        writer.write(&mut *connection, &closings).await.unwrap();
        let mut again = Batch::new();
        again.close_roadmap(closed(1, "John", 9_000));
        writer.write(&mut *connection, &again).await.unwrap();
        let standing = held(&mut connection).await;

        let mut opened = Batch::new();
        opened.reopen_roadmap(TreeId::derived(1));
        opened.reopen_roadmap(TreeId::derived(4));
        writer.write(&mut *connection, &opened).await.unwrap();
        let without_the_opened = held(&mut connection).await;

        let mut purged = Batch::new();
        purged.purge(&[TreeId::derived(3)]);
        writer.write(&mut *connection, &purged).await.unwrap();
        let without_the_purged = held(&mut connection).await;

        let mut erased = Batch::new();
        erased.erase(AccountId::new("John"), &[]);
        writer.write(&mut *connection, &erased).await.unwrap();
        let without_john = held(&mut connection).await;
        let counted = PgClosedRoadmaps::new().count(&mut connection).await.unwrap();

        let first = closed(1, "John", 1_000);
        let second = closed(2, "John", 2_000);
        let third = closed(3, "Jane", 3_000);
        assert_eq!(standing, [first, second.clone(), third.clone()]);
        assert_eq!(without_the_opened, [second.clone(), third]);
        assert_eq!(without_the_purged, [second]);
        assert_eq!(without_john, []);
        assert_eq!(counted, 1);
    })
    .await;
}
