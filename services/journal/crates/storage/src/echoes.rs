use binding::binding::JournalBinding;
use echoes::batch::EchoesWrite;
use echoes::ids::{AccountId, EchoId, PassageId};
use echoes::passages::Identity;
use echoes::ports::EchoRepository;
use echoes::selection::Dismissal;
use echoes::signals::StandingEcho;
use echoes::versions::CuratorVersion;
use pages::day::Day;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

use crate::echo_tables::PgEchoTables;
use crate::spans::SpanRow;

// `journal.echoes`, one row an echo, keyed by its two passages.

impl<H: PgHandle> EchoRepository<H> for PgEchoTables {
    type Fault = StoreFault;

    async fn find_echoes(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
    ) -> Result<Vec<StandingEcho>, StoreFault> {
        let found: Vec<StandingEchoRow> = sqlx::query_as(
            "select echo.*, matched.day as match_day,
               own.words as trigger_words, matched.words as match_words
             from journal.echoes echo
             join journal.spans own on own.account = echo.account and own.id = trigger_span
             join journal.spans matched on matched.account = echo.account and matched.id = match_span
             where echo.account = $1 and own.day = $2
             order by trigger_span, match_span",
        )
        .bind(account.as_str())
        .bind(day.text())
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

// An echo in its columns, beside the day of its older passage and the words of both.
pub struct StandingEchoRow {
    trigger_span: i64,
    match_span: i64,
    match_day: String,
    trigger_words: Vec<u8>,
    match_words: Vec<u8>,
    cosine: f32,
    relation: f32,
    curator: String,
}

impl StandingEchoRow {
    pub fn echo(self) -> Result<StandingEcho, UnreadColumn> {
        let match_day = Day::new(&self.match_day).map_err(|_| {
            let product = JournalBinding::PRODUCT;
            UnreadColumn::quoted(product, "journal.spans.day", &self.match_day)
        })?;
        let trigger = SpanRow::words("journal.spans.words", self.trigger_words)?;
        let matched = SpanRow::words("journal.spans.words", self.match_words)?;

        Ok(StandingEcho::new(
            EchoId::new(
                PassageId::new(self.trigger_span),
                PassageId::new(self.match_span),
            ),
            match_day,
            Dismissal::new(
                Identity::new(&trigger).hash(),
                Identity::new(&matched).hash(),
            ),
            self.cosine,
            self.relation,
            CuratorVersion::new(&self.curator),
        ))
    }
}

impl FromRow<'_, PgRow> for StandingEchoRow {
    fn from_row(row: &PgRow) -> Result<StandingEchoRow, sqlx::Error> {
        Ok(StandingEchoRow {
            trigger_span: row.try_get("trigger_span")?,
            match_span: row.try_get("match_span")?,
            match_day: row.try_get("match_day")?,
            trigger_words: row.try_get("trigger_words")?,
            match_words: row.try_get("match_words")?,
            cosine: row.try_get("cosine")?,
            relation: row.try_get("relation")?,
            curator: row.try_get("curator")?,
        })
    }
}
