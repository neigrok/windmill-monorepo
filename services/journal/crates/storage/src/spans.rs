use binding::binding::JournalBinding;
use echoes::ids::{AccountId, PassageId};
use echoes::passages::Passage;
use echoes::ports::PassageRepository;
use echoes::reconcile::{CutPassage, PagePassages, StoredPassage};
use echoes::retrieval::{EmbeddedPassage, Embedding};
use echoes::versions::EmbedVersion;
use pages::day::Day;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

use crate::echo_tables::PgEchoTables;

// `journal.spans`, one row a passage. Its echoes, and what was said to them, go with it.

impl<H: PgHandle> PassageRepository<H> for PgEchoTables {
    type Fault = StoreFault;

    async fn find_passages(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
    ) -> Result<Vec<StoredPassage>, StoreFault> {
        let found: Vec<SpanRow> = sqlx::query_as(
            "select * from journal.spans where account = $1 and day = $2 order by start",
        )
        .bind(account.as_str())
        .bind(day.text())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let passages = found.into_iter().map(SpanRow::passage);
        Ok(passages.collect::<Result<_, UnreadColumn>>()?)
    }

    async fn find_newest(
        &self,
        handle: &mut H,
        account: &AccountId,
        embed: &EmbedVersion,
        limit: usize,
    ) -> Result<Vec<EmbeddedPassage>, StoreFault> {
        let found: Vec<SpanRow> = sqlx::query_as(
            "select * from (
               select * from journal.spans where account = $1 and embed = $2
               order by day desc, start desc limit $3
             ) newest order by day, start",
        )
        .bind(account.as_str())
        .bind(embed.as_str())
        .bind(limit as i64)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let passages = found.into_iter().map(|row| {
            let day = row.day()?;
            Ok(row.passage()?.into_embedded(day))
        });
        Ok(passages.collect::<Result<_, UnreadColumn>>()?)
    }
}

impl PgEchoTables {
    pub async fn clear_passages<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
        days: &[Day],
    ) -> Result<(), StoreFault> {
        let days: Vec<String> = days.iter().map(|day| day.text()).collect();

        sqlx::query("delete from journal.spans where account = $1 and day = any($2::text[])")
            .bind(account.as_str())
            .bind(days)
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }

    // The day's passages in place of those it had: the vanished go, a kept one moves to where it lies now, a new one gets an id.
    pub async fn replace_passages<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
        passages: &PagePassages,
    ) -> Result<(), StoreFault> {
        let vanished: Vec<i64> = passages.vanished().iter().map(|id| id.value()).collect();
        sqlx::query("delete from journal.spans where account = $1 and id = any($2::bigint[])")
            .bind(account.as_str())
            .bind(vanished)
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        let (kept, new): (Vec<&CutPassage>, Vec<&CutPassage>) =
            passages.passages().iter().partition(|passage| passage.id().is_some());

        let kept_ids: Vec<i64> =
            kept.iter().filter_map(|passage| passage.id()).map(PassageId::value).collect();
        sqlx::query(
            "update journal.spans span
             set start = kept.start, words = kept.words, vector = kept.vector, embed = $6
             from unnest($2::bigint[], $3::bigint[], $4::bytea[], $5::bytea[]) as kept (id, start, words, vector)
             where span.account = $1 and span.id = kept.id",
        )
        .bind(account.as_str())
        .bind(kept_ids)
        .bind(kept.iter().map(|kept| kept.passage().start() as i64).collect::<Vec<_>>())
        .bind(kept.iter().map(|kept| kept.passage().text().as_bytes()).collect::<Vec<_>>())
        .bind(kept.iter().map(|kept| SpanRow::vector(kept.embedding())).collect::<Vec<_>>())
        .bind(passages.embed().as_str())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        sqlx::query(
            "insert into journal.spans (account, day, start, words, vector, embed)
             select $1, $2, start, words, vector, $6
             from unnest($3::bigint[], $4::bytea[], $5::bytea[]) as new (start, words, vector)",
        )
        .bind(account.as_str())
        .bind(day.text())
        .bind(new.iter().map(|new| new.passage().start() as i64).collect::<Vec<_>>())
        .bind(new.iter().map(|new| new.passage().text().as_bytes()).collect::<Vec<_>>())
        .bind(new.iter().map(|new| SpanRow::vector(new.embedding())).collect::<Vec<_>>())
        .bind(passages.embed().as_str())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }
}

// A passage in its columns.
pub struct SpanRow {
    id: i64,
    day: String,
    start: i64,
    words: Vec<u8>,
    vector: Vec<u8>,
    embed: String,
}

impl SpanRow {
    // Each component as its four bytes, the lowest first.
    pub fn vector(embedding: &Embedding) -> Vec<u8> {
        embedding.components().iter().flat_map(|component| component.to_le_bytes()).collect()
    }

    pub fn words(column: &'static str, bytes: Vec<u8>) -> Result<String, UnreadColumn> {
        String::from_utf8(bytes)
            .map_err(|error| UnreadColumn::new(JournalBinding::PRODUCT, column, error.as_bytes()))
    }

    pub fn day(&self) -> Result<Day, UnreadColumn> {
        Day::new(&self.day).map_err(|_| {
            UnreadColumn::quoted(JournalBinding::PRODUCT, "journal.spans.day", &self.day)
        })
    }

    pub fn passage(self) -> Result<StoredPassage, UnreadColumn> {
        let unread =
            |column, bytes: &[u8]| UnreadColumn::new(JournalBinding::PRODUCT, column, bytes);

        let (components, []) = self.vector.as_chunks::<4>() else {
            return Err(unread("journal.spans.vector", &self.vector));
        };
        let components = components.iter().map(|bytes| f32::from_le_bytes(*bytes));
        let embedding = Embedding::new(components.collect())
            .map_err(|_| unread("journal.spans.vector", &self.vector))?;

        let start = usize::try_from(self.start)
            .map_err(|_| unread("journal.spans.start", &self.start.to_be_bytes()))?;
        let words = SpanRow::words("journal.spans.words", self.words)?;

        Ok(StoredPassage::new(
            PassageId::new(self.id),
            Passage::new(start, words),
            embedding,
            EmbedVersion::new(&self.embed),
        ))
    }
}

impl FromRow<'_, PgRow> for SpanRow {
    fn from_row(row: &PgRow) -> Result<SpanRow, sqlx::Error> {
        Ok(SpanRow {
            id: row.try_get("id")?,
            day: row.try_get("day")?,
            start: row.try_get("start")?,
            words: row.try_get("words")?,
            vector: row.try_get("vector")?,
            embed: row.try_get("embed")?,
        })
    }
}
