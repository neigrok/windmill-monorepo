use std::ops::RangeInclusive;

use binding::binding::JournalBinding;
use echoes::batch::EchoesWrite;
use echoes::ids::{AccountId, EchoId};
use echoes::ports::EchoRepository;
use echoes::standing::{EchoSide, EchoWorth, StandingEcho};
use echoes::versions::CuratorVersion;
use product_journal::day::Day;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

use crate::echo_tables::PgEchoTables;
use crate::spans::SpanColumns;

// `journal.echoes`, one row an echo, keyed by its two passages.

impl<H: PgHandle> EchoRepository<H> for PgEchoTables {
    type Fault = StoreFault;

    async fn find_echoes(
        &self,
        handle: &mut H,
        account: &AccountId,
        days: RangeInclusive<Day>,
        limit: usize,
    ) -> Result<Vec<StandingEcho>, StoreFault> {
        let found: Vec<StandingEchoRow> = sqlx::query_as(
            "select echo.*,
               own.day as trigger_day, own.start as trigger_start, own.words as trigger_words,
               matched.day as match_day, matched.start as match_start, matched.words as match_words,
               exists (
                 select from journal.echo_signals signal
                 where signal.account = echo.account and signal.trigger_span = echo.trigger_span
                   and signal.match_span = echo.match_span and signal.reaction = 'useful') as is_useful
             from journal.echoes echo
             join journal.spans own on own.account = echo.account and own.id = trigger_span
             join journal.spans matched on matched.account = echo.account and matched.id = match_span
             where echo.account = $1 and own.day between $2 and $3
             order by own.day desc, trigger_span, match_span limit $4",
        )
        .bind(account.as_str())
        .bind(days.start().text())
        .bind(days.end().text())
        .bind(limit as i64)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let echoes = found.into_iter().map(StandingEchoRow::echo);
        Ok(echoes.collect::<Result<_, UnreadColumn>>()?)
    }

    async fn find_days_pointing_at(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
        limit: usize,
    ) -> Result<Vec<Day>, StoreFault> {
        let found: Vec<String> = sqlx::query_scalar(
            "select distinct own.day
             from journal.echoes echo
             join journal.spans own on own.account = echo.account and own.id = trigger_span
             join journal.spans matched on matched.account = echo.account and matched.id = match_span
             where echo.account = $1 and matched.day = $2
             order by own.day desc limit $3",
        )
        .bind(account.as_str())
        .bind(day.text())
        .bind(limit as i64)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let days = found.iter().map(|text| {
            Day::new(text).map_err(|_| {
                UnreadColumn::quoted(JournalBinding::PRODUCT, "journal.spans.day", text)
            })
        });
        Ok(days.collect::<Result<_, UnreadColumn>>()?)
    }
}

impl PgEchoTables {
    pub async fn write_echoes<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
        write: &EchoesWrite,
    ) -> Result<(), StoreFault> {
        let (curation, curator) = match write {
            EchoesWrite::Curated { curation, curator } => (curation, curator),
            EchoesWrite::Cleared => {
                sqlx::query(
                    "delete from journal.echoes where account = $1 and trigger_span in (
                       select id from journal.spans where account = $1 and day = $2)",
                )
                .bind(account.as_str())
                .bind(day.text())
                .execute(handle.connection())
                .await
                .map_err(store_fault)?;
                return Ok(());
            }
        };

        let refused = curation.refused();
        sqlx::query(
            "delete from journal.echoes echo
             using unnest($2::bigint[], $3::bigint[]) as refused (trigger_span, match_span)
             where echo.account = $1 and echo.trigger_span = refused.trigger_span
               and echo.match_span = refused.match_span",
        )
        .bind(account.as_str())
        .bind(refused.iter().map(|echo| echo.trigger().value()).collect::<Vec<_>>())
        .bind(refused.iter().map(|echo| echo.matched().value()).collect::<Vec<_>>())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        let kept = curation.kept();
        let ids: Vec<EchoId> = kept.iter().map(|echo| echo.pairing().echo()).collect();
        sqlx::query(
            "insert into journal.echoes (account, trigger_span, match_span, cosine, relation, is_own_voice, curator)
             select $1, trigger_span, match_span, cosine, relation, is_own_voice, $7
             from unnest($2::bigint[], $3::bigint[], $4::real[], $5::real[], $6::boolean[])
               as kept (trigger_span, match_span, cosine, relation, is_own_voice)
             where exists (select from journal.spans where account = $1 and id = trigger_span)
               and exists (select from journal.spans where account = $1 and id = match_span)
             on conflict (account, trigger_span, match_span) do update set
               cosine = excluded.cosine, relation = excluded.relation,
               is_own_voice = excluded.is_own_voice, curator = excluded.curator",
        )
        .bind(account.as_str())
        .bind(ids.iter().map(|echo| echo.trigger().value()).collect::<Vec<_>>())
        .bind(ids.iter().map(|echo| echo.matched().value()).collect::<Vec<_>>())
        .bind(kept.iter().map(|echo| echo.pairing().cosine()).collect::<Vec<_>>())
        .bind(kept.iter().map(|echo| echo.relation()).collect::<Vec<_>>())
        .bind(kept.iter().map(|echo| echo.is_own_voice()).collect::<Vec<_>>())
        .bind(curator.as_str())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }
}

// An echo in its columns, beside its two passages and whether it was called useful.
pub struct StandingEchoRow {
    trigger: SpanColumns,
    matched: SpanColumns,
    cosine: f32,
    relation: f32,
    is_own_voice: bool,
    curator: String,
    is_useful: bool,
}

impl StandingEchoRow {
    pub fn echo(self) -> Result<StandingEcho, UnreadColumn> {
        let side = |said: SpanColumns| Ok(EchoSide::new(said.id(), said.day()?, said.passage()?));
        let curator = CuratorVersion::new(&self.curator);
        let worth = EchoWorth::new(self.cosine, self.relation, self.is_own_voice, curator);

        Ok(StandingEcho::new(
            side(self.trigger)?,
            side(self.matched)?,
            worth,
            self.is_useful,
        ))
    }
}

impl FromRow<'_, PgRow> for StandingEchoRow {
    fn from_row(row: &PgRow) -> Result<StandingEchoRow, sqlx::Error> {
        Ok(StandingEchoRow {
            trigger: SpanColumns::new(
                row,
                "trigger_span",
                "trigger_day",
                "trigger_start",
                "trigger_words",
            )?,
            matched: SpanColumns::new(
                row,
                "match_span",
                "match_day",
                "match_start",
                "match_words",
            )?,
            cosine: row.try_get("cosine")?,
            relation: row.try_get("relation")?,
            is_own_voice: row.try_get("is_own_voice")?,
            curator: row.try_get("curator")?,
            is_useful: row.try_get("is_useful")?,
        })
    }
}
