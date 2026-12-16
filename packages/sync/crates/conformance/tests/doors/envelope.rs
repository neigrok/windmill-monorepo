use std::path::PathBuf;
use std::sync::Arc;

use sync_conformance::corpus::{Corpus, CorpusFile, GOLDEN_CORPUS, Vector};
use sync_conformance::families::envelope::{headers, sessions};
use sync_conformance::names::CorpusPath;
use sync_core::clock::EpochMs;
use sync_core::jcs::ObjectWriter;
use sync_core::json::Json;
use sync_http::actions::Actions;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_server::actions::open_live::Upgrade;
use sync_server::client::ClientAddress;
use sync_server::envelope::{Answer, Envelope, Received};
use sync_server::errors::{ActionFault, CredentialsFault};
use sync_server::live::subscriber::Subscriber;
use sync_server::ports::principal::Principal;

use crate::{Answered, Sent, Served, probe_in_memory};

fn vectors(name: &str) -> CorpusFile {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    corpus.read(&CorpusPath::new(name)).unwrap()
}

// A hello, a pull and a push that send the vector's credentials. The bodies are no requests, which an
// endpoint says only to one it has served.
fn credentialed<'v>(file: &CorpusFile, vector: &'v Vector) -> [Sent<'v>; 3] {
    let mut lines = headers(file, vector).unwrap();
    lines.insert(0, ("Sync-Schema", b"6"));
    [
        Sent::get("/v1/sync/hello", lines.clone()),
        Sent::post("/v1/sync/pull", lines.clone(), b"[]"),
        Sent::post("/v1/sync/push", lines, b"[]"),
    ]
}

// How the three answer the principal a vector expects.
fn expected(vector: &Vector) -> [String; 3] {
    let principal = vector.expect().get("principal").unwrap();
    if principal.get("credential").is_some() {
        return ["401 null", "401 null", "401 null"].map(str::to_owned);
    }
    match principal.get("account").and_then(Json::as_str) {
        Some(account) => ["200", "400", "400"].map(|status| format!("{status} {account}")),
        None => ["200 null", "400 null", "401 null"].map(str::to_owned),
    }
}

#[tokio::test]
async fn every_credentials_vector_is_served_over_http1_unless_its_head_is_no_http() {
    let file = vectors("envelope/credentials.json");

    let mut otherwise = Vec::new();
    for vector in file.vectors().unwrap() {
        let actions = probe_in_memory(sessions(&file, vector).unwrap());
        let served = Served::http1(actions, "Epoch one").await;
        let mut answers = Vec::new();
        for sent in credentialed(&file, vector) {
            answers.push(served.ask_http1(&sent).await.served());
        }
        if answers != expected(vector) {
            otherwise.push((vector.name().as_str(), answers));
        }
    }

    let refused = || ["400 -", "400 -", "400 -"].map(str::to_owned).to_vec();
    assert_eq!(
        otherwise,
        [
            (
                "header names fold ASCII case only: a Kelvin sign (U+212A) for the K of Cookie names another header",
                refused()
            ),
            (
                "a token holding a line tabulation (U+000B) does not resolve",
                refused()
            ),
            (
                "a token holding a form feed (U+000C) does not resolve",
                refused()
            ),
        ]
    );
}

#[tokio::test]
async fn every_credentials_vector_http2_can_say_is_served_over_it() {
    let file = vectors("envelope/credentials.json");

    let mut unsaid = Vec::new();
    for vector in file.vectors().unwrap() {
        let actions = probe_in_memory(sessions(&file, vector).unwrap());
        let served = Served::http2(actions, "Epoch one").await;
        let mut answers = Vec::new();
        for sent in credentialed(&file, vector) {
            answers.extend(served.ask_http2(&sent).await.as_ref().map(Answered::served));
        }
        if answers.is_empty() {
            unsaid.push(vector.name().as_str());
            continue;
        }
        assert_eq!(answers, expected(vector), "{}", vector.name().as_str());
    }

    assert_eq!(
        unsaid,
        [
            "header names fold ASCII case only: a Kelvin sign (U+212A) for the K of Cookie names another header",
            "a token holding a line tabulation (U+000B) does not resolve",
            "a token holding a form feed (U+000C) does not resolve",
        ]
    );
}

#[tokio::test]
async fn every_version_vector_is_answered_over_http1_but_for_the_space_http_takes_off() {
    let file = vectors("envelope/versions.json");
    let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(EpochMs::ZERO)));
    let served = Served::http1(probe_in_memory(credentials), "Epoch one").await;

    let mut otherwise = Vec::new();
    for vector in file.vectors().unwrap() {
        let version = vector.input().get("version").and_then(Json::as_str);
        let line = version.map(|version| ("sync-schema", version.as_bytes()));
        let sent = Sent::get("/v1/sync/hello", line.into_iter().collect());

        let answered = served.ask_http1(&sent).await;
        let refusal = answered.body.get("error").cloned().unwrap_or(Json::Null);
        if Some(&refusal) != vector.expect().get("refusal") {
            otherwise.push((vector.name().as_str(), answered.status));
        }
    }

    assert_eq!(
        otherwise,
        [(
            "space around the version is no part of a JSON integer: malformed",
            200
        )]
    );
}

// Actions that say only whether the body they were given is JSON.
struct BodyActions;

impl Actions for BodyActions {
    fn server_now(&self) -> EpochMs {
        EpochMs::ZERO
    }

    async fn envelope(&self, _received: &Received<'_>) -> Result<Envelope, CredentialsFault> {
        Ok(Envelope::Served(Principal::Anonymous))
    }

    async fn hello(&self, _received: &Received<'_>) -> Result<Answer, ActionFault> {
        unreachable!("a body is sent to pull")
    }

    async fn push(&self, _received: &Received<'_>) -> Result<Answer, ActionFault> {
        unreachable!("a body is sent to pull")
    }

    async fn pull(&self, received: &Received<'_>) -> Result<Answer, ActionFault> {
        let mut body = ObjectWriter::new();
        body.bool("malformed", Json::parse(received.body()).is_err());
        Ok(Answer::ok(body.finish()))
    }

    async fn open_live(
        &self,
        _received: &Received<'_>,
        _address: ClientAddress,
    ) -> Result<Upgrade, ActionFault> {
        unreachable!("a body is sent to pull")
    }

    async fn carry_out(&self, _subscriber: Subscriber) {
        unreachable!("a body is sent to pull")
    }
}

#[tokio::test]
async fn every_body_vector_reaches_its_action_as_it_was_sent() {
    let file = vectors("envelope/bodies.json");
    let served = Served::http1(BodyActions, "Epoch one").await;

    for vector in file.vectors().unwrap() {
        let body = vector.input().get("body").and_then(Json::as_str).unwrap();
        let sent = Sent::post("/v1/sync/pull", vec![], body.as_bytes());

        let answered = served.ask_http1(&sent).await;
        assert_eq!(
            &answered.body,
            vector.expect(),
            "{}",
            vector.name().as_str()
        );
    }
}
