use product_roadmap::PRODUCT;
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
            "activity_agent",
            include_str!("../../../migrations/0003_activity_agent.sql"),
        ),
        Migration::new(
            4,
            "agents",
            include_str!("../../../migrations/0004_agents.sql"),
        ),
        Migration::new(
            5,
            "assignments",
            include_str!("../../../migrations/0005_assignments.sql"),
        ),
    ],
);
