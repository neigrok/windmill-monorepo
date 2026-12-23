use actions::derive_echoes::{DerivationEnd, Passed};
use echoes::answers::Refusal;
use echoes::signals::Reaction;
use echoes::work::Work;

use crate::journals::Journals;

fn refused(refusal: Refusal) -> Passed {
    Passed::Derived {
        work: Work::Derive,
        end: DerivationEnd::Refused(refusal),
    }
}

// It may be an account in its grace: revived, its person is not asked again.
#[tokio::test]
async fn an_account_the_platform_does_not_know_keeps_its_yes_and_one_it_calls_off_waits_for_another()
 {
    Journals::with("answers", async |journals| {
        journals.answer("John", true).await;
        journals
            .save(
                "John",
                &[("2026-10-01", "", "marta sold her cello. it rained.")],
            )
            .await;
        journals.wait_seconds(8);

        journals.services.sign_nothing(Some("no_account"));
        let gone = journals.worker.run().await.unwrap();
        let after_gone = journals.accounts().await;
        journals.wait_seconds(6 * 3_600);
        journals.services.sign_nothing(Some("feature_off"));
        let off = journals.worker.run().await.unwrap();
        let after_off = journals.accounts().await;

        assert_eq!(gone, refused(Refusal::AccountGone));
        assert_eq!(after_gone, ["John on 0 judged 0 cut"]);
        assert_eq!(off, refused(Refusal::EchoesOff));
        assert_eq!(after_off, ["John off 0 judged 0 cut"]);

        journals.services.sign_nothing(None);
        let while_off = journals.work().await;
        journals.answer("John", true).await;
        let once_on = journals.work().await;

        assert_eq!(while_off, []);
        assert_eq!(once_on.len(), 1);
        assert_eq!(
            journals.services.asked(),
            ["no pass: no_account", "no pass: feature_off", "cut 2"]
        );
    })
    .await;
}

#[tokio::test]
async fn an_answer_told_twice_or_late_changes_nothing_and_an_erased_account_takes_none() {
    Journals::with("late_answers", async |journals| {
        journals.answer("John", true).await;
        let first = journals.accounts().await;
        journals.answer("John", false).await;
        let same_moment = journals.accounts().await;
        journals.wait_seconds(1);
        journals.answer("John", false).await;
        let later = journals.accounts().await;

        assert_eq!(first, ["John on 0 judged 0 cut"]);
        assert_eq!(same_moment, first);
        assert_eq!(later, ["John off 0 judged 0 cut"]);

        journals.erase("John").await;
        journals.wait_seconds(1);
        journals.answer("John", true).await;
        journals.react("John", "2026-10-01", None, Reaction::Useful).await;

        assert_eq!(journals.accounts().await, [""; 0]);
    })
    .await;
}

#[tokio::test]
async fn an_echo_waved_away_is_proposed_no_more_however_often_its_page_is_judged() {
    Journals::with("waved_away", async |journals| {
        journals.answer("John", true).await;
        journals.write_page("John", "2026-01-01", "marta bought a cello.").await;
        journals.write_page("John", "2026-03-01", "marta played the cello.").await;
        let today = "marta sold her cello.";
        journals.write_page("John", "2026-10-01", today).await;
        let echoes = journals.echoes().await;
        journals.services.asked();

        journals
            .react(
                "John",
                "2026-10-01",
                Some("2026-03-01"),
                Reaction::NotUseful,
            )
            .await;
        journals
            .react(
                "John",
                "2026-10-01",
                Some("2026-03-01"),
                Reaction::NotUseful,
            )
            .await;
        let edited = "it rained. marta sold her cello.";
        journals.save("John", &[("2026-10-01", today, edited)]).await;
        journals.wait_seconds(60);
        journals.work().await;

        assert_eq!(echoes.len(), 3);
        assert_eq!(journals.services.asked(), ["cut 2", "judge 2026-10-01 1"]);
    })
    .await;
}
