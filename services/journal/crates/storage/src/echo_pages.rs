use binding::binding::JournalBinding;
use echoes::batch::PageLocks;
use echoes::echo_page::{
    BodyHash, CutFrom, Derivation, DueCause, EchoPage, PageContent, Settlement,
};
use echoes::errors::{BatchError, OptimisticLockingError};
use echoes::ids::{AccountId, Version};
use echoes::owed_work::Backlog;
use echoes::ports::EchoPageRepository;
use echoes::versions::{EmbedVersion, JudgeVersion, PipelineVersions, SegmentVersion};
use echoes::work::{RecentJudgements, UnansweredCalls, Work};
use product_journal::clock::EpochMillis;
use product_journal::day::Day;
use product_journal::document::Source;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

use crate::echo_tables::PgEchoTables;

// `journal.echo_pages`, keyed by the account and the day.

impl<H: PgHandle> EchoPageRepository<H> for PgEchoTables {
    type Fault = StoreFault;

    async fn find_page(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
    ) -> Result<Option<EchoPage>, StoreFault> {
        let found = self.find_pages(handle, account, &[day]).await?;

        Ok(found.into_iter().next())
    }

    async fn find_owed(
        &self,
        handle: &mut H,
        account: &AccountId,
        served: &PipelineVersions,
        now: EpochMillis,
    ) -> Result<Vec<EchoPage>, StoreFault> {
        let found: Vec<EchoPageRow> = sqlx::query_as(
            "with ready as (
               select page.*,
                 $2 < saved_at + $3 as is_saved_lately,
                 $2 < saved_at + case when unanswered > 0 then 2 else 1 end * $3 as is_fresh,
                 coalesce(cut_body_hash = body_hash and cut_segment = $4, false) as is_segmented,
                 coalesce(cut_body_hash = body_hash and cut_segment = $4 and cut_embed = $5, false) as is_cut
               from journal.echo_pages page
               where account = $1 and state = 'due' and ready_at <= $2
             ), newest as (
               select distinct on (cause, is_saved_lately, is_fresh, is_segmented, is_cut) day from ready
               order by cause, is_saved_lately, is_fresh, is_segmented, is_cut, day desc
             )
             select * from journal.echo_pages
             where account = $1 and ready_at is not null and (state = 'claimed' or day in (select day from newest))",
        )
        .bind(account.as_str())
        .bind(now.millis().cast_signed())
        .bind(EpochMillis::DAY_MILLIS.cast_signed())
        .bind(served.segment().as_str())
        .bind(served.embed().as_str())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let pages = found.into_iter().map(EchoPageRow::page);
        Ok(pages.collect::<Result<_, UnreadColumn>>()?)
    }

    async fn find_pages(
        &self,
        handle: &mut H,
        account: &AccountId,
        days: &[Day],
    ) -> Result<Vec<EchoPage>, StoreFault> {
        let days: Vec<String> = days.iter().map(|day| day.text()).collect();

        let found: Vec<EchoPageRow> = sqlx::query_as(
            "select * from journal.echo_pages where account = $1 and day = any($2::text[])
             order by day",
        )
        .bind(account.as_str())
        .bind(days)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let pages = found.into_iter().map(EchoPageRow::page);
        Ok(pages.collect::<Result<_, UnreadColumn>>()?)
    }

    async fn count_written(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<usize, StoreFault> {
        let written: i64 = sqlx::query_scalar(
            "select count(*) from journal.echo_pages where account = $1 and has_writing",
        )
        .bind(account.as_str())
        .fetch_one(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(written as usize)
    }

    async fn find_backlogs(
        &self,
        handle: &mut H,
        now: EpochMillis,
    ) -> Result<Vec<Backlog>, StoreFault> {
        let found: Vec<(String, i64, Option<i64>, Option<i64>)> = sqlx::query_as(
            "select account, count(*) filter (where ready_at <= $1), min(ready_at) filter (where ready_at <= $1),
               min(unanswered_since)
             from journal.echo_pages
             where ready_at is not null and (ready_at <= $1 or unanswered_since is not null)
             group by account order by account",
        )
        .bind(now.millis().cast_signed())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let time = |millis: &i64| EpochMillis::new(millis.cast_unsigned());
        let backlogs = found.iter().map(|(account, ready_count, ready_since, unanswered_since)| {
            Backlog::new(
                AccountId::new(account),
                *ready_count as usize,
                ready_since.as_ref().map(time),
                unanswered_since.as_ref().map(time),
            )
        });
        Ok(backlogs.collect())
    }

    async fn find_claimed(&self, handle: &mut H) -> Result<Vec<EchoPage>, StoreFault> {
        let found: Vec<EchoPageRow> = sqlx::query_as(
            "select * from journal.echo_pages where state = 'claimed' order by account, day",
        )
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let pages = found.into_iter().map(EchoPageRow::page);
        Ok(pages.collect::<Result<_, UnreadColumn>>()?)
    }

    async fn find_outdated_accounts(
        &self,
        handle: &mut H,
        served: &PipelineVersions,
        saved_since: EpochMillis,
        limit: usize,
    ) -> Result<Vec<AccountId>, StoreFault> {
        let found: Vec<String> = sqlx::query_scalar(
            "select distinct account from journal.echo_pages outdated
             where has_writing and state in ('derived', 'declined', 'resting')
               and (derived_segment, derived_embed, derived_judge) is distinct from ($1, $2, $3)
               and exists (
                 select from journal.echo_pages saved
                 where saved.account = outdated.account and saved.saved_at >= $4)
             order by account limit $5",
        )
        .bind(served.segment().as_str())
        .bind(served.embed().as_str())
        .bind(served.judge().as_str())
        .bind(saved_since.millis().cast_signed())
        .bind(limit as i64)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(found.iter().map(|account| AccountId::new(account)).collect())
    }
}

impl PgEchoTables {
    pub async fn find_pages_for_update<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
        locks: &PageLocks,
    ) -> Result<Vec<EchoPage>, StoreFault> {
        let days: Vec<String> = locks.days().iter().map(|day| day.text()).collect();

        let found: Vec<EchoPageRow> = sqlx::query_as(
            "select * from journal.echo_pages where account = $1 and (day = any($2::text[]) or day >= $3)
             order by day for update",
        )
        .bind(account.as_str())
        .bind(days)
        .bind(locks.all_from().map(Day::text))
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let pages = found.into_iter().map(EchoPageRow::page);
        Ok(pages.collect::<Result<_, UnreadColumn>>()?)
    }

    // At a new version, or refused where the row is no more the one that was loaded: moved, erased, or made since.
    pub async fn save_page<H: PgHandle>(
        &self,
        handle: &mut H,
        page: &EchoPage,
    ) -> Result<(), BatchError<StoreFault>> {
        let row = EchoPageRow::new(page);

        let saved = sqlx::query(
            "insert into journal.echo_pages (
               account, day, has_writing, source, body_hash, saved_at, cut_body_hash, cut_segment, cut_embed,
               state, ready_at, cause, opened_bytes, work, derived_segment, derived_embed, derived_judge,
               judged_at, attempts, unanswered, unanswered_since, version)
             select $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, 1
             where $22 = 0 or exists (select from journal.echo_pages where account = $1 and day = $2)
             on conflict (account, day) do update set
               has_writing = excluded.has_writing, source = excluded.source, body_hash = excluded.body_hash,
               saved_at = excluded.saved_at, cut_body_hash = excluded.cut_body_hash,
               cut_segment = excluded.cut_segment, cut_embed = excluded.cut_embed, state = excluded.state,
               ready_at = excluded.ready_at, cause = excluded.cause, opened_bytes = excluded.opened_bytes,
               work = excluded.work, derived_segment = excluded.derived_segment,
               derived_embed = excluded.derived_embed, derived_judge = excluded.derived_judge,
               judged_at = excluded.judged_at, attempts = excluded.attempts, unanswered = excluded.unanswered,
               unanswered_since = excluded.unanswered_since, version = echo_pages.version + 1
             where echo_pages.version = $22",
        )
        .bind(row.account)
        .bind(row.day)
        .bind(row.has_writing)
        .bind(row.source)
        .bind(row.body_hash)
        .bind(row.saved_at)
        .bind(row.cut_body_hash)
        .bind(row.cut_segment)
        .bind(row.cut_embed)
        .bind(row.owed.state)
        .bind(row.owed.ready_at)
        .bind(row.owed.cause)
        .bind(row.owed.opened_bytes)
        .bind(row.owed.work)
        .bind(row.derived_segment)
        .bind(row.derived_embed)
        .bind(row.derived_judge)
        .bind(row.judged_at)
        .bind(row.attempts)
        .bind(row.unanswered)
        .bind(row.unanswered_since)
        .bind(row.version)
        .execute(handle.connection())
        .await
        .map_err(|error| BatchError::Fault(store_fault(error)))?;

        if saved.rows_affected() == 0 {
            return Err(BatchError::Conflict(OptimisticLockingError::Page {
                account: page.account().clone(),
                day: page.day(),
                loaded: page.version(),
            }));
        }
        Ok(())
    }

    // Each page's passages go with its row, and with either page the dismissals of its echoes.
    pub async fn erase_pages<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<(), StoreFault> {
        sqlx::query("delete from journal.echo_pages where account = $1")
            .bind(account.as_str())
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

// An echo page in its columns.
pub struct EchoPageRow {
    account: String,
    day: String,
    has_writing: bool,
    source: String,
    body_hash: Vec<u8>,
    saved_at: i64,
    cut_body_hash: Option<Vec<u8>>,
    cut_segment: Option<String>,
    cut_embed: Option<String>,
    owed: OwedColumns,
    derived_segment: Option<String>,
    derived_embed: Option<String>,
    derived_judge: Option<String>,
    judged_at: Vec<i64>,
    attempts: i32,
    unanswered: i32,
    unanswered_since: Option<i64>,
    version: i64,
}

impl EchoPageRow {
    pub fn new(page: &EchoPage) -> EchoPageRow {
        let content = page.content();
        let source = match content.source() {
            Source::Typed => "typed",
            Source::Spoken => "spoken",
        };
        let judged_at = page.judged().times().iter().map(|time| time.millis().cast_signed());

        EchoPageRow {
            account: page.account().as_str().to_owned(),
            day: page.day().text(),
            has_writing: content.has_writing(),
            source: source.to_owned(),
            body_hash: content.body().bytes().to_vec(),
            saved_at: content.saved_at().millis().cast_signed(),
            cut_body_hash: page.cut().map(|cut| cut.body().bytes().to_vec()),
            cut_segment: page.cut().map(|cut| cut.segment().as_str().to_owned()),
            cut_embed: page.cut().map(|cut| cut.embed().as_str().to_owned()),
            owed: OwedColumns::new(page.derivation()),
            derived_segment: page.derived().map(|versions| versions.segment().as_str().to_owned()),
            derived_embed: page.derived().map(|versions| versions.embed().as_str().to_owned()),
            derived_judge: page.derived().map(|versions| versions.judge().as_str().to_owned()),
            judged_at: judged_at.collect(),
            attempts: page.attempts().cast_signed(),
            unanswered: page.unanswered().count().cast_signed(),
            unanswered_since: page.unanswered().since().map(|since| since.millis().cast_signed()),
            version: page.version().value().cast_signed(),
        }
    }

    pub fn page(self) -> Result<EchoPage, UnreadColumn> {
        let unread =
            |column, value: &str| UnreadColumn::quoted(JournalBinding::PRODUCT, column, value);
        let hash = |column, bytes: &[u8]| {
            let hash = bytes.try_into().map(BodyHash::held);
            hash.map_err(|_| UnreadColumn::new(JournalBinding::PRODUCT, column, bytes))
        };

        let day = Day::new(&self.day).map_err(|_| unread("journal.echo_pages.day", &self.day))?;
        let source = match self.source.as_str() {
            "typed" => Source::Typed,
            "spoken" => Source::Spoken,
            other => return Err(unread("journal.echo_pages.source", other)),
        };
        let content = PageContent::held(
            self.has_writing,
            source,
            hash("journal.echo_pages.body_hash", &self.body_hash)?,
            EpochMillis::new(self.saved_at.cast_unsigned()),
        );

        // The table holds each of these two whole or not at all.
        let cut = match (&self.cut_body_hash, &self.cut_segment, &self.cut_embed) {
            (Some(body), Some(segment), Some(embed)) => Some(CutFrom::new(
                hash("journal.echo_pages.cut_body_hash", body)?,
                SegmentVersion::new(segment),
                EmbedVersion::new(embed),
            )),
            _ => None,
        };
        let derived = match (
            &self.derived_segment,
            &self.derived_embed,
            &self.derived_judge,
        ) {
            (Some(segment), Some(embed), Some(judge)) => Some(PipelineVersions::new(
                SegmentVersion::new(segment),
                EmbedVersion::new(embed),
                JudgeVersion::new(judge),
            )),
            _ => None,
        };

        let Some(derivation) = self.owed.derivation() else {
            return Err(unread(
                "journal.echo_pages.state",
                &format!("{:?}", self.owed),
            ));
        };
        let time = |millis: i64| EpochMillis::new(millis.cast_unsigned());
        let judged_at = self.judged_at.iter().copied().map(time);
        let unanswered = UnansweredCalls::new(
            self.unanswered.cast_unsigned(),
            self.unanswered_since.map(time),
        );

        let page = EchoPage::held(
            AccountId::new(&self.account),
            day,
            content,
            derivation,
            Version::new(self.version.cast_unsigned()),
        );
        Ok(page.with_record(
            cut,
            derived,
            RecentJudgements::new(judged_at.collect()),
            self.attempts.cast_unsigned(),
            unanswered,
        ))
    }
}

impl FromRow<'_, PgRow> for EchoPageRow {
    fn from_row(row: &PgRow) -> Result<EchoPageRow, sqlx::Error> {
        Ok(EchoPageRow {
            account: row.try_get("account")?,
            day: row.try_get("day")?,
            has_writing: row.try_get("has_writing")?,
            source: row.try_get("source")?,
            body_hash: row.try_get("body_hash")?,
            saved_at: row.try_get("saved_at")?,
            cut_body_hash: row.try_get("cut_body_hash")?,
            cut_segment: row.try_get("cut_segment")?,
            cut_embed: row.try_get("cut_embed")?,
            owed: OwedColumns {
                state: row.try_get("state")?,
                ready_at: row.try_get("ready_at")?,
                cause: row.try_get("cause")?,
                opened_bytes: row.try_get("opened_bytes")?,
                work: row.try_get("work")?,
            },
            derived_segment: row.try_get("derived_segment")?,
            derived_embed: row.try_get("derived_embed")?,
            derived_judge: row.try_get("derived_judge")?,
            judged_at: row.try_get("judged_at")?,
            attempts: row.try_get("attempts")?,
            unanswered: row.try_get("unanswered")?,
            unanswered_since: row.try_get("unanswered_since")?,
            version: row.try_get("version")?,
        })
    }
}

