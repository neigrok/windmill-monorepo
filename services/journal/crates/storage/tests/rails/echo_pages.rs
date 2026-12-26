use std::slice;

use echoes::batch::{EchoBatch, Sweep};
use echoes::derivation::DueAccount;
use echoes::echo_account::{EchoAccount, EchoesAnswer};
use echoes::echo_page::{
    BodyHash, CutFrom, Derivation, DueCause, EchoPage, PageContent, Settlement,
};
use echoes::errors::{BatchError, OptimisticLockingError};
use echoes::ids::{AccountId, Version};
use echoes::ports::{BatchWriter, EchoPageRepository};
use echoes::versions::{EmbedVersion, JudgeVersion, PipelineVersions, SegmentVersion};
use echoes::work::{RecentJudgements, UnansweredCalls, Work};
use product_journal::clock::EpochMillis;
use product_journal::day::Day;
use product_journal::document::{Document, Source};
use sqlx::{AssertSqlSafe, PgConnection};
use storage::echo_tables::PgEchoTables;
use sync_server::errors::StoreFault;

use crate::postgres::{find_all, with_postgres};
use crate::section::JournalSection;

fn hours(count: u64) -> EpochMillis {
    EpochMillis::new(1_790_000_000_000 + count * 3_600_000)
}

fn versions(name: &str) -> PipelineVersions {
    PipelineVersions::new(
        SegmentVersion::new(name),
        EmbedVersion::new("embed"),
        JudgeVersion::new("judge"),
    )
}

// An account's pages, a day each: whatever is owed, with writing or without. Every third was cut from an older body, every fifth ended under older versions.
fn every_page(account: &str) -> Vec<EchoPage> {
    let due = |cause| Derivation::Due {
        ready_at: hours(40),
        cause,
    };
    let claimed = |cause, work| Derivation::Claimed {
        until: hours(1),
        cause,
        work,
    };
    let derivations = [
        due(DueCause::Saved { opened_bytes: 400 }),
        due(DueCause::MatchChanged),
        due(DueCause::HistoryChanged),
        due(DueCause::VersionMoved),
        claimed(DueCause::Saved { opened_bytes: 0 }, Work::Derive),
        claimed(DueCause::HistoryChanged, Work::CutAlone),
        claimed(DueCause::VersionMoved, Work::PlaceAlone),
        Derivation::Settled(Settlement::Derived),
        Derivation::Settled(Settlement::Declined),
        Derivation::Resting,
    ];
    let judgements = [
        vec![],
        vec![hours(0)],
        vec![hours(0), hours(1), hours(2), hours(3)],
        vec![hours(19), hours(20), hours(21), hours(22)],
    ];

    let mut pages = Vec::new();
    for derivation in derivations {
        for judged in &judgements {
            for (has_writing, unanswered) in [(true, 0), (true, 2), (false, 0)] {
                let number = pages.len();
                let day = format!("2026-{:02}-{:02}", 1 + number / 28, 1 + number % 28);
                let source = if number % 2 == 0 {
                    Source::Spoken
                } else {
                    Source::Typed
                };
                let saved_at = hours(number as u64);
                let body = BodyHash::new(&day);
                let cut_body = if number.is_multiple_of(3) {
                    BodyHash::new("Big task")
                } else {
                    body
                };
                let ended_under = versions(if number.is_multiple_of(5) {
                    "old"
                } else {
                    "segment"
                });

                let page = EchoPage::held(
                    AccountId::new(account),
                    Day::new(&day).unwrap(),
                    PageContent::held(has_writing, source, body, saved_at),
                    derivation,
                    Version::UNSTORED,
                );
                // A page that nothing is owed for waits for no answer.
                let since = page.ready_at().filter(|_| unanswered > 0).map(|_| hours(30));
                pages.push(page.with_record(
                    has_writing.then(|| {
                        let cut = ended_under.clone();
                        CutFrom::new(cut_body, cut.segment().clone(), cut.embed().clone())
                    }),
                    has_writing.then_some(ended_under),
                    RecentJudgements::new(judged.clone()),
                    number as u32,
                    UnansweredCalls::new(unanswered, since),
                ));
            }
        }
    }
    pages
}

fn at_version(pages: &[EchoPage], version: u64) -> Vec<EchoPage> {
    pages.iter().map(|page| JournalSection::at_version(page, Version::new(version))).collect()
}

async fn save(
    connection: &mut PgConnection,
    pages: &[EchoPage],
) -> Result<(), BatchError<StoreFault>> {
    let mut batch = EchoBatch::new();
    pages.iter().for_each(|page| batch.save_page(page.clone()));

    PgEchoTables::new().write(connection, &batch).await
}

