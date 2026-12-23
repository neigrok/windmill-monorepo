use binding::binding::JournalBinding;
use sync_postgres::migrate::{Migration, Migrator};

// The `journal` schema, migrated after the engine's own.
pub const MIGRATOR: Migrator = Migrator::new(
    JournalBinding::PRODUCT,
    &[Migration::new(
        1,
        "journal",
        include_str!("../../../migrations/0001_journal.sql"),
    )],
);
