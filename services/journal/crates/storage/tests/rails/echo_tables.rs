use std::collections::HashSet;

use echoes::batch::{EchoBatch, EchoesWrite};
use echoes::echo_account::{BacklogCuts, EchoAccount, EchoesAnswer};
use echoes::echo_page::{Derivation, DueCause, EchoPage};
use echoes::errors::{BatchError, OptimisticLockingError};
use echoes::ids::{AccountId, Version};
use echoes::owed_work::Backlog;
use echoes::passages::{Identity, IdentityHash, Passage};
use echoes::ports::{
    BatchWriter, DismissalRepository, EchoAccountRepository, EchoPageRepository, EchoRepository,
    PassageRepository,
};
use echoes::reconcile::{ReconciledPassages, StoredPassage};
use echoes::selection::Dismissal;
use echoes::signals::{EchoSignal, Reaction};
use echoes::standing::StandingEcho;
use echoes::versions::{CuratorVersion, EmbedVersion};
use echoes::work::{RecentJudgements, UnansweredCalls};
use product_journal::clock::EpochMillis;
use product_journal::day::{Day, Month};
use product_journal::document::{Document, Source};
use sqlx::{PgConnection, PgPool};
use storage::echo_tables::PgEchoTables;

use crate::postgres::with_postgres;
use crate::worker::Worker;

// An account held back until this time, whose page is ready at 9_000.
fn account(name: &str, held_until: u64, served_at: u64, version: u64) -> EchoAccount {
    EchoAccount::held(
        AccountId::new(name),
        Some(EchoesAnswer::new(true, EpochMillis::new(100))),
        EpochMillis::new(held_until),
        EpochMillis::new(served_at),
        RecentJudgements::new(vec![EpochMillis::new(200), EpochMillis::new(300)]),
        BacklogCuts::new(Month::new(4), 5),
        Version::new(version),
    )
    .with_paid_answer(EpochMillis::new(served_at + 10))
}

