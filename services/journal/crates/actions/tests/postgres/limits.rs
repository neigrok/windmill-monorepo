use actions::derive_echoes::{DerivationEnd, Passed};
use echoes::answers::Refusal;
use echoes::work::Work;
use pages::clock::EpochMillis;

use crate::journals::Journals;

fn refused(refusal: Refusal) -> Passed {
    Passed::Derived {
        work: Work::Derive,
        end: DerivationEnd::Refused(refusal),
    }
}

// An older page that is judged, and one of today that waits for its cut and its judgement.
async fn two_pages(journals: &mut Journals<'_>) {
    journals.answer("John", true).await;
    journals.write_page("John", "2026-03-01", "marta played the cello.").await;

    let today = "marta sold her cello. it rained.";
    journals.save("John", &[("2026-10-01", "", today)]).await;
    journals.wait_seconds(8);
}

#[tokio::test]
async fn a_judgement_that_failed_finds_its_cut_and_buys_no_other() {
    Journals::with("failed_judgement", async |journals| {
        two_pages(journals).await;
        journals.services.refuse_next(&["answered", "provider_failed"]);

        let failed = journals.worker.run().await.unwrap();
        let paused = journals.worker.run().await.unwrap();
        let asked_first = journals.services.asked();
        journals.wait_seconds(6 * 3_600);
        journals.work().await;

        assert_eq!(failed, refused(Refusal::ProviderFailed));
        let failed_at = Journals::START + 16_000;
        let until = EpochMillis::new(failed_at + 600_000);
        assert_eq!(paused, Passed::Paused { until });
        assert_eq!(asked_first, ["cut 2", "judge 2026-10-01 1"]);
        assert_eq!(journals.services.asked(), ["judge 2026-10-01 1"]);
        assert_eq!(journals.accounts().await, ["John on 3 judged 0 cut"]);
        assert_eq!(journals.echoes().await.len(), 1);

        // That answer had the pauses begin at the shortest again.
        journals.save("John", &[("2026-10-02", "", "marta missed her cello.")]).await;
        journals.wait_seconds(8);
        journals.services.refuse_next(&["provider_failed"]);
        let failed_again = journals.worker.run().await.unwrap();
        let paused_again = journals.worker.run().await.unwrap();

        assert_eq!(failed_again, refused(Refusal::ProviderFailed));
        let until = EpochMillis::new(failed_at + 6 * 3_600_000 + 8_000 + 600_000);
        assert_eq!(paused_again, Passed::Paused { until });
    })
    .await;
}

// Its cut stands all the while, and is no answer that would start the waits over.
#[tokio::test]
async fn a_judgement_without_an_answer_waits_six_hours_and_then_a_day() {
    Journals::with("no_answer", async |journals| {
        two_pages(journals).await;
        journals.services.refuse_next(&["answered"]);

        let mut passes = Vec::new();
        for hours in [0, 6, 6, 18] {
            journals.wait_seconds(hours * 3_600);
            // The call is asked twice by its name.
            if passes.len() < 2 {
                journals.services.refuse_next(&["no_answer", "no_answer"]);
            }
            passes.push(journals.worker.run().await.unwrap());
        }

        let done = Passed::Derived {
            work: Work::Derive,
            end: DerivationEnd::Done,
        };
        assert_eq!(
            passes,
            [
                refused(Refusal::NoAnswer),
                refused(Refusal::NoAnswer),
                Passed::Idle,
                done,
            ]
        );
        assert_eq!(journals.accounts().await, ["John on 4 judged 0 cut"]);
    })
    .await;
}

#[tokio::test]
async fn a_pass_that_expired_is_signed_for_once_more_and_its_call_keeps_its_name() {
    Journals::with("expired_pass", async |journals| {
        two_pages(journals).await;
        let expired = "pass_expired";
        journals.services.refuse_next(&[expired, "answered", expired, expired]);

        let passed = journals.worker.run().await.unwrap();

        assert_eq!(passed, refused(Refusal::PassExpired));
        let judgement = "judge 2026-10-01 1";
        assert_eq!(
            journals.services.asked(),
            ["cut 2", "cut 2", judgement, judgement]
        );
        assert_eq!(
            journals.services.calls(),
            [
                "call 1 under pass 1",
                "call 1 under pass 2",
                "call 2 under pass 3",
                "call 2 under pass 4",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_restart_gives_back_the_claim_that_was_cut_and_forgets_no_judgement() {
    Journals::with("restart", async |journals| {
        two_pages(journals).await;

        journals.services.hold("judge");
        tokio::select! {
            passed = journals.worker.run() => panic!("{passed:?}"),
            () = journals.services.reached() => {}
        }
        let held = journals.pages().await;
        journals.restart();
        let passes = journals.work().await;

        assert_eq!(
            held,
            ["John 2026-03-01 derived", "John 2026-10-01 claimed saved"]
        );
        let done = Passed::Derived {
            work: Work::Derive,
            end: DerivationEnd::Done,
        };
        assert_eq!(passes, [done]);
        assert_eq!(
            journals.services.asked(),
            ["cut 2", "judge 2026-10-01 1", "judge 2026-10-01 1"]
        );
        assert_eq!(journals.accounts().await, ["John on 3 judged 0 cut"]);
    })
    .await;
}

#[tokio::test]
async fn a_call_that_was_never_made_is_not_counted_and_its_account_waits() {
    Journals::with("not_made", async |journals| {
        two_pages(journals).await;
        journals.services.refuse_next(&["answered", "subject_exhausted"]);

        // Meanwhile the person turned Echoes off and on again, which stands beside what the refusal says.
        let exhausted = journals
            .work_while("judge", async |journals| {
                journals.wait_seconds(1);
                journals.answer("John", false).await;
                journals.wait_seconds(1);
                journals.answer("John", true).await;
            })
            .await;
        let accounts = journals.accounts().await;
        let held_back = journals.work().await;
        journals.wait_seconds(6 * 3_600);
        let served = journals.work().await;

        assert_eq!(exhausted, refused(Refusal::SubjectExhausted));
        assert_eq!(accounts, ["John on 1 judged 0 cut"]);
        assert_eq!(held_back, []);
        assert_eq!(served.len(), 1);
        assert_eq!(journals.echoes().await.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn a_page_edited_all_day_is_judged_four_times_in_it() {
    Journals::with("four_a_day", async |journals| {
        two_pages(journals).await;
        journals.work().await;

        let mut stood = "marta sold her cello. it rained.".to_owned();
        for hour in 1..=6 {
            let words = format!("marta sold her cello {hour}.");
            journals.save("John", &[("2026-10-01", &stood, &words)]).await;
            journals.wait_seconds(3_600);
            journals.work().await;
            stood = words;
        }
        let within_a_day = journals.services.asked();
        journals.wait_seconds(24 * 3_600);
        journals.work().await;

        let judgement = "judge 2026-10-01 1";
        assert_eq!(
            within_a_day,
            ["cut 2", judgement, judgement, judgement, judgement]
        );
        assert_eq!(journals.services.asked(), [judgement]);
    })
    .await;
}
