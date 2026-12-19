pub mod account_fences;
pub mod accounts;
pub mod claims;
pub mod columns;
pub mod erased_accounts;
pub mod errors;
pub mod import;
pub mod meta;
pub mod migrate;
pub mod replicas;
pub mod requests;
pub mod results;
pub mod revisions;
pub mod rows;
pub mod scope_sums;
pub mod scopes;
pub mod store;
pub mod tools;
pub mod visibility;

// The crate's own database tests share tests/support with its integration tests, which name it `sync_postgres`.
#[cfg(test)]
extern crate self as sync_postgres;

#[cfg(test)]
#[path = "../tests/support/measured.rs"]
mod measured;

#[cfg(test)]
#[path = "../tests/support/database.rs"]
mod test_database;
