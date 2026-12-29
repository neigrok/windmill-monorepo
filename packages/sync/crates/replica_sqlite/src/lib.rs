#[cfg(test)]
mod acts;
pub mod asked;
pub mod connections;
#[cfg(test)]
mod cut_changes;
#[cfg(test)]
mod cut_pulling;
#[cfg(test)]
mod cut_sending;
pub mod engine;
pub mod entropy;
pub mod errors;
#[cfg(test)]
mod failing;
pub mod file;
pub mod function;
mod kept_views;
pub mod keyed_table;
#[cfg(test)]
mod killing;
mod lane;
mod port;
#[cfg(test)]
mod sent_gestures;
pub mod turn;
pub mod watch;

// A workspace that does not include `sqlite.toml` would build another SQLite than the tests run over, so it builds none.
const _: &str = env!(
    "LIBSQLITE3_FLAGS",
    "SQLite's flags are not set: build inside a workspace whose cargo configuration includes the sqlite.toml of sync_replica_sqlite"
);
