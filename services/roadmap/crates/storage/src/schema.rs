use sqlx::PgConnection;
use sync_postgres::migrate::{Migration, Migrator};
use sync_postgres::store::{PgProductStorage, PgRead};

// The `roadmap` schema, migrated after the engine's own.
pub const MIGRATOR: Migrator = Migrator::new(
    "roadmap",
    &[Migration::new(
        1,
        "roadmap",
        include_str!("../../../migrations/0001_roadmap.sql"),
    )],
);

// What a repository runs its statements on: the admitting transaction's storage, a read snapshot, or a connection
// of its own.
pub trait PgHandle: Send {
    fn connection(&mut self) -> &mut PgConnection;
}

impl PgHandle for PgProductStorage {
    fn connection(&mut self) -> &mut PgConnection {
        PgProductStorage::connection(self)
    }
}

impl PgHandle for PgRead {
    fn connection(&mut self) -> &mut PgConnection {
        PgRead::connection(self)
    }
}

impl PgHandle for PgConnection {
    fn connection(&mut self) -> &mut PgConnection {
        self
    }
}
