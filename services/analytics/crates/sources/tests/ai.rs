use analytics_domain::{Cause, Metric, Pool, Provider, Sample, UnixMillis};
use analytics_sources::{AiSource, ReaderSecret, SetupFailure};
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};
use std::fmt::{Debug, Display};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static_assertions::assert_not_impl_any!(ReaderSecret: Debug, Display);
static_assertions::assert_not_impl_any!(AiSource: Debug, Display);

const SECRET: &str = "reader-secret_0123456789abcdefghijkl";

// The AI service's budgets door on loopback: it answers its scripted status and body to a GET that presents the reader
// secret, and 401 to anything else, as the AI service does.
struct FakeDoor {
    url: String,
    answer: Arc<Mutex<Answer>>,
}

struct Answer {
    status: StatusCode,
    body: String,
    delay: Duration,
    authorizations: Vec<Option<String>>,
}

impl FakeDoor {
    async fn start(body: &Value) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let answer = Arc::new(Mutex::new(Answer {
            status: StatusCode::OK,
            body: body.to_string(),
            delay: Duration::ZERO,
            authorizations: Vec::new(),
        }));
        let app = Router::new()
            .route("/internal/v1/budgets", get(serve))
            .with_state(answer.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { url, answer }
    }

    fn source(&self) -> AiSource {
        AiSource::new(&self.url, ReaderSecret::new(SECRET.to_owned())).unwrap()
    }

    fn answer(&self, status: u16, body: &str) {
        let mut answer = self.answer.lock().unwrap();
        answer.status = StatusCode::from_u16(status).unwrap();
        answer.body = body.to_owned();
    }
}

async fn serve(State(answer): State<Arc<Mutex<Answer>>>, headers: HeaderMap) -> Response {
    let authorization = headers
        .get("authorization")
        .map(|value| value.to_str().unwrap().to_owned());
    let (status, body, delay) = {
        let mut answer = answer.lock().unwrap();
        answer.authorizations.push(authorization.clone());
        (answer.status, answer.body.clone(), answer.delay)
    };
    if authorization != Some(format!("Bearer {SECRET}")) {
        let refusal = r#"{"code":"pass_signature"}"#;
        return (StatusCode::UNAUTHORIZED, refusal).into_response();
    }
    tokio::time::sleep(delay).await;
    (status, body).into_response()
}

fn shared_example() -> Value {
    let fixtures: Value = serde_json::from_str(include_str!(
        "../../../../../packages/api-contract/ai/wire/fixtures.json"
    ))
    .unwrap();
    fixtures["shared"].clone()
}

fn samples(pool_rows: Vec<Sample>) -> Vec<Sample> {
    let usd = |nanos| analytics_domain::NanoUsd::parse(nanos).unwrap();
    let mut samples = vec![
        Sample::money(Metric::PoolSpent(Pool::FreeDay), usd("0")),
        Sample::money(Metric::PoolHeld(Pool::FreeDay), usd("0")),
        Sample::money(Metric::PoolSpent(Pool::FreeMonth), usd("50")),
        Sample::money(Metric::PoolHeld(Pool::FreeMonth), usd("1")),
        Sample::money(Metric::PoolLimit(Pool::FreeMonth), usd("100")),
        Sample::instant(
            Metric::PoolResetsAt(Pool::FreeMonth),
            UnixMillis(1_801_440_000_000),
        ),
    ];
    samples.extend(pool_rows);
    samples.extend([
        Sample::money(Metric::PoolSpent(Pool::BackgroundMonth), usd("1.5")),
        Sample::money(Metric::PoolHeld(Pool::BackgroundMonth), usd("0.25")),
        Sample::money(Metric::PoolLimit(Pool::BackgroundMonth), usd("30")),
        Sample::instant(
            Metric::PoolResetsAt(Pool::BackgroundMonth),
            UnixMillis(1_801_440_000_000),
        ),
        Sample::flag(Metric::FusePaused(Provider::Anthropic), true),
        Sample::money(Metric::FuseSpent(Provider::Anthropic), usd("20.000000001")),
        Sample::flag(Metric::FusePaused(Provider::OpenAi), false),
        Sample::money(Metric::FuseSpent(Provider::OpenAi), usd("0")),
        Sample::money(Metric::BackgroundHourUsed, usd("0.56015")),
    ]);
    samples
}

