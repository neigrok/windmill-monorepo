use actions::errors::CommitFailure;
use echoes::batch::EchoBatch;
use echoes::echo_account::{EchoAccount, EchoesAnswer};
use echoes::echo_page::EchoPage;
use echoes::errors::OptimisticLockingError;
use echoes::ids::AccountId;
use product_journal::clock::EpochMillis;
use product_journal::day::Day;
use product_journal::document::{Document, Source};

use crate::journals::Journals;

#[tokio::test]
async fn a_page_saved_while_a_call_is_out_takes_nothing_from_its_answer() {
    Journals::with("saved_meanwhile", async |journals| {
        journals.answer("John", true).await;
        journals.write_page("John", "2026-03-01", "marta played the cello.").await;

        let first = "marta saw a quokka. it rained.";
        let second = "marta fed a wombat. it rained.";
        journals.save("John", &[("2026-10-01", "", first)]).await;
        journals.wait_seconds(8);
        let cut = journals
            .work_while("cut", async |journals| {
                journals.save("John", &[("2026-10-01", first, second)]).await;
            })
            .await;
        let held_after_the_cut = journals.tables_holding(&["quokka"]).await;

        journals.wait_seconds(60);
        let third = "marta met a lemur. it rained.";
        let judged = journals
            .work_while("judge", async |journals| {
                journals.save("John", &[("2026-10-01", second, third)]).await;
            })
            .await;

        // Its older versions keep the words of each, and the passages those of the last cut that landed.
        assert_eq!(cut, "saved derive: lost");
        assert_eq!(held_after_the_cut, ["sync.text_revisions"]);
        assert_eq!(judged, "saved derive: lost");
        assert_eq!(journals.echoes().await, [""; 0]);
        assert_eq!(
            journals.pages().await,
            ["John 2026-03-01 derived", "John 2026-10-01 due saved"]
        );

        journals.wait_seconds(600);
        journals.work().await;

        assert_eq!(
            journals.echoes().await,
            ["John 2026-10-01 marta met a lemur. -> 2026-03-01 marta played the cello."]
        );
        assert_eq!(
            journals.tables_holding(&["wombat"]).await,
            ["sync.text_revisions"]
        );
    })
    .await;
}

#[tokio::test]
async fn the_words_of_a_page_deleted_while_a_call_is_out_come_back_through_no_write() {
    Journals::with("deleted_meanwhile", async |journals| {
        journals.answer("John", true).await;
        journals.write_page("John", "2026-03-01", "marta played the cello.").await;

        let mut ends = Vec::new();
        for (step, words) in [
            ("cut", "marta saw a quokka. it rained."),
            ("embed", "marta saw a quokka."),
            ("judge", "marta saw a quokka."),
        ] {
            journals.save("John", &[("2026-10-01", "", words)]).await;
            journals.wait_seconds(3_600);
            let passed = journals
                .work_while(step, async |journals| {
                    journals.save("John", &[("2026-10-01", words, "")]).await;
                })
                .await;
            ends.push(passed);
        }

        assert_eq!(ends, ["saved derive: lost"; 3]);
        assert_eq!(journals.tables_holding(&["quokka"]).await, [""; 0]);

        // The page that is judged stands, and the one it is about to echo goes.
        journals.save("John", &[("2026-10-01", "", "marta saw a quokka.")]).await;
        journals.wait_seconds(3_600);
        let judged = journals
            .work_while("judge", async |journals| {
                let older = "marta played the cello.";
                journals.save("John", &[("2026-03-01", older, "")]).await;
            })
            .await;

        assert_eq!(judged, "saved derive: 1 cut, 1 proposed, 1 kept");
        assert_eq!(journals.echoes().await, [""; 0]);
        assert_eq!(journals.tables_holding(&["cello"]).await, [""; 0]);
    })
    .await;
}

