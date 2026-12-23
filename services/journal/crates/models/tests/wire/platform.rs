use echoes::answers::Refusal;
use echoes::ids::AccountId;
use echoes::ports::PassSigner;
use serde_json::json;

use crate::played::{Asked, Played};

#[tokio::test]
async fn a_pass_is_asked_for_one_account_and_echoes_alone() {
    let (platform, models) = Played::serve(vec![(200, r#"{"pass": "signed"}"#.to_owned())]).await;

    let pass = models.sign(&AccountId::new("John")).await.unwrap();

    assert_eq!(pass.as_str(), "signed");
    assert_eq!(
        platform.asked(),
        [Asked {
            line: "POST /internal/ai-passes".to_owned(),
            authorization: Some("Bearer platform secret".to_owned()),
            body: json!({"account": "John", "feature": "echoes"}),
        }]
    );
}

#[tokio::test]
async fn a_pass_that_is_not_signed_says_whether_the_person_the_account_or_the_platform_is_why() {
    let mut refusals = Vec::new();
    for (status, body) in [
        (409, r#"{"code": "feature_unasked"}"#),
        (409, r#"{"code": "feature_off"}"#),
        (409, r#"{"code": "another"}"#),
        (404, "not json"),
        (401, r#"{"code": "unauthorized"}"#),
        (200, "not json"),
        (503, "not json"),
    ] {
        let (_, models) = Played::serve(vec![(status, body.to_owned())]).await;
        refusals.push(models.sign(&AccountId::new("John")).await.unwrap_err());
    }
    let unreached = Played::nowhere().await.sign(&AccountId::new("John")).await;

    assert_eq!(
        refusals,
        [
            Refusal::EchoesOff,
            Refusal::EchoesOff,
            Refusal::PassRefused,
            Refusal::AccountGone,
            Refusal::PassRefused,
            Refusal::PassRefused,
            Refusal::ServiceUnavailable,
        ]
    );
    assert_eq!(unreached, Err(Refusal::ServiceUnavailable));
}
