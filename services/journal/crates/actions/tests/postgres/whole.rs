use actions::derive_echoes::{DerivationEnd, Passed};
use echoes::work::Work;

use crate::journals::Journals;

#[tokio::test]
async fn a_page_saved_through_a_push_gets_its_echo_and_a_deleted_one_is_in_no_table() {
    Journals::with("whole", async |journals| {
        let derived = Passed::Derived {
            work: Work::Derive,
            end: DerivationEnd::Done,
        };
        journals.answer("John", true).await;

        let older = "marta played the cello. the rent was late.";
        journals.save("John", &[("2026-03-01", "", older)]).await;
        let while_he_types = journals.work().await;
        journals.wait_seconds(8);
        let first = journals.work().await;
        journals.save("John", &[("2026-10-01", "", "marta sold her cello.")]).await;
        journals.wait_seconds(8);
        let second = journals.work().await;

        assert_eq!(while_he_types, []);
        assert_eq!((first, second), (vec![derived], vec![derived]));
        assert_eq!(journals.services.asked(), ["cut 2", "judge 2026-10-01 1"]);
        assert_eq!(
            journals.echoes().await,
            ["John 2026-10-01 marta sold her cello. -> 2026-03-01 marta played the cello."]
        );
        let words = ["played the cello", "rent was late"];
        assert_eq!(
            journals.tables_holding(&words).await,
            ["journal.spans", "sync.rows"]
        );

        journals.save("John", &[("2026-03-01", older, "")]).await;

        assert_eq!(journals.tables_holding(&words).await, [""; 0]);
        assert_eq!(journals.echoes().await, [""; 0]);
        assert_eq!(
            journals.pages().await,
            [
                "John 2026-03-01 derived",
                "John 2026-10-01 due history_changed"
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_backlog_is_cut_and_then_judged_from_its_newest_page_back() {
    Journals::with("backlog", async |journals| {
        // Two days of writing before John says yes. Jane never does.
        let pages = [
            (
                "2026-01-01",
                "",
                "marta played the cello. the rent was late.",
            ),
            ("2026-03-01", "", "marta sold her cello."),
            ("2026-05-01", "", "marta bought a cello. it snowed."),
        ];
        journals.save("John", &pages).await;
        journals.save("Jane", &pages).await;
        journals.wait_seconds(2 * 24 * 3_600);
        let unasked = journals.work().await;
        journals.answer("John", true).await;

        let passes = journals.work().await;

        assert_eq!(unasked, []);
        let done = |work| Passed::Derived {
            work,
            end: DerivationEnd::Done,
        };
        let works = [Work::CutAlone, Work::CutAlone, Work::CutAlone];
        let judged = [Work::Derive, Work::Derive, Work::Derive];
        assert_eq!(
            passes,
            [works, judged].concat().into_iter().map(done).collect::<Vec<_>>()
        );
        assert_eq!(
            journals.services.asked(),
            ["cut 2", "cut 2", "judge 2026-05-01 1", "judge 2026-03-01 1"]
        );
        assert_eq!(journals.accounts().await, ["John on 3 judged 3 cut"]);
        assert_eq!(
            journals.pages().await,
            [
                "Jane 2026-01-01 due saved",
                "Jane 2026-03-01 due saved",
                "Jane 2026-05-01 due saved",
                "John 2026-01-01 derived",
                "John 2026-03-01 derived",
                "John 2026-05-01 derived",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn another_embedder_has_the_pages_placed_and_judged_again_and_buys_no_cut() {
    Journals::with("embedder", async |journals| {
        // Jane last wrote more than a day ago, so hers wait for her.
        journals.answer("Jane", true).await;
        journals.write_page("Jane", "2026-03-01", "marta played the cello.").await;
        journals.wait_seconds(25 * 3_600);

        journals.answer("John", true).await;
        let older = "marta played the cello. the rent was late.";
        journals.write_page("John", "2026-03-01", older).await;
        journals.write_page("John", "2026-05-01", "marta sold her cello.").await;
        journals.services.asked();

        journals.services.embed_by(None);
        let without_one = journals.worker.run().await.unwrap();
        journals.services.embed_by(Some("embed 2"));
        let passes = journals.work().await;

        assert_eq!(without_one, Passed::NoEmbedder);
        let done = |work| Passed::Derived {
            work,
            end: DerivationEnd::Done,
        };
        assert_eq!(
            passes,
            [
                Passed::Reopened { accounts: 1 },
                done(Work::PlaceAlone),
                done(Work::PlaceAlone),
                done(Work::Derive),
                done(Work::Derive),
            ]
        );
        assert_eq!(journals.services.asked(), ["judge 2026-05-01 1"]);
    })
    .await;
}

#[tokio::test]
async fn words_edited_out_of_a_page_the_segmenter_never_cuts_again_stand_in_no_passage() {
    Journals::with("never_cut_again", async |journals| {
        let first = "marta saw a quokka. it rained.";
        let second = "marta fed a wombat. it snowed.";
        for (account, refusals) in [("Jane", vec!["declined"]), ("John", vec!["too_large"; 6])] {
            journals.answer(account, true).await;
            journals.write_page(account, "2026-10-01", first).await;
            journals.save(account, &[("2026-10-01", first, second)]).await;

            journals.services.refuse_next(&refusals);
            for _ in refusals {
                journals.wait_seconds(6 * 3_600);
                journals.work().await;
            }
        }

        assert_eq!(
            journals.pages().await,
            ["Jane 2026-10-01 declined", "John 2026-10-01 resting"]
        );
        // The engine keeps the page's older versions, and Echoes nothing of them.
        assert_eq!(
            journals.tables_holding(&["quokka"]).await,
            ["sync.text_revisions"]
        );
    })
    .await;
}