// What is owed for a page, in its columns.
#[derive(Debug)]
pub struct OwedColumns {
    state: String,
    ready_at: Option<i64>,
    cause: Option<String>,
    opened_bytes: Option<i64>,
    work: Option<String>,
}

impl OwedColumns {
    pub fn new(derivation: Derivation) -> OwedColumns {
        let (state, ready_at, cause, work) = match derivation {
            Derivation::Due { ready_at, cause } => ("due", Some(ready_at), Some(cause), None),
            Derivation::Claimed { until, cause, work } => {
                ("claimed", Some(until), Some(cause), Some(work))
            }
            Derivation::Settled(Settlement::Derived) => ("derived", None, None, None),
            Derivation::Settled(Settlement::Declined) => ("declined", None, None, None),
            Derivation::Resting => ("resting", None, None, None),
        };
        let opened_bytes = match cause {
            Some(DueCause::Saved { opened_bytes }) => Some(opened_bytes as i64),
            Some(DueCause::MatchChanged | DueCause::HistoryChanged | DueCause::VersionMoved)
            | None => None,
        };

        OwedColumns {
            state: state.to_owned(),
            ready_at: ready_at.map(|at| at.millis().cast_signed()),
            cause: cause.map(|cause| cause.name().to_owned()),
            opened_bytes,
            work: work.map(|work| work.name().to_owned()),
        }
    }