#[tokio::test]
async fn an_account_is_read_back_as_it_was_last_saved_and_waits_with_a_ready_page_alone() {
    with_postgres("echo_accounts", async |_, pool| {
        let mut connection = pool.acquire().await.unwrap();
        let tables = PgEchoTables::new();
        let page = |name: &str| {
            let day = Day::new("2026-10-01").unwrap();
            let document = Document::new("Big task".to_owned(), Source::Typed);
            let saved_at = EpochMillis::new(1_000);
            EchoPage::first(AccountId::new(name), day, &document, saved_at)
        };

        let mut batch = EchoBatch::new();
        batch.save_account(account("Jane", 9_000, 700, 0));
        batch.save_account(account("John", 0, 600, 0));
        batch.save_account(account("Mary", 0, 500, 0));
        batch.save_account(account("Max", 9_001, 400, 0));
        batch.save_account(account("Never saved a page", 0, 300, 0));
        batch.save_account(EchoAccount::first(AccountId::new("Never asked")));
        for name in ["Jane", "John", "Mary", "Max", "Never asked"] {
            batch.save_page(page(name));
        }
        tables.write(&mut *connection, &batch).await.unwrap();

        // John's second save differs in every column.
        let john = AccountId::new("John");
        let second = |version: u64| {
            EchoAccount::held(
                john.clone(),
                Some(EchoesAnswer::new(false, EpochMillis::new(101))),
                EpochMillis::new(1),
                EpochMillis::new(601),
                RecentJudgements::new(vec![]),
                BacklogCuts::new(Month::new(5), 6),
                Version::new(version),
            )
            .with_paid_answer(EpochMillis::new(602))
        };
        let mut batch = EchoBatch::new();
        batch.save_account(second(1));
        tables.write(&mut *connection, &batch).await.unwrap();
        let late = tables.write(&mut *connection, &batch).await;

        let moved = OptimisticLockingError::Account {
            account: john.clone(),
            loaded: Version::new(1),
        };
        assert_eq!(late, Err(BatchError::Conflict(moved)));
        let left = tables.find_account(&mut *connection, &john).await.unwrap();
        assert_eq!(left, Some(second(2)));
        let unasked = AccountId::new("Never asked");
        let left = tables.find_account(&mut *connection, &unasked).await.unwrap().unwrap();
        assert_eq!(left.answer(), None);

        let waiting = async |connection: &mut PgConnection, now, offset, limit| {
            let now = EpochMillis::new(now);
            let found = tables.find_waiting(connection, now, offset, limit).await.unwrap();
            let names = found.iter().map(|account| account.account().as_str().to_owned());
            names.collect::<Vec<String>>()
        };
        assert_eq!(waiting(&mut connection, 8_999, 0, 9).await, [""; 0]);
        assert_eq!(
            waiting(&mut connection, 9_000, 0, 9).await,
            ["Mary", "Jane"]
        );
        assert_eq!(waiting(&mut connection, 9_001, 0, 2).await, ["Max", "Mary"]);
        assert_eq!(waiting(&mut connection, 9_001, 2, 2).await, ["Jane"]);

        let paid_at = tables.find_paid_at(&mut *connection).await.unwrap();
        assert_eq!(paid_at, EpochMillis::new(710));

        let mut two_pages = EchoBatch::new();
        for (day, saved_at) in [("2026-10-02", 500), ("2026-10-03", 9_000)] {
            let document = Document::new("Small task".to_owned(), Source::Typed);
            let saved_at = EpochMillis::new(saved_at);
            let day = Day::new(day).unwrap();
            two_pages.save_page(EchoPage::first(john.clone(), day, &document, saved_at));
        }
        // Put off for want of an answer, and ready no more.
        let silent = EchoPage::held(
            john.clone(),
            Day::new("2026-10-04").unwrap(),
            *page("John").content(),
            Derivation::Due {
                ready_at: EpochMillis::new(9_001),
                cause: DueCause::MatchChanged,
            },
            Version::UNSTORED,
        );
        let unanswered = UnansweredCalls::new(3, Some(EpochMillis::new(4_000)));
        let judged = RecentJudgements::default();
        two_pages.save_page(silent.with_record(None, None, judged, 0, unanswered));
        tables.write(&mut *connection, &two_pages).await.unwrap();

        let backlogs = tables.find_backlogs(&mut *connection, EpochMillis::new(9_000)).await;
        let backlog = |name: &str, ready_count, ready_since, unanswered_since: Option<u64>| {
            Backlog::new(
                AccountId::new(name),
                ready_count,
                Some(EpochMillis::new(ready_since)),
                unanswered_since.map(EpochMillis::new),
            )
        };
        assert_eq!(
            backlogs.unwrap(),
            [
                backlog("Jane", 1, 9_000, None),
                backlog("John", 2, 8_500, Some(4_000)),
                backlog("Mary", 1, 9_000, None),
                backlog("Max", 1, 9_000, None),
                backlog("Never asked", 1, 9_000, None),
            ]
        );
    })
    .await;
}

// The page of an account cut into these passages, whichever embedder places them.
async fn cut(pool: &PgPool, name: &str, day: &str, embed: &str, passages: &[(usize, &str)]) {
    let mut connection = pool.acquire().await.unwrap();
    let account = AccountId::new(name);
    let day = Day::new(day).unwrap();
    let tables = PgEchoTables::new();

    let stored = tables.find_passages(&mut *connection, &account, day).await.unwrap();
    let fresh = passages.iter().map(|(start, text)| Passage::new(*start, text.to_string()));
    let embed = EmbedVersion::new(embed);
    let reconciled = ReconciledPassages::new(&stored, fresh.collect(), &embed);
    let vectors = reconciled.unplaced().into_iter().map(Worker::vector).collect();

    let mut batch = EchoBatch::new();
    batch.replace_passages(&account, day, reconciled.place(vectors).unwrap());
    tables.write(&mut *connection, &batch).await.unwrap();
}

