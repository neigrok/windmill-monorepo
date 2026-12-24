use echoes::signals::Reaction;

use crate::journals::Journals;

#[tokio::test]
async fn an_echo_is_listed_for_as_long_as_its_older_page_says_the_quote() {
    Journals::with("listed", async |journals| {
        let older = "marta played the cello. the rent was late.";
        journals.answer("John", true).await;
        journals.write_page("John", "2026-03-01", older).await;
        journals.write_page("John", "2026-05-01", "marta sold her cello.").await;
        journals.write_page("John", "2026-10-01", "marta missed her cello.").await;
        let (first, written_count) = journals.listed("John").await;

        assert_eq!(
            first,
            [
                "2026-10-01 -> 2026-03-01 marta played the cello. (place 0)",
                "2026-05-01 -> 2026-03-01 marta played the cello. (place 0)",
            ]
        );
        assert_eq!(written_count, 3);
        assert_eq!(journals.listed("Jane").await, (vec![], 0));

        let moved = "it snowed. marta played the cello. the rent was late.";
        journals.save("John", &[("2026-03-01", older, moved)]).await;
        journals.react("John", "2026-05-01", Some("2026-03-01"), Reaction::Useful).await;
        journals.react("John", "2026-10-01", None, Reaction::NotUseful).await;
        let (once_moved, _) = journals.listed("John").await;
        journals.save("John", &[("2026-03-01", moved, "the rent was late.")]).await;
        let (once_taken_out, _) = journals.listed("John").await;

        assert_eq!(
            once_moved,
            ["2026-05-01 -> 2026-03-01 marta played the cello. (moved, useful)"]
        );
        // Its passage stands until the page's next call, and no reader is shown it.
        assert_eq!(once_taken_out, [""; 0]);
        assert_eq!(journals.echoes().await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_page_is_explained_by_what_is_stored_and_no_service_is_asked() {
    Journals::with("explained", async |journals| {
        journals.answer("John", true).await;
        journals.write_page("John", "2026-03-01", "marta played the cello.").await;
        journals.write_page("John", "2026-09-28", "marta tuned her cello.").await;
        journals.write_page("John", "2026-10-01", "marta sold her cello.").await;
        journals.react("John", "2026-10-01", None, Reaction::NotUseful).await;
        journals.services.asked();
        journals.services.calls();
        journals.services.embed_by(None);

        let explained = journals.explain("John", "2026-10-01").await.unwrap();

        let traces = explained.compared().unwrap().selection().traces();
        let notes = traces.iter().flat_map(|trace| trace.notes());
        let notes: Vec<String> =
            notes.map(|note| format!("{} {}", note.day().text(), note.fate().name())).collect();
        assert_eq!(notes, ["2026-03-01 dismissed", "2026-09-28 not_retrieved"]);
        let dismissed: Vec<bool> =
            explained.echoes().iter().map(|echo| explained.is_dismissed(echo)).collect();
        assert_eq!(dismissed, [true]);
        assert_eq!(journals.services.asked(), [""; 0]);

        // Jane never said yes, so hers was never cut, and nobody wrote on the second.
        journals.save("Jane", &[("2026-10-01", "", "marta sold her cello.")]).await;
        let uncut = journals.explain("Jane", "2026-10-01").await.unwrap();
        assert!(uncut.compared().is_none());
        assert!(journals.explain("John", "2026-10-02").await.is_none());
    })
    .await;
}

#[tokio::test]
async fn work_that_nobody_does_for_a_day_is_told_as_neglected() {
    Journals::with("neglected", async |journals| {
        journals.answer("John", true).await;
        let words = "marta played the cello.";
        journals
            .save(
                "John",
                &[("2026-03-01", "", words), ("2026-10-01", "", words)],
            )
            .await;
        journals.save("Jane", &[("2026-10-01", "", words)]).await;

        let mut told = Vec::new();
        for seconds in [0, 8, 24 * 3_600 - 1, 1] {
            journals.wait_seconds(seconds);
            let owed = journals.owed().await;
            told.push((
                owed.ready_count(),
                owed.oldest_wait_millis() / 1_000,
                owed.neglected_count(),
            ));
        }
        journals.work().await;
        let once_done = journals.owed().await;

        assert_eq!(told, [(0, 0, 0), (2, 0, 0), (2, 86_399, 0), (2, 86_400, 1)]);
        assert_eq!(
            (once_done.ready_count(), once_done.neglected_count()),
            (0, 0)
        );
    })
    .await;
}
