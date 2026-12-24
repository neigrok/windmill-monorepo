use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::Notify;

// The platform, the AI service and the embedder on one address. Every atom starts a passage, every pair is kept, and letters shared bring texts close.
#[derive(Default)]
pub struct PlayedServices {
    // Each paid call and each refused pass, by its step.
    asked: Mutex<Vec<String>>,
    // Each paid call by its name and its pass, both numbered as they first came.
    pub names: Mutex<Vec<String>>,
    signed: Mutex<usize>,
    calls: Mutex<Vec<String>>,
    // The codes that the next calls of the AI service end with. One that is `answered` gets its answer.
    refusals: Mutex<VecDeque<&'static str>>,
    // The code that every call of it ends with while it is out.
    outage: Mutex<Option<&'static str>>,
    // The code that the platform refuses a pass with.
    unsigned: Mutex<Option<&'static str>>,
    embedder: Mutex<Option<&'static str>>,
    // The step whose next call waits until it is let go.
    held: Mutex<Option<&'static str>>,
    reached: Notify,
    let_go: Notify,
    // Whether one answer takes longer than another, and how many were given.
    is_uneven: AtomicBool,
    answer_count: AtomicU64,
}

impl PlayedServices {
    // Served until the test's runtime ends, and the address it is served at.
    pub async fn serve() -> (Arc<PlayedServices>, String) {
        let services = Arc::new(PlayedServices::default());
        services.embed_by(Some("embed 1"));

        let routes = Router::new()
            .route(
                "/internal/credentials/resolve",
                post(PlayedServices::resolve),
            )
            .route(
                "/internal/sessions/{session}/replicas/journal",
                put(async || StatusCode::NO_CONTENT),
            )
            .route("/internal/ai-passes", post(PlayedServices::sign))
            .route("/v1/calls/{call}/text", put(PlayedServices::answer))
            .route("/health", get(PlayedServices::health))
            .route("/embed", post(PlayedServices::embed))
            .with_state(Arc::clone(&services));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, routes).await });

        (services, address)
    }

    // What was asked since it was last read.
    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }

    pub fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.calls.lock().unwrap())
    }

    pub fn refuse_next(&self, codes: &[&'static str]) {
        self.refusals.lock().unwrap().extend(codes);
    }

    pub fn answer_nothing(&self, code: Option<&'static str>) {
        *self.outage.lock().unwrap() = code;
    }

    pub fn sign_nothing(&self, code: Option<&'static str>) {
        *self.unsigned.lock().unwrap() = code;
    }

    // The version it reports, or none while it is away.
    pub fn embed_by(&self, version: Option<&'static str>) {
        *self.embedder.lock().unwrap() = version;
    }

    pub fn hold(&self, step: &'static str) {
        *self.held.lock().unwrap() = Some(step);
    }

    pub async fn reached(&self) {
        self.reached.notified().await;
    }

    pub fn let_go(&self) {
        self.let_go.notify_one();
    }

    pub fn answer_unevenly(&self) {
        self.is_uneven.store(true, Ordering::Relaxed);
    }

    async fn wait_at(&self, step: &str) {
        let answer_count = self.answer_count.fetch_add(1, Ordering::Relaxed);
        if self.is_uneven.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_micros(answer_count * 7_919 % 14_000)).await;
        }

        let is_held = self.held.lock().unwrap().take_if(|held| *held == step).is_some();
        if is_held {
            self.reached.notify_one();
            self.let_go.notified().await;
        }
    }

    // A session is named for its account, and John is the owner of Windmill.
    async fn resolve(Json(request): Json<Value>) -> Json<Value> {
        let token = request["token"].as_str().unwrap();
        let Some(account) = token.strip_prefix("session-of-") else {
            return Json(json!({"kind": "unknown"}));
        };

        Json(json!({
            "kind": "session",
            "id": format!("s-{account}"),
            "account": account,
            "owner": account == "John",
            "expiresAt": 4_102_444_800_000_u64,
        }))
    }

    async fn sign(State(services): State<Arc<Self>>, Json(request): Json<Value>) -> Response {
        assert_eq!(request["feature"], "echoes");
        let unsigned = *services.unsigned.lock().unwrap();

        let Some(code) = unsigned else {
            let mut signed = services.signed.lock().unwrap();
            *signed += 1;
            let pass = format!("pass-{signed}");
            return Json(json!({ "pass": pass })).into_response();
        };
        services.asked.lock().unwrap().push(format!("no pass: {code}"));
        let status = match code {
            "no_account" => StatusCode::NOT_FOUND,
            _ => StatusCode::CONFLICT,
        };
        (status, Json(json!({ "code": code }))).into_response()
    }

    async fn answer(
        State(services): State<Arc<Self>>,
        Path(name): Path<String>,
        RawQuery(query): RawQuery,
        headers: HeaderMap,
        Json(request): Json<Value>,
    ) -> String {
        assert_eq!(query.as_deref(), Some("label=echoes"));
        services.keep_call(name, headers["authorization"].to_str().unwrap());

        let question = request["messages"][0]["parts"][0]["text"].as_str().unwrap();
        let is_cut = request["output"]["schema"]["properties"]["starts"].is_object();

        let (step, answer) = if is_cut {
            let starts: Vec<usize> = (1..=question.lines().count()).collect();
            (format!("cut {}", starts.len()), json!({ "starts": starts }))
        } else {
            let (_, pairs) = question.split_once("PAIRINGS TO JUDGE\n").unwrap();
            let verdicts = (1..=pairs.lines().count()).map(|pairing| {
                json!({"pairing": pairing, "related": true, "relation": 0.75, "speaker_is_self": true})
            });
            let verdicts: Vec<Value> = verdicts.collect();
            let day = question.split([' ', '\n']).nth(1).unwrap();
            (
                format!("judge {day} {}", verdicts.len()),
                json!({ "verdicts": verdicts }),
            )
        };
        services.asked.lock().unwrap().push(step);
        services.wait_at(if is_cut { "cut" } else { "judge" }).await;

        let outage = *services.outage.lock().unwrap();
        let refusal = services.refusals.lock().unwrap().pop_front().or(outage);
        match refusal {
            // The stream breaks off before its end.
            Some("no_answer") => ": beat\n\n".to_owned(),
            Some(code) if code != "answered" => {
                format!("event: failed\ndata: {}\n\n", json!({ "code": code }))
            }
            Some(_) | None => {
                let parts = json!([{"text": answer.to_string()}]);
                let end = json!({"stop": "completed", "message": {"parts": parts}});
                format!(": beat\n\nevent: ended\ndata: {end}\n\n")
            }
        }
    }

    fn keep_call(&self, name: String, authorization: &str) {
        let mut names = self.names.lock().unwrap();
        if !names.contains(&name) {
            names.push(name.clone());
        }

        let number = names.iter().position(|kept| *kept == name).unwrap() + 1;
        let pass = authorization.strip_prefix("Bearer ").unwrap();
        self.calls.lock().unwrap().push(format!("call {number} under {pass}"));
    }

    async fn health(State(services): State<Arc<Self>>) -> Response {
        let version = *services.embedder.lock().unwrap();

        match version {
            Some(version) => Json(json!({"status": "ready", "version": version})).into_response(),
            None => StatusCode::BAD_GATEWAY.into_response(),
        }
    }

    async fn embed(State(services): State<Arc<Self>>, Json(request): Json<Value>) -> Json<Value> {
        services.wait_at("embed").await;

        let vectors = request["passages"].as_array().unwrap().iter().map(|passage| {
            let mut letters = vec![0; 26];
            for letter in passage.as_str().unwrap().bytes().filter(u8::is_ascii_lowercase) {
                letters[usize::from(letter - b'a')] += 1;
            }
            letters
        });
        let vectors: Vec<Vec<u32>> = vectors.collect();
        let version = *services.embedder.lock().unwrap();
        Json(json!({"version": version, "vectors": vectors}))
    }
}