#[tokio::test]
async fn a_page_s_passages_are_replaced_by_those_of_its_last_cut_and_a_text_that_stands_keeps_its_id()
 {
    with_postgres("passages", async |_, pool| {
        let mut connection = pool.acquire().await.unwrap();
        let tables = PgEchoTables::new();
        let john = AccountId::new("John");
        let days = ["2026-10-01", "2026-10-02"];
        let mut batch = EchoBatch::new();
        for name in ["Jane", "John"] {
            for day in days {
                let document = Document::new("Big task".to_owned(), Source::Typed);
                batch.save_page(EchoPage::first(
                    AccountId::new(name),
                    Day::new(day).unwrap(),
                    &document,
                    EpochMillis::new(0),
                ));
            }
        }
        tables.write(&mut *connection, &batch).await.unwrap();

        cut(pool, "Jane", days[0], "embed", &[(0, "big task")]).await;
        cut(pool, "John", days[0], "old", &[(0, "old task")]).await;
        cut(
            pool,
            "John",
            days[1],
            "embed",
            &[(0, "big task"), (9, "gone task")],
        )
        .await;
        let day = Day::new(days[1]).unwrap();
        let first = tables.find_passages(&mut *connection, &john, day).await.unwrap();
        let again = [(0, "new\u{0}task"), (12, "big task")];
        cut(pool, "John", days[1], "embed", &again).await;
        let second = tables.find_passages(&mut *connection, &john, day).await.unwrap();

        assert_eq!(second[1].id(), first[0].id());
        let expected = again.into_iter().zip(&second).map(|((start, text), stored)| {
            StoredPassage::new(
                stored.id(),
                Passage::new(start, text.to_owned()),
                Worker::vector(text),
                EmbedVersion::new("embed"),
            )
        });
        assert_eq!(second, expected.collect::<Vec<_>>());

        let newest = async |connection: &mut PgConnection, embed: &str, limit| {
            let embed = EmbedVersion::new(embed);
            let found = tables.find_newest(connection, &john, &embed, limit).await.unwrap();
            let told =
                found.iter().map(|passage| (passage.day().text(), passage.text().to_owned()));
            told.collect::<Vec<_>>()
        };
        let told = |day: &str, text: &str| (day.to_owned(), text.to_owned());
        let new_task = told(days[1], "new\u{0}task");
        let big_task = told(days[1], "big task");
        assert_eq!(
            newest(&mut connection, "embed", 9).await,
            [new_task, big_task.clone()]
        );
        assert_eq!(newest(&mut connection, "embed", 1).await, [big_task]);
        assert_eq!(
            newest(&mut connection, "old", 9).await,
            [told(days[0], "old task")]
        );
    })
    .await;
}

