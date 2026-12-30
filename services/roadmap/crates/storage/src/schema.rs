use domain::PRODUCT;
use sync_postgres::migrate::{Migration, Migrator};

// The `roadmap` schema, migrated after the engine's own.
pub const MIGRATOR: Migrator = Migrator::new(
    PRODUCT,
    &[
        Migration::new(
            1,
            "roadmap",
            include_str!("../../../migrations/0001_roadmap.sql"),
        ),
        Migration::new(
            2,
            "listings_public",
            include_str!("../../../migrations/0002_listings_public.sql"),
        ),
        Migration::new(
            3,
            "blocks",
            include_str!("../../../migrations/0003_blocks.sql"),
        ),
        Migration::new(
            4,
            "closed_roadmaps",
            include_str!("../../../migrations/0004_closed_roadmaps.sql"),
        ),
    ],
);