#[tokio::test]
async fn the_shared_example_reads_each_pool_from_the_budget_of_the_period_holding_the_read_its_past_row_included()
 {
    let example = shared_example();
    let door = FakeDoor::start(&example).await;
    let source = door.source();
    let usd = |nanos| analytics_domain::NanoUsd::parse(nanos).unwrap();
    let background_days: Vec<(&Value, &Value)> = example["budgets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|budget| budget["kind"] == "background_day")
        .map(|budget| (&budget["period"]["start"], &budget["period"]["end"]))
        .collect();

    let today = source.read(UnixMillis(1_800_000_000_000)).await;
    let yesterday = source.read(UnixMillis(1_799_971_199_999)).await;

    assert_eq!(
        background_days,
        [
            (&json!(1_799_884_800_000_i64), &json!(1_799_971_200_000_i64)),
            (&json!(1_799_971_200_000_i64), &json!(1_800_057_600_000_i64)),
        ]
    );
    assert_eq!(
        today,
        Ok(samples(vec![
            Sample::money(Metric::PoolSpent(Pool::BackgroundDay), usd("0.5")),
            Sample::money(Metric::PoolHeld(Pool::BackgroundDay), usd("0.25")),
            Sample::money(Metric::PoolLimit(Pool::BackgroundDay), usd("3")),
            Sample::instant(
                Metric::PoolResetsAt(Pool::BackgroundDay),
                UnixMillis(1_800_057_600_000)
            ),
        ]))
    );
    assert_eq!(
        yesterday,
        Ok(samples(vec![
            Sample::money(Metric::PoolSpent(Pool::BackgroundDay), usd("2.75")),
            Sample::money(Metric::PoolHeld(Pool::BackgroundDay), usd("0")),
            Sample::money(Metric::PoolLimit(Pool::BackgroundDay), usd("3")),
            Sample::instant(
                Metric::PoolResetsAt(Pool::BackgroundDay),
                UnixMillis(1_799_971_200_000)
            ),
        ]))
    );
    assert_eq!(
        door.answer.lock().unwrap().authorizations,
        [
            Some(format!("Bearer {SECRET}")),
            Some(format!("Bearer {SECRET}"))
        ]
    );
}

#[tokio::test]
async fn two_budgets_of_one_kind_in_the_period_holding_the_read_fail_it_as_ambiguous_budget() {
    let mut example = shared_example();
    let budgets = example["budgets"].as_array_mut().unwrap();
    let mut twin = budgets[3].clone();
    twin["id"] = json!(7);
    budgets.push(twin);
    let door = FakeDoor::start(&example).await;

    let read = door.source().read(UnixMillis(1_800_000_000_000)).await;

    assert_eq!(read, Err(Cause::AmbiguousBudget));
}

#[tokio::test]
async fn a_refusal_of_the_door_maps_to_its_status() {
    let door = FakeDoor::start(&shared_example()).await;
    let wrong = AiSource::new(&door.url, ReaderSecret::new("w".repeat(32))).unwrap();
    let at = UnixMillis(1_800_000_000_000);

    let refused = wrong.read(at).await;
    door.answer(500, r#"{"code":"accounting_unavailable"}"#);
    let failed = door.source().read(at).await;
    door.answer(302, "");
    let redirected = door.source().read(at).await;

    assert_eq!(
        [refused, failed, redirected],
        [
            Err(Cause::Status(401)),
            Err(Cause::Status(500)),
            Err(Cause::Status(302))
        ]
    );
}

#[tokio::test]
async fn an_answer_in_any_other_shape_fails_as_decode() {
    let example = shared_example();
    let changed = |change: &dyn Fn(&mut Value)| {
        let mut changed = example.clone();
        change(&mut changed);
        changed.to_string()
    };
    let answers = [
        "not json".to_owned(),
        String::new(),
        changed(&|shared| shared["backgroundHour"]["spent"] = json!(0.4)),
        changed(&|shared| shared["budgets"][0]["spent"] = json!("5e1")),
        changed(&|shared| shared["budgets"][0]["held"] = json!("-1")),
        changed(&|shared| shared["fuses"][0]["spent"] = json!("20.0000000001")),
        changed(&|shared| shared["budgets"][1]["kind"] = json!("background_account_month")),
        changed(&|shared| shared["fuses"][1]["provider"] = json!("gemini")),
        changed(&|shared| shared["budgets"][2]["period"] = Value::Null),
        changed(&|shared| shared["fuses"][0]["paused"] = json!("true")),
        changed(&|shared| {
            shared.as_object_mut().unwrap().remove("backgroundHour");
        }),
    ];
    let door = FakeDoor::start(&example).await;
    let source = door.source();

    let mut causes = Vec::new();
    for answer in &answers {
        door.answer(200, answer);
        causes.push(source.read(UnixMillis(1_800_000_000_000)).await);
    }

    assert_eq!(causes, vec![Err(Cause::Decode); answers.len()]);
}

#[tokio::test]
async fn an_answer_past_four_mebibytes_fails_as_decode() {
    let mut example = shared_example();
    let row = example["budgets"][0].clone();
    let rows = example["budgets"].as_array_mut().unwrap();
    while serde_json::to_vec(rows).unwrap().len() <= 4 * 1024 * 1024 {
        rows.extend(std::iter::repeat_n(row.clone(), 1000));
    }
    let door = FakeDoor::start(&example).await;

    let read = door.source().read(UnixMillis(1_799_000_000_000)).await;

    assert_eq!(read, Err(Cause::Decode));
}

#[tokio::test]
async fn a_door_that_cannot_be_reached_or_cuts_its_answer_short_fails_as_connect() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let cutting = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let cut = format!("http://{}", cutting.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = cutting.accept().unwrap();
        let mut request = Vec::new();
        let mut buffer = [0u8; 4096];
        while !request.ends_with(b"\r\n\r\n") {
            let read = stream.read(&mut buffer).unwrap();
            request.extend_from_slice(&buffer[..read]);
        }
        let short = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"budgets\":";
        stream.write_all(short).unwrap();
    });
    let secret = || ReaderSecret::new(SECRET.to_owned());
    let at = UnixMillis(1_800_000_000_000);

    let unreachable = AiSource::new(&format!("http://{closed}"), secret())
        .unwrap()
        .read(at)
        .await;
    let cut_short = AiSource::new(&cut, secret()).unwrap().read(at).await;

    assert_eq!(
        [unreachable, cut_short],
        [Err(Cause::Connect), Err(Cause::Connect)]
    );
}