#[tokio::test]
async fn a_judgement_renews_what_it_keeps_takes_what_it_refuses_and_leaves_the_rest() {
    with_postgres("echoes", async |_, pool| {
        let mut connection = pool.acquire().await.unwrap();
        let tables = PgEchoTables::new();
        let worker = Worker::new(pool);
        let pages = [
            ("2026-07-01", "marta had tea."),
            ("2026-08-01", "six quick quokkas bit marta."),
            ("2026-09-01", "buzzing jazz puzzled marta."),
            ("2026-10-01", "marta walked home."),
        ];
        let john = AccountId::new("John");
        let last = Day::new("2026-10-01").unwrap();
        for name in ["Jane", "John"] {
            worker.answer(name, true).await;
            for (day, words) in pages {
                let mut batch = EchoBatch::new();
                batch.save_page(EchoPage::first(
                    AccountId::new(name),
                    Day::new(day).unwrap(),
                    &Document::new(words.to_owned(), Source::Typed),
                    EpochMillis::new(0),
                ));
                worker.write(&batch).await;
                worker.derive(name, day, words).await;
            }
        }
        let told = |echoes: &[StandingEcho]| {
            let told = echoes.iter().map(|echo| {
                let curator = echo.worth().curator().as_str();
                let curator = if curator == "next" { curator } else { "served" };
                format!("{} {} {curator}", echo.match_day().text(), echo.worth().relation())
            });
            let mut told: Vec<String> = told.collect();
            told.sort();
            told
        };

        let first = tables.find_echoes(&mut *connection, &john, last..=last, 10).await.unwrap();
        let mut batch = EchoBatch::new();
        let curation = worker.curation(&john, last, &[0.875, 0.5]).await;
        let curator = CuratorVersion::new("next");
        batch.write_echoes(&john, last, EchoesWrite::Curated { curation, curator });
        worker.write(&batch).await;
        let second = tables.find_echoes(&mut *connection, &john, last..=last, 10).await.unwrap();

        let served = ["2026-07-01 0.75 served", "2026-08-01 0.75 served", "2026-09-01 0.75 served"];
        assert_eq!(told(&first), served);
        assert_eq!(told(&second), ["2026-07-01 0.875 next", "2026-09-01 0.75 served"]);

        let first_day = Day::new("2026-07-01").unwrap();
        let mut pointing = async |limit| {
            let days = tables.find_days_pointing_at(&mut *connection, &john, first_day, limit);
            days.await.unwrap().iter().map(|day| day.text()).collect::<Vec<_>>()
        };
        assert_eq!(pointing(9).await, ["2026-10-01", "2026-09-01", "2026-08-01"]);
        assert_eq!(pointing(1).await, ["2026-10-01"]);

        // Each thing said to an echo is kept once, and nothing said to one that is gone.
        let mut batch = EchoBatch::new();
        for reaction in [Reaction::Opened, Reaction::Opened, Reaction::NotUseful, Reaction::Useful] {
            batch.add_signal(&john, EchoSignal::new(second[0].clone(), reaction));
        }
        worker.write(&batch).await;
        worker.write(&batch).await;
        let mut emptied = EchoBatch::new();
        let second_day = Day::new("2026-08-01").unwrap();
        let page = tables.find_page(&mut *connection, &john, second_day).await.unwrap().unwrap();
        emptied.save_page(page.without_passages());
        worker.write(&emptied).await;
        let mut late = EchoBatch::new();
        let to_the_gone = first.iter().find(|echo| echo.match_day() == second_day).unwrap();
        late.add_signal(&john, EchoSignal::new(to_the_gone.clone(), Reaction::NotUseful));
        worker.write(&late).await;

        let signals: Vec<String> = sqlx::query_scalar(
            "select concat_ws(' ', signal.account, day, reaction, relation, curator)
             from journal.echo_signals signal join journal.spans on id = match_span order by reaction",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        assert_eq!(
            signals,
            ["not_useful", "opened", "useful"]
                .map(|reaction| format!("John 2026-07-01 {reaction} 0.875 next"))
        );

        let hash = |text: &str| Identity::new(text).hash();
        let dismissals = async |triggers: &[IdentityHash]| {
            let mut connection = pool.acquire().await.unwrap();
            tables.find_dismissals(&mut *connection, &john, triggers).await.unwrap()
        };
        let pair = Dismissal::new(hash("marta walked home."), hash("marta had tea."));
        assert_eq!(dismissals(&[pair.trigger()]).await, HashSet::from([pair]));
        assert_eq!(dismissals(&[pair.matched()]).await, HashSet::new());

        let reader = async |days: [&str; 2], limit: usize| {
            let mut connection = pool.acquire().await.unwrap();
            let [first, last] = days.map(|day| Day::new(day).unwrap());
            let days = first..=last;
            let found = tables.find_echoes(&mut *connection, &john, days, limit).await.unwrap();
            let told = found.iter().map(|echo| {
                format!(
                    "{} {:?} -> {} {:?} {}",
                    echo.day().text(),
                    echo.trigger(),
                    echo.match_day().text(),
                    echo.quote(),
                    if echo.is_useful() { "useful" } else { "" }
                )
            });
            told.collect::<Vec<String>>()
        };
        let echoes = [
            "2026-10-01 Passage(0..18) -> 2026-07-01 Passage(0..14) useful",
            "2026-10-01 Passage(0..18) -> 2026-09-01 Passage(0..27) ",
            "2026-09-01 Passage(0..27) -> 2026-07-01 Passage(0..14) ",
        ];
        assert_eq!(reader(["2026-08-02", "2026-10-01"], 3).await, echoes);
        assert_eq!(reader(["2026-08-02", "2026-10-01"], 2).await, echoes[..2]);
        let written = tables.count_written(&mut *connection, &john).await.unwrap();
        assert_eq!(written, 4);

        let mut cleared = EchoBatch::new();
        cleared.write_echoes(&john, last, EchoesWrite::Cleared);
        worker.write(&cleared).await;
        let mut connection = pool.acquire().await.unwrap();
        let mut of = async |name: &str, day: &str| {
            let account = AccountId::new(name);
            let day = Day::new(day).unwrap();
            tables.find_echoes(&mut *connection, &account, day..=day, 10).await.unwrap().len()
        };
        assert_eq!(of("John", "2026-10-01").await, 0);
        assert_eq!(of("John", "2026-09-01").await, 1);
        assert_eq!(of("Jane", "2026-10-01").await, 3);
    })
    .await;
}