#[tokio::test]
async fn a_page_is_read_back_as_it_was_last_saved_and_no_other_account_s_moves() {
    with_postgres("echo_pages", async |_, pool| {
        let mut connection = pool.acquire().await.unwrap();
        let of_jane = every_page("Jane Doe");
        let first = every_page("John Doe");
        save(&mut connection, &[&of_jane[..], &first[..]].concat()).await.unwrap();

        // Each day then holds what another one did, which differs from it in every column.
        let second: Vec<EchoPage> = first
            .iter()
            .zip(first.iter().cycle().skip(64))
            .map(|(page, other)| {
                let held = EchoPage::held(
                    page.account().clone(),
                    page.day(),
                    *other.content(),
                    other.derivation(),
                    Version::new(1),
                );
                held.with_record(
                    other.cut().cloned(),
                    other.derived().cloned(),
                    other.judged().clone(),
                    other.attempts(),
                    other.unanswered(),
                )
            })
            .collect();
        let read_first = find_all(&mut connection).await.unwrap();
        save(&mut connection, &second).await.unwrap();
        let read_second = find_all(&mut connection).await.unwrap();

        assert_eq!(first.len(), 120);
        let [jane_at_one, john_at_one, john_at_two] =
            [(&of_jane, 1), (&first, 1), (&second, 2)].map(|(pages, at)| at_version(pages, at));
        assert_eq!(read_first, [&jane_at_one[..], &john_at_one[..]].concat());
        assert_eq!(read_second, [&jane_at_one[..], &john_at_two[..]].concat());
    })
    .await;
}

#[tokio::test]
async fn a_sweep_changes_every_page_of_its_account_that_the_domain_does_and_clears_what_it_uncuts()
{
    with_postgres("sweeps", async |_, pool| {
        let mut connection = pool.acquire().await.unwrap();
        let held = [every_page("Jane Doe"), every_page("John Doe")].concat();
        save(&mut connection, &held).await.unwrap();
        sqlx::query(
            "insert into journal.spans (account, day, start, words, vector, embed)
             select account, day, 0, 'words', '', 'embed' from journal.echo_pages
             where cut_body_hash is not null",
        )
        .execute(&mut *connection)
        .await
        .unwrap();
        connection.close().await.unwrap();

        let later = Sweep::Later {
            day: Day::new("2026-01-10").unwrap(),
            now: hours(24),
        };
        let outdated = Sweep::Outdated {
            served: versions("segment"),
            now: hours(24),
        };
        for (sweep, expected_count) in [(later, 16), (outdated, 5), (Sweep::EchoesOff, 40)] {
            let mut transaction = pool.begin().await.unwrap();
            let mut batch = EchoBatch::new();
            batch.sweep(&AccountId::new("John Doe"), sweep.clone());
            PgEchoTables::new().write(&mut *transaction, &batch).await.unwrap();

            let left = find_all(&mut transaction).await.unwrap();
            let days_with_passages: Vec<(String, String)> =
                sqlx::query_as("select account, day from journal.spans order by account, day")
                    .fetch_all(&mut *transaction)
                    .await
                    .unwrap();
            transaction.rollback().await.unwrap();

            let mut count = 0;
            let expected: Vec<EchoPage> = at_version(&held, 1)
                .into_iter()
                .map(|page| {
                    let is_john_s = page.account().as_str() == "John Doe";
                    let swept = is_john_s.then(|| sweep.apply(page.clone())).flatten();
                    let Some(swept) = swept else {
                        return page;
                    };
                    count += 1;
                    JournalSection::at_version(&swept, Version::new(2))
                })
                .collect();
            assert_eq!(left, expected);
            assert_eq!(count, expected_count, "{sweep:?}");

            let cut = left.iter().filter(|page| page.cut().is_some());
            let cut = cut.map(|page| (page.account().as_str().to_owned(), page.day().text()));
            assert_eq!(days_with_passages, cut.collect::<Vec<_>>());
        }
    })
    .await;
}

