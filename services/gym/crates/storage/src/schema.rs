use product_gym::PRODUCT;
use sync_postgres::migrate::{Migration, Migrator};

// The `gym` schema, migrated after the engine's own.
pub const MIGRATOR: Migrator = Migrator::new(
    PRODUCT,
    &[Migration::new(
        1,
        "gym",
        include_str!("../../../migrations/0001_gym.sql"),
    )],
);
