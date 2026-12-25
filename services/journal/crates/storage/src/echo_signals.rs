use echoes::ids::{AccountId, EchoId};
use echoes::signals::{EchoSignal, Reaction};
use sync_postgres::errors::store_fault;
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

use crate::echo_tables::PgEchoTables;

// `journal.echo_signals`, one row a thing the reader did with an echo.

impl PgEchoTables {
    // One given already adds nothing, and so does one to an echo whose passage is gone.
    pub async fn add_signals<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
        signals: &[EchoSignal],
    ) -> Result<(), StoreFault> {
        let ids: Vec<EchoId> = signals.iter().map(|signal| signal.echo().id()).collect();
        let reactions = signals.iter().map(|signal| match signal.reaction() {
            Reaction::Opened => "opened",
            Reaction::Useful => "useful",
            Reaction::NotUseful => "not_useful",
        });

        sqlx::query(
            "insert into journal.echo_signals (account, trigger_span, match_span, reaction, cosine, relation, curator)
             select $1, trigger_span, match_span, reaction, cosine, relation, curator
             from unnest($2::bigint[], $3::bigint[], $4::text[], $5::real[], $6::real[], $7::text[])
               as given (trigger_span, match_span, reaction, cosine, relation, curator)
             where exists (select from journal.spans where account = $1 and id = trigger_span)
               and exists (select from journal.spans where account = $1 and id = match_span)
             on conflict do nothing",
        )
        .bind(account.as_str())
        .bind(ids.iter().map(|echo| echo.trigger().value()).collect::<Vec<_>>())
        .bind(ids.iter().map(|echo| echo.matched().value()).collect::<Vec<_>>())
        .bind(reactions.collect::<Vec<_>>())
        .bind(signals.iter().map(|signal| signal.echo().worth().cosine()).collect::<Vec<_>>())
        .bind(signals.iter().map(|signal| signal.echo().worth().relation()).collect::<Vec<_>>())
        .bind(signals.iter().map(|signal| signal.echo().worth().curator().as_str()).collect::<Vec<_>>())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }
}