#[tokio::test]
async fn a_door_that_outlasts_the_ten_second_timeout_fails_as_timeout() {
    let door = FakeDoor::start(&shared_example()).await;
    door.answer.lock().unwrap().delay = Duration::from_secs(15);
    let started = Instant::now();

    let read = door.source().read(UnixMillis(1_800_000_000_000)).await;

    let took = started.elapsed();
    assert_eq!(read, Err(Cause::Timeout));
    assert!(
        took >= Duration::from_secs(10) && took < Duration::from_secs(12),
        "{took:?}"
    );
}

#[test]
fn an_address_other_than_a_bare_origin_or_a_secret_the_deploy_would_refuse_is_refused_at_setup() {
    let setup =
        |url: &str, secret: &str| AiSource::new(url, ReaderSecret::new(secret.to_owned())).err();
    let refusals = [
        setup("ai:8085", SECRET),
        setup("ftp://ai:8085", SECRET),
        setup("http://ai:8085/internal", SECRET),
        setup("http://ai:8085/?door=budgets", SECRET),
        setup("http://reader:secret@ai:8085", SECRET),
        setup("http://ai:8085/#budgets", SECRET),
        setup("http://ai:8085", ""),
        setup("http://ai:8085", &"r".repeat(31)),
        setup("http://ai:8085", &"r".repeat(257)),
        setup("http://ai:8085", &format!("{SECRET} ")),
        setup("http://ai:8085", &format!("{SECRET}\r\nX-Injected: 1")),
        setup("http://ai:8085", &format!("{SECRET}é")),
    ];
    let accepted = [
        setup("http://ai:8085", SECRET),
        setup("http://ai:8085/", &"r".repeat(256)),
        setup("https://ai.internal", &"r".repeat(32)),
    ];

    use SetupFailure::{Secret, Url};
    assert_eq!(
        refusals,
        [
            Url, Url, Url, Url, Url, Url, Secret, Secret, Secret, Secret, Secret, Secret
        ]
        .map(Some)
    );
    assert_eq!(accepted, [None, None, None]);
    assert_eq!(
        [Url, Secret, SetupFailure::Tls].map(|failure| failure.to_string()),
        ["url", "secret", "tls"]
    );
}
