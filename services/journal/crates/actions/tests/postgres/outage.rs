use crate::journals::Journals;

// The worker and the watch hour by hour, and the hours in which the watch found somebody neglected.
async fn hours_told(journals: &mut Journals<'_>, hours: usize) -> Vec<usize> {
    let mut told = Vec::new();
    for hour in 0..hours {
        journals.work().await;
        if journals.owed().await.neglected_count() > 0 {
            told.push(hour);
        }
        journals.wait_seconds(3_600);
    }

    told
}

#[tokio::test]
async fn an_outage_is_told_from_a_day_after_the_first_call_without_an_answer_until_the_next_answer()
{
    let mut hours_until_asked_again = Vec::new();
    for code in ["busy", "no_answer", "result_gone"] {
        Journals::with(&format!("outage_{code}"), async |journals| {
            journals.answer("John", true).await;
            let words = "marta sold her cello. it rained.";
            journals.save("John", &[("2026-10-01", "", words)]).await;
            journals.wait_seconds(8);

            journals.services.answer_nothing(Some(code));
            let first_day = hours_told(journals, 24).await;
            // A restart, and a page that is saved again, begin no new day.
            journals.restart();
            journals
                .save(
                    "John",
                    &[("2026-10-01", words, "marta sold her cello. it poured.")],
                )
                .await;
            let second_day = hours_told(journals, 24).await;

            journals.services.answer_nothing(None);
            let answered = hours_told(journals, 24).await;

            assert_eq!(first_day, [0; 0], "{code}");
            assert_eq!(second_day, (0..24).collect::<Vec<usize>>(), "{code}");
            assert_eq!(
                answered,
                (0..answered.len()).collect::<Vec<usize>>(),
                "{code}"
            );
            hours_until_asked_again.push(answered.len());
            assert_eq!(journals.pages().await, ["John 2026-10-01 derived"]);
        })
        .await;
    }

    // The worker's pause, or a day after the page's second call without an answer.
    assert_eq!(hours_until_asked_again, [3, 7, 7]);
}

// Each of three days has a call without an answer: for a page that is deleted, one whose person says no, and one that is new.
#[tokio::test]
async fn where_nothing_waits_for_an_answer_no_outage_is_told() {
    Journals::with("nothing_to_ask", async |journals| {
        journals.answer("John", true).await;
        journals.services.answer_nothing(Some("no_answer"));

        let words = "marta sold her cello. it rained.";
        journals.save("John", &[("2026-10-01", "", words)]).await;
        journals.wait_seconds(8);
        journals.work().await;
        journals.save("John", &[("2026-10-01", words, "")]).await;
        let deleted = hours_told(journals, 48).await;

        journals.save("John", &[("2026-10-02", "", words)]).await;
        journals.wait_seconds(8);
        journals.work().await;
        journals.answer("John", false).await;
        let turned_off = hours_told(journals, 48).await;

        journals.save("Jane", &[("2026-10-03", "", words)]).await;
        journals.answer("Jane", true).await;
        journals.wait_seconds(8);
        let new = hours_told(journals, 24).await;

        assert_eq!([deleted, turned_off, new], [[0; 0]; 3]);
    })
    .await;
}
