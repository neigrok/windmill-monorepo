use std::ops::RangeInclusive;
use std::sync::Arc;

use actions::list_echoes::ListEchoes;
use echoes::standing::EchoList;
use product_journal::day::Day;
use service_shell::public::heavy_reads::{HeavyReads, ReadTurn};
use storage::echo_tables::PgEchoTables;
use sync_core::limits::ByteCount;
use sync_postgres::store::PgStore;

use crate::errors::ApiError;
use crate::public::routes::Reader;

// The lists of echoes, each of a whole journal where its reader asks for no fewer days. All pass one line and are answered from one room.
pub struct EchoLists {
    reads: HeavyReads,
    list: Arc<ListEchoes<PgStore, PgEchoTables>>,
}

impl EchoLists {
    // A list holds one of the doors' three connections: Echoes' worker takes another, and hello, an answer about Echoes and `/health` need one.
    pub const AT_ONCE: usize = 1;

    // What the lists hold until they are read. One account's share holds the longest list, of echoes of 80 English words each.
    pub const HELD: ByteCount = ByteCount::new(12 * 1024 * 1024);
    pub const ACCOUNT_HELD: ByteCount = ByteCount::new(3 * 1024 * 1024);

    // Lists of one account, waiting, read or answered: each device asks for one at a time.
    pub const ACCOUNT_REQUESTS: usize = 4;

    pub fn new(reads: HeavyReads, list: ListEchoes<PgStore, PgEchoTables>) -> Self {
        Self {
            reads,
            list: Arc::new(list),
        }
    }

    pub async fn read(
        &self,
        reader: &Reader,
        days: RangeInclusive<Day>,
    ) -> Result<(ReadTurn, EchoList), ApiError> {
        let list = Arc::clone(&self.list);
        let account = reader.account().clone();
        let read = async move { list.run(&account, days).await };

        let (turn, listed) = self.reads.read(reader.client().clone(), read).await?;
        Ok((turn, listed?))
    }
}
