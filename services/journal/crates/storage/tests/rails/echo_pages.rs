use binding::echo_tables::EchoPageTable;
use echoes::batch::Reopening;
use echoes::echo_page::{
    BodyHash, CutFrom, Derivation, DueCause, EchoPage, PageContent, Settlement,
};
use echoes::ids::{AccountId, Version};
use echoes::versions::{EmbedVersion, JudgeVersion, PipelineVersions, SegmentVersion};
use echoes::work::{RecentJudgements, Work};
use pages::clock::EpochMillis;
use pages::day::Day;
use pages::document::Source;
use storage::echo_pages::PgEchoPages;
use sync_server::ports::store::{Store, WriteTransaction};

use crate::postgres::{empty_store, find_all, with_postgres};

fn hours(count: u64) -> EpochMillis {
    EpochMillis::new(1_790_000_000_000 + count * 3_600_000)
}

// John's pages, a day each: whatever is owed for one, with writing or without, judged seldom or often, answered or not.
fn every_page() -> Vec<EchoPage> {
    let versions = PipelineVersions::new(
        SegmentVersion::new("segment"),
        EmbedVersion::new("embed"),
        JudgeVersion::new("judge"),
    );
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
                let body = BodyHash::new(&day);
                let source = if has_writing {
                    Source::Spoken
                } else {
                    Source::Typed
                };

                let page = EchoPage::held(
                    AccountId::new("John Doe"),
                    Day::new(&day).unwrap(),
                    PageContent::held(has_writing, source, body, hours(0)),
                    derivation,
                    Version::UNSTORED,
                );
                pages.push(page.with_record(
                    has_writing.then(|| {
                        let cut = versions.clone();
                        CutFrom::new(body, cut.segment().clone(), cut.embed().clone())
                    }),
                    has_writing.then(|| versions.clone()),
                    RecentJudgements::new(judged.clone()),
                    unanswered + 1,
                    unanswered,
                ));
            }
        }
    }
    pages
}

fn at_version(page: &EchoPage, version: u64) -> EchoPage {
    let held = EchoPage::held(
        page.account().clone(),
        page.day(),
        *page.content(),
        page.derivation(),
        Version::new(version),
    );
    held.with_record(
        page.cut().cloned(),
        page.derived().cloned(),
        page.judged().clone(),
        page.attempts(),
        page.unanswered(),
    )
}

#[tokio::test]
async fn a_page_is_read_back_as_it_was_saved_and_each_save_moves_its_version() {
    let read_back = with_postgres("echo_pages", async |stores| {
        let store = empty_store(stores).await;
        let mut write = store.maintain().await.unwrap();
        let storage = write.product_storage();
        let table = PgEchoPages::new();

        table.save(storage, &every_page()).await.unwrap();
        let first = find_all(storage.connection()).await.unwrap();

        table.save(storage, &every_page()).await.unwrap();
        let second = find_all(storage.connection()).await.unwrap();

        write.rollback().await.unwrap();
        [first, second]
    });

    let expected =
        [1, 2].map(|version| every_page().iter().map(|page| at_version(page, version)).collect());
    let expected: [Vec<EchoPage>; 2] = expected;
    assert_eq!(expected[0].len(), 120);
    assert_eq!(read_back.await, expected);
}

#[tokio::test]
async fn later_pages_are_reopened_in_one_statement_as_the_domain_reopens_each() {
    let day = Day::new("2026-01-10").unwrap();
    let now = hours(24);

    let reopened = with_postgres("reopened", async |stores| {
        let store = empty_store(stores).await;
        let mut write = store.maintain().await.unwrap();
        let storage = write.product_storage();
        let table = PgEchoPages::new();

        table.save(storage, &every_page()).await.unwrap();
        for account in ["Jane Doe", "John Doe"] {
            table.reopen_later(storage, &AccountId::new(account), day, now).await.unwrap();
        }
        let reopened = find_all(storage.connection()).await.unwrap();

        write.rollback().await.unwrap();
        reopened
    });

    let later = Reopening::Later { day, now };
    let mut count = 0;
    let expected: Vec<EchoPage> = every_page()
        .iter()
        .map(|page| match later.apply(at_version(page, 1)) {
            Some(page) => {
                count += 1;
                at_version(&page, 2)
            }
            None => at_version(page, 1),
        })
        .collect();
    assert_eq!(count, 16);
    assert_eq!(reopened.await, expected);
}
