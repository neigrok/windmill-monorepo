use echoes::answers::Refusal;
use echoes::ports::Embedder;
use echoes::retrieval::Embedding;
use echoes::versions::EmbedVersion;
use models::embedder::EmbedderClient;
use serde_json::{Value, json};

use crate::played::Played;

fn placed(version: &str, vectors: &[&[f32]]) -> (u16, String) {
    (
        200,
        json!({"version": version, "vectors": vectors}).to_string(),
    )
}

#[tokio::test]
async fn only_an_embedder_that_is_ready_names_a_version_to_begin_with() {
    let mut versions = Vec::new();
    for (status, answer) in [
        (200, r#"{"status": "ready", "version": "one"}"#),
        (503, r#"{"status": "loading", "version": "one"}"#),
        (503, r#"{"status": "failed", "version": "one"}"#),
        (502, "bad gateway"),
    ] {
        let (_, address) = Played::serve(vec![(status, answer.to_owned())]).await;
        versions.push(EmbedderClient::new(address).unwrap().version().await);
    }

    let failed = Err(Refusal::EmbedderFailed);
    assert_eq!(
        versions,
        [
            Ok(EmbedVersion::new("one")),
            failed.clone(),
            failed.clone(),
            failed
        ]
    );
}

#[tokio::test]
async fn texts_are_placed_in_their_order_as_many_at_once_as_the_embedder_takes() {
    let many: Vec<&[f32]> = vec![&[1.0]; 512];
    let answers = vec![placed("one", &many), placed("one", &[&[2.0]])];
    let (embedder, address) = Played::serve(answers).await;
    // Whether an address ends in a slash or not is the operator's choice.
    let client = EmbedderClient::new(address.join("embedder").unwrap()).unwrap();
    let mut texts = vec!["Big task"; 512];
    texts.push("Small task");

    let embeddings = client.embed(&EmbedVersion::new("one"), &texts).await.unwrap();

    let embedding = |component: f32| Embedding::new(vec![component]).unwrap();
    let mut expected = vec![embedding(1.0); 512];
    expected.push(embedding(2.0));
    assert_eq!(embeddings, expected);

    let asked = embedder.asked();
    let counts: Vec<(String, usize)> = asked
        .iter()
        .map(|asked| {
            let passages = asked.body["passages"].as_array().map_or(0, Vec::len);
            (asked.line.clone(), passages)
        })
        .collect();
    let door = "POST /embedder/embed".to_owned();
    assert_eq!(counts, [(door.clone(), 512), (door, 1)]);
    assert_eq!(asked[1].body, json!({"passages": ["Small task"]}));
    assert_eq!(asked[1].authorization, None);
}

#[tokio::test]
async fn vectors_of_another_version_number_or_width_place_nothing() {
    let mut refusals = Vec::new();
    for answer in [
        placed("two", &[&[1.0], &[1.0]]),
        placed("one", &[&[1.0]]),
        placed("one", &[&[1.0], &[1.0, 2.0]]),
        placed("one", &[&[], &[]]),
        (
            200,
            json!({"version": "one", "vectors": [[1.0], [Value::Null]]}).to_string(),
        ),
        (400, "{}".to_owned()),
        (413, "{}".to_owned()),
        (503, "{}".to_owned()),
    ] {
        let (_, address) = Played::serve(vec![answer]).await;
        let client = EmbedderClient::new(address).unwrap();
        let texts = ["Big task", "Small task"];
        refusals.push(client.embed(&EmbedVersion::new("one"), &texts).await.unwrap_err());
    }

    assert_eq!(
        refusals,
        [
            Refusal::EmbedderFailed,
            Refusal::EmbedderFailed,
            Refusal::EmbedderFailed,
            Refusal::EmbedderFailed,
            Refusal::EmbedderFailed,
            Refusal::Unusable,
            Refusal::Unusable,
            Refusal::EmbedderFailed,
        ]
    );
}
