use binding::echo_tables::SpanTable;
use echoes::ids::AccountId;
use pages::day::Day;
use sync_postgres::errors::store_fault;
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `journal.spans`, one row a passage.
#[derive(Default)]
pub struct PgSpans;

impl PgSpans {
    pub fn new() -> PgSpans {
        PgSpans
    }
}

impl<H: PgHandle> SpanTable<H> for PgSpans {
    async fn clear(
        &self,
        handle: &mut H,
        account: &AccountId,
        days: &[Day],
    ) -> Result<(), StoreFault> {
        if days.is_empty() {
            return Ok(());
        }

        let days: Vec<String> = days.iter().map(|day| day.text()).collect();

        sqlx::query("delete from journal.spans where account = $1 and day = any($2::text[])")
            .bind(account.as_str())
            .bind(days)
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}
