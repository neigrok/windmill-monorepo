use std::collections::HashSet;

use binding::binding::JournalBinding;
use echoes::ids::AccountId;
use echoes::passages::IdentityHash;
use echoes::ports::DismissalRepository;
use echoes::selection::Dismissal;
use echoes::signals::EchoSignal;
use product_journal::day::Day;
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

use crate::echo_tables::PgEchoTables;

// `journal.echo_dismissals`, one row a pair of texts the reader waved apart.

impl<H: PgHandle> DismissalRepository<H> for PgEchoTables {
    type Fault = StoreFault;

    async fn find_dismissals(
        &self,
        handle: &mut H,
        account: &AccountId,
        triggers: &[IdentityHash],
    ) -> Result<HashSet<Dismissal>, StoreFault> {
        let found: Vec<(Vec<u8>, Vec<u8>)> = sqlx::query_as(
            "select trigger_hash, match_hash from journal.echo_dismissals
             where account = $1 and trigger_hash = any($2::bytea[])",
        )
        .bind(account.as_str())
        .bind(triggers.iter().map(|hash| hash.bytes().as_slice()).collect::<Vec<_>>())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let hash = |column, bytes: Vec<u8>| {
            let hash = bytes.as_slice().try_into().map(IdentityHash::held);
            hash.map_err(|_| UnreadColumn::new(JournalBinding::PRODUCT, column, &bytes))
        };
        let dismissals = found.into_iter().map(|(trigger, matched)| {
            Ok(Dismissal::new(
                hash("journal.echo_dismissals.trigger_hash", trigger)?,
                hash("journal.echo_dismissals.match_hash", matched)?,
            ))
        });
        Ok(dismissals.collect::<Result<_, UnreadColumn>>()?)
    }
}

impl PgEchoTables {
    // Each pair waved apart, on the days its passages stand. One that is stored already, or whose passage is gone, adds nothing.
    pub async fn add_dismissals<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
        signals: &[EchoSignal],
    ) -> Result<(), StoreFault> {
        let dismissed: Vec<_> = signals
            .iter()
            .filter_map(|signal| Some((signal.echo().id(), signal.dismissal()?)))
            .collect();

        let trigger_hashes = dismissed.iter().map(|(_, pair)| pair.trigger().bytes().to_vec());
        let match_hashes = dismissed.iter().map(|(_, pair)| pair.matched().bytes().to_vec());
        sqlx::query(
            "insert into journal.echo_dismissals (account, trigger_hash, match_hash, day, match_day)
             select $1, trigger_hash, match_hash, own.day, matched.day
             from unnest($2::bigint[], $3::bigint[], $4::bytea[], $5::bytea[])
               as dismissed (trigger_span, match_span, trigger_hash, match_hash)
             join journal.spans own on own.account = $1 and own.id = trigger_span
             join journal.spans matched on matched.account = $1 and matched.id = match_span
             on conflict do nothing",
        )
        .bind(account.as_str())
        .bind(dismissed.iter().map(|(echo, _)| echo.trigger().value()).collect::<Vec<_>>())
        .bind(dismissed.iter().map(|(echo, _)| echo.matched().value()).collect::<Vec<_>>())
        .bind(trigger_hashes.collect::<Vec<_>>())
        .bind(match_hashes.collect::<Vec<_>>())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    // Every pair with a text of this day, on either side.
    pub async fn clear_dismissals<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
    ) -> Result<(), StoreFault> {
        sqlx::query(
            "delete from journal.echo_dismissals where account = $1 and (day = $2 or match_day = $2)",
        )
        .bind(account.as_str())
        .bind(day.text())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }
}