// Each page was written while Echoes was off, so none of its words is in a table of Echoes' before its cut.
#[tokio::test]
async fn a_no_told_while_a_call_is_out_keeps_what_the_call_brings_out_of_every_table() {
    Journals::with("no_meanwhile", async |journals| {
        let mut ends = Vec::new();
        for (account, step, words) in [
            ("Jane", "cut", "marta saw a quokka. it rained."),
            ("John", "embed", "marta saw a quokka. it rained."),
            ("Mary", "judge", "marta fed a wombat. it rained."),
        ] {
            journals.answer(account, true).await;
            journals.write_page(account, "2026-03-01", "marta played the cello.").await;
            journals.wait_seconds(1);
            journals.answer(account, false).await;
            journals.save(account, &[("2026-10-01", "", words)]).await;
            journals.wait_seconds(3_600);
            journals.answer(account, true).await;

            let passed = journals
                .work_while(step, async |journals| {
                    journals.wait_seconds(1);
                    journals.answer(account, false).await;
                })
                .await;
            ends.push(passed);
        }
        let while_off = journals.work().await;

        assert_eq!(ends, ["saved derive: lost"; 3]);
        assert_eq!(while_off, [""; 0]);
        assert_eq!(journals.tables_holding(&["quokka"]).await, ["sync.rows"]);
        // Mary's was cut before her no, and that stands as every cut does.
        assert_eq!(journals.echoes().await, [""; 0]);
        assert_eq!(
            journals.tables_holding(&["wombat"]).await,
            ["journal.spans", "sync.rows"]
        );
    })
    .await;
}

// Another device had replaced every word before the delete came, so the page and its claim stand, and its older passages do not.
#[tokio::test]
async fn a_cut_whose_older_passages_were_deleted_meanwhile_is_made_without_them() {
    Journals::with("cut_beside_a_delete", async |journals| {
        journals.answer("John", true).await;
        let first = "marta saw a quokka.";
        journals.save("John", &[("2026-10-01", "", first)]).await;
        journals.wait_seconds(8);
        journals.work().await;
        journals.save("John", &[("2026-10-01", first, "it rained all day.")]).await;
        journals.wait_seconds(60);

        let passed = journals
            .work_while("embed", async |journals| {
                journals.save("John", &[("2026-10-01", first, "")]).await;
            })
            .await;

        assert_eq!(passed, "saved derive: 1 cut, 0 proposed, 0 kept");
        assert_eq!(journals.tables_holding(&["quokka"]).await, [""; 0]);
        assert_eq!(
            journals.tables_holding(&["it rained all day."]).await,
            ["journal.spans", "sync.rows"]
        );
    })
    .await;
}

#[tokio::test]
async fn an_account_erased_while_a_call_is_out_is_in_no_table_after_it() {
    Journals::with("erased_meanwhile", async |journals| {
        for (account, step) in [("Jane", "cut"), ("John", "embed"), ("Mary", "judge")] {
            journals.answer(account, true).await;
            journals.write_page(account, "2026-03-01", "marta played the cello.").await;

            let words = if step == "judge" {
                "marta saw a quokka."
            } else {
                "marta saw a quokka. it rained."
            };
            journals.save(account, &[("2026-10-01", "", words)]).await;
            journals.wait_seconds(8);
            let passed =
                journals.work_while(step, async |journals| journals.erase(account).await).await;

            assert_eq!(passed, "saved derive: lost");
            assert_eq!(journals.tables_holding(&["marta"]).await, [""; 0]);
            assert_eq!(journals.accounts().await, [""; 0]);
            assert_eq!(journals.pages().await, [""; 0]);
        }
    })
    .await;
}

#[tokio::test]
async fn a_batch_refused_for_one_row_stores_none_of_its_others() {
    Journals::with("whole_or_not", async |journals| {
        let john = AccountId::new("John");
        let day = Day::new("2026-10-01").unwrap();
        let now = EpochMillis::new(Journals::START);
        let document = Document::new("it rained.".to_owned(), Source::Typed);

        // Decided while John had no such page, and stored once he had.
        let mut batch = EchoBatch::new();
        let yes = EchoesAnswer::new(true, now);
        batch.save_account(EchoAccount::first(john.clone()).hear(yes).unwrap());
        let page = EchoPage::first(john.clone(), day, &document, now);
        let moved = OptimisticLockingError::Page {
            account: john,
            day,
            loaded: page.version(),
        };
        batch.save_page(page);

        journals.save("John", &[("2026-10-01", "", "it rained.")]).await;
        let stored = journals.store("John", &batch).await;

        assert_eq!(stored, Err(CommitFailure::Moved(moved)));
        assert_eq!(journals.accounts().await, [""; 0]);
    })
    .await;
}
