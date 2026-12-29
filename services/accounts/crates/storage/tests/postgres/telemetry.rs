use domain::batch::Batch;
use domain::clock::EpochMillis;
use domain::server_event::{EventAuthor, ServerEvent};
use domain::telemetry::{AppEvent, EventBatch, Hearing, SessionKey};

use crate::support::{arrival, moved, signed_in, with_accounts};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn an_event_of_our_own_waits_until_it_is_heard_and_an_apps_never_does() {
    with_accounts(async |database, _| {
        let now = EpochMillis::new(1_800_000_000_000);
        let (john, batch) = signed_in(arrival("john-phone", None), None, now);
        database.commit(&batch, now).await.unwrap();

        let phone = SessionKey::parse("test-phone").unwrap();
        let tapped = AppEvent::new(None, "gym_action".to_owned(), now, "{}".to_owned()).unwrap();
        let mut recording = Batch::new();
        recording.hold_accounts(vec![john.id()]);
        recording.record_app_events(EventBatch::new(
            phone.clone(),
            Some(john.id()),
            vec![tapped.clone(), tapped],
        ));
        recording.record_event(ServerEvent {
            key: "renewal-1".to_owned(),
            name: "subscription_renewed",
            occurred_at: now,
            author: EventAuthor::Account(john.id()),
            properties: vec![("store", "app_store")],
        });
        database.commit(&recording, now).await.unwrap();
        let events = database.events();
        assert_eq!(events.count_after(&phone, EpochMillis::new(0)).await, Ok(2));

        let untold = events.find_untold(now, 10).await.unwrap();
        let [renewal] = untold.as_slice() else {
            panic!("the service's own event alone waits");
        };
        assert_eq!(renewal.event().properties, "{\"store\": \"app_store\"}");

        let away = renewal.clone().answered(Hearing::Unanswered("timeout"), now);
        let mut settling = Batch::new();
        settling.save_told_event(away.clone());
        assert_eq!(database.commit(&settling, now).await, Ok(()));
        assert_eq!(database.commit(&settling, now).await, moved("events"));

        let due_at = away.next_at().unwrap();
        assert_eq!(events.find_untold(now, 10).await, Ok(Vec::new()));
        let due = events.find_untold(due_at, 10).await.unwrap();
        let mut settling = Batch::new();
        settling.save_told_event(due[0].clone().answered(Hearing::Heard, due_at));
        database.commit(&settling, due_at).await.unwrap();
        assert_eq!(events.find_untold_by_key("renewal-1").await, Ok(None));
    })
    .await;
}