    // None where the columns together say nothing that `new` writes.
    pub fn derivation(&self) -> Option<Derivation> {
        let cause = match (self.cause.as_deref(), self.opened_bytes) {
            (Some("saved"), Some(bytes)) => Some(DueCause::Saved {
                opened_bytes: usize::try_from(bytes).ok()?,
            }),
            (Some("match_changed"), None) => Some(DueCause::MatchChanged),
            (Some("history_changed"), None) => Some(DueCause::HistoryChanged),
            (Some("version_moved"), None) => Some(DueCause::VersionMoved),
            (None, None) => None,
            _ => return None,
        };
        let work = match self.work.as_deref() {
            Some("derive") => Some(Work::Derive),
            Some("cut_alone") => Some(Work::CutAlone),
            Some("place_alone") => Some(Work::PlaceAlone),
            None => None,
            _ => return None,
        };
        let ready_at = self.ready_at.map(|at| EpochMillis::new(at.cast_unsigned()));

        match (self.state.as_str(), ready_at, cause, work) {
            ("due", Some(ready_at), Some(cause), None) => Some(Derivation::Due { ready_at, cause }),
            ("claimed", Some(until), Some(cause), Some(work)) => {
                Some(Derivation::Claimed { until, cause, work })
            }
            ("derived", None, None, None) => Some(Derivation::Settled(Settlement::Derived)),
            ("declined", None, None, None) => Some(Derivation::Settled(Settlement::Declined)),
            ("resting", None, None, None) => Some(Derivation::Resting),
            _ => None,
        }
    }
}
