use binding::binding::JournalBinding;
use binding::echo_tables::EchoPageTable;
use echoes::echo_page::{
    BodyHash, CutFrom, Derivation, DueCause, EchoPage, PageContent, Settlement,
};
use echoes::ids::{AccountId, Version};
use echoes::versions::{EmbedVersion, JudgeVersion, PipelineVersions, SegmentVersion};
use echoes::work::{RecentJudgements, Work};
use pages::clock::EpochMillis;
use pages::day::Day;
use pages::document::Source;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `journal.echo_pages`, keyed by the account and the day.
#[derive(Default)]
pub struct PgEchoPages;

impl PgEchoPages {
    pub fn new() -> PgEchoPages {
        PgEchoPages
    }
}

impl<H: PgHandle> EchoPageTable<H> for PgEchoPages {
    async fn lock(
        &self,
        handle: &mut H,
        account: &AccountId,
        days: &[Day],
    ) -> Result<Vec<EchoPage>, StoreFault> {
        if days.is_empty() {
            return Ok(Vec::new());
        }

        let days: Vec<String> = days.iter().map(|day| day.text()).collect();

        let found: Vec<EchoPageRow> = sqlx::query_as(
            "select * from journal.echo_pages where account = $1 and day = any($2::text[])
             order by day for update",
        )
        .bind(account.as_str())
        .bind(days)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let pages = found.into_iter().map(EchoPageRow::page);
        Ok(pages.collect::<Result<_, UnreadColumn>>()?)
    }

    async fn save(&self, handle: &mut H, pages: &[EchoPage]) -> Result<(), StoreFault> {
        if pages.is_empty() {
            return Ok(());
        }

        let rows: Vec<EchoPageRow> = pages.iter().map(EchoPageRow::new).collect();
        let judged_at: Vec<String> = rows
            .iter()
            .map(|row| {
                let times: Vec<String> = row.judged_at.iter().map(i64::to_string).collect();
                format!("{{{}}}", times.join(","))
            })
            .collect();

        sqlx::query(
            "insert into journal.echo_pages (
               account, day, has_writing, source, body_hash, saved_at, cut_body_hash, cut_segment, cut_embed,
               state, ready_at, cause, opened_bytes, work, derived_segment, derived_embed, derived_judge,
               judged_at, attempts, unanswered, version)
             select
               account, day, has_writing, source, body_hash, saved_at, cut_body_hash, cut_segment, cut_embed,
               state, ready_at, cause, opened_bytes, work, derived_segment, derived_embed, derived_judge,
               judged_at::bigint[], attempts, unanswered, 1
             from unnest(
               $1::text[], $2::text[], $3::boolean[], $4::text[], $5::bytea[], $6::bigint[], $7::bytea[], $8::text[],
               $9::text[], $10::text[], $11::bigint[], $12::text[], $13::bigint[], $14::text[], $15::text[],
               $16::text[], $17::text[], $18::text[], $19::integer[], $20::integer[]
             ) as saved (
               account, day, has_writing, source, body_hash, saved_at, cut_body_hash, cut_segment, cut_embed,
               state, ready_at, cause, opened_bytes, work, derived_segment, derived_embed, derived_judge,
               judged_at, attempts, unanswered)
             on conflict (account, day) do update set
               has_writing = excluded.has_writing, source = excluded.source, body_hash = excluded.body_hash,
               saved_at = excluded.saved_at, cut_body_hash = excluded.cut_body_hash,
               cut_segment = excluded.cut_segment, cut_embed = excluded.cut_embed, state = excluded.state,
               ready_at = excluded.ready_at, cause = excluded.cause, opened_bytes = excluded.opened_bytes,
               work = excluded.work, derived_segment = excluded.derived_segment,
               derived_embed = excluded.derived_embed, derived_judge = excluded.derived_judge,
               judged_at = excluded.judged_at, attempts = excluded.attempts, unanswered = excluded.unanswered,
               version = echo_pages.version + 1",
        )
        .bind(rows.iter().map(|row| row.account.as_str()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.day.as_str()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.has_writing).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.source.as_str()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.body_hash.as_slice()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.saved_at).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.cut_body_hash.as_deref()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.cut_segment.as_deref()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.cut_embed.as_deref()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.owed.state.as_str()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.owed.ready_at).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.owed.cause.as_deref()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.owed.opened_bytes).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.owed.work.as_deref()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.derived_segment.as_deref()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.derived_embed.as_deref()).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.derived_judge.as_deref()).collect::<Vec<_>>())
        .bind(judged_at)
        .bind(rows.iter().map(|row| row.attempts).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.unanswered).collect::<Vec<_>>())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    // What `EchoPage::history_changed` makes of each page, its row held first, in day order.
    async fn reopen_later(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
        now: EpochMillis,
    ) -> Result<(), StoreFault> {
        let quiet_at = now.plus_millis(EchoPage::HISTORY_QUIET_MILLIS);

        sqlx::query(
            "with later as materialized (
               select day from journal.echo_pages
               where account = $1 and day > $2 and has_writing
                 and (state = 'derived' or (state = 'due' and cause = 'history_changed'))
               order by day for update
             )
             update journal.echo_pages page
             set state = 'due', cause = 'history_changed', version = page.version + 1,
                 ready_at = greatest(
                   $3,
                   page.judged_at[cardinality(page.judged_at) - $4 + 1] + $5,
                   case when page.unanswered > 0 then page.ready_at end)
             from later where page.account = $1 and page.day = later.day",
        )
        .bind(account.as_str())
        .bind(day.text())
        .bind(quiet_at.millis().cast_signed())
        .bind(EchoPage::JUDGED_A_DAY as i32)
        .bind(EpochMillis::DAY_MILLIS.cast_signed())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    // Its passages go with a page, and their echoes with them.
    async fn erase(&self, handle: &mut H, account: &AccountId) -> Result<(), StoreFault> {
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
            unanswered: page.unanswered().cast_signed(),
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
        let judged_at = self.judged_at.iter().map(|time| EpochMillis::new(time.cast_unsigned()));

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
            self.unanswered.cast_unsigned(),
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
        let (cause, opened_bytes) = match cause {
            Some(DueCause::Saved { opened_bytes }) => (Some("saved"), Some(opened_bytes as i64)),
            Some(DueCause::MatchChanged) => (Some("match_changed"), None),
            Some(DueCause::HistoryChanged) => (Some("history_changed"), None),
            Some(DueCause::VersionMoved) => (Some("version_moved"), None),
            None => (None, None),
        };
        let work = work.map(|work| match work {
            Work::Derive => "derive",
            Work::CutAlone => "cut_alone",
            Work::PlaceAlone => "place_alone",
        });

        OwedColumns {
            state: state.to_owned(),
            ready_at: ready_at.map(|at| at.millis().cast_signed()),
            cause: cause.map(str::to_owned),
            opened_bytes,
            work: work.map(str::to_owned),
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
