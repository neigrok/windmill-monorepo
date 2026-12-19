use reqwest::redirect::Policy;

use crate::support::{Served, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_roadmap_s_card_sends_to_the_site_s_card_and_anything_else_is_no_card() {
    with_database("page_og_card", async |database_url| {
        let served = Served::new(database_url).await;
        let client = reqwest::Client::builder().redirect(Policy::none()).build().unwrap();

        let mut answers = Vec::new();
        for card in ["t_0000000000000001.png", "t_0000000000000001", "sail.png"] {
            let answer =
                client.get(served.public_url(&format!("/og/{card}"))).send().await.unwrap();
            let header = |name: &str| {
                answer.headers().get(name).map(|value| value.to_str().unwrap().to_owned())
            };
            let answered = (
                answer.status().as_u16(),
                header("location"),
                header("content-type"),
                header("cache-control"),
            );
            answers.push((answered, answer.text().await.unwrap()));
        }

        served.stop().await.unwrap();

        let refused = |card: &str| {
            (
                (
                    404,
                    None,
                    Some("text/plain; charset=utf-8".to_owned()),
                    Some("no-store".to_owned()),
                ),
                format!("no such card: {card} is no tree id followed by .png"),
            )
        };
        let sent = (
            302,
            Some("https://windmill.works/og-image.png".to_owned()),
            None,
            Some("public, max-age=300".to_owned()),
        );
        assert_eq!(
            answers,
            [
                (sent, String::new()),
                refused("t_0000000000000001"),
                refused("sail.png"),
            ]
        );
    })
    .await;
}