#[tokio::test]
async fn a_write_decided_on_a_row_that_has_moved_since_is_refused_and_the_row_stands() {
    with_postgres("late_writes", async |_, pool| {
        let mut connection = pool.acquire().await.unwrap();
        let tables = PgEchoTables::new();
        let john = AccountId::new("John Doe");
        let day = Day::new("2026-10-01").unwrap();
        let said = |words: &str| Document::new(words.to_owned(), Source::Typed);
        let refused = |loaded| {
            Err(BatchError::Conflict(OptimisticLockingError::Page {
                account: john.clone(),
                day,
                loaded: Version::new(loaded),
            }))
        };

        let first = EchoPage::first(john.clone(), day, &said("Big task"), hours(0));
        save(&mut connection, slice::from_ref(&first)).await.unwrap();
        let loaded = tables.find_page(&mut *connection, &john, day).await.unwrap().unwrap();
        let deleted = loaded.clone().save(&said(""), hours(1)).unwrap();
        save(&mut connection, slice::from_ref(&deleted)).await.unwrap();

        // A worker that loaded the page before it was deleted, and a save that did not see there was one.
        let claimed = loaded.claim(Work::Derive, hours(2)).unwrap();
        assert_eq!(
            save(&mut connection, slice::from_ref(&claimed)).await,
            refused(1)
        );
        assert_eq!(save(&mut connection, &[first]).await, refused(0));
        let left = find_all(&mut connection).await.unwrap();
        assert_eq!(left, at_version(&[deleted], 2));

        tables.erase(&mut *connection, &john).await.unwrap();
        assert_eq!(save(&mut connection, &[claimed]).await, refused(1));
        assert_eq!(find_all(&mut connection).await.unwrap(), []);
    })
    .await;
}

// Of a row like these no page could be read, and its next save would be refused for good.
#[tokio::test]
async fn the_schema_refuses_a_page_whose_columns_together_say_nothing() {
    with_postgres("schema_checks", async |_, pool| {
        let mut connection = pool.acquire().await.unwrap();
        let day = Day::new("2026-10-01").unwrap();
        let document = Document::new("Big task".to_owned(), Source::Typed);
        let page = EchoPage::first(AccountId::new("John Doe"), day, &document, hours(0));
        save(&mut connection, &[page]).await.unwrap();

        for unsaid in [
            "state = 'claimed'",
            "work = 'derive'",
            "cause = null",
            "ready_at = null",
            "opened_bytes = null",
            "cause = 'match_changed'",
            "state = 'derived'",
            "state = 'resting', ready_at = null, cause = null",
            "body_hash = 'short'",
            "cut_body_hash = 'short', cut_segment = 'segment', cut_embed = 'embed'",
            "cut_segment = 'segment'",
            "derived_judge = 'judge'",
            "judged_at = array[1, null]::bigint[]",
        ] {
            let set = format!("update journal.echo_pages set {unsaid}");
            let written = sqlx::query(AssertSqlSafe(set)).execute(&mut *connection).await;
            let code =
                written.unwrap_err().into_database_error().unwrap().code().unwrap().into_owned();
            assert_eq!(code, "23514", "{unsaid}");
        }
    })
    .await;
}

#[tokio::test]
async fn what_is_read_of_an_account_s_owed_pages_leads_the_domain_to_the_claim_all_of_them_do() {
    with_postgres("owed_pages", async |_, pool| {
        let mut connection = pool.acquire().await.unwrap();
        let tables = PgEchoTables::new();
        let john = AccountId::new("John Doe");
        let held = [every_page("Jane Doe"), every_page("John Doe")].concat();
        save(&mut connection, &held).await.unwrap();
        let served = versions("segment");

        let mut claimed = Vec::new();
        for now in [hours(0), hours(30), hours(41), hours(100)] {
            let owed = tables.find_owed(&mut *connection, &john, &served, now).await.unwrap();

            let kind = |page: &EchoPage| {
                (
                    format!("{:?}", page.cause()),
                    page.is_saved_lately(now),
                    page.is_fresh(now),
                    page.is_segmented(served.segment()),
                    page.is_cut(&served),
                )
            };
            let mut few: Vec<Day> = Vec::new();
            let mut kinds = Vec::new();
            for page in at_version(&every_page("John Doe"), 1).iter().rev() {
                let is_claimed = page.claimed_until().is_some();
                let is_newest = page.is_ready(now) && !kinds.contains(&kind(page));
                if is_newest && !is_claimed {
                    kinds.push(kind(page));
                }
                if is_claimed || is_newest {
                    few.push(page.day());
                }
            }
            few.reverse();
            let mut read: Vec<Day> = owed.iter().map(EchoPage::day).collect();
            read.sort();
            assert_eq!(read, few, "{now:?}");

            let answer = EchoesAnswer::new(true, hours(0));
            let account = EchoAccount::first(john.clone()).hear(answer).unwrap();
            let claim = |pages| {
                let due = DueAccount::new(account.clone(), pages);
                DueAccount::claim_first(vec![due], &served, now)
            };
            let first = claim(owed);
            assert_eq!(first, claim(at_version(&every_page("John Doe"), 1)));
            claimed.push(first.map(|claim| (claim.page().day().text(), claim.work())));
        }

        // One is at work at first. Then the newest page saved that has room for a judgement goes, and last the only one still fresh.
        let derive = |day: &str| Some((day.to_owned(), Work::Derive));
        assert_eq!(
            claimed,
            [
                None,
                derive("2026-03-01"),
                derive("2026-03-01"),
                derive("2026-03-03")
            ]
        );
    })
    .await;
}
