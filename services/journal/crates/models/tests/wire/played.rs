use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use reqwest::Url;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;

// One request as it arrived.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub line: String,
    pub authorization: Option<String>,
    pub body: Value,
}

// A service that keeps what it is asked and answers with what a test scripted, in order. The last answer is given for good.
pub struct Played {
    asked: Mutex<Vec<Asked>>,
    answers: Mutex<VecDeque<(u16, String)>>,
}

impl Played {
    // Served until the test's runtime ends, and the address it is served at.
    pub async fn serve(answers: Vec<(u16, String)>) -> (Arc<Played>, Url) {
        let played = Arc::new(Played {
            asked: Mutex::new(Vec::new()),
            answers: Mutex::new(answers.into()),
        });

        let routes = Router::new().fallback(Played::answer).with_state(Arc::clone(&played));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, routes).await });

        (played, format!("http://{address}").parse().unwrap())
    }

    // An address where nothing listens.
    pub async fn nowhere() -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);

        format!("http://{address}").parse().unwrap()
    }

    // An address that lets go of its first request once a byte of it has come, and where nothing listens after it.
    pub async fn gone_after_one() -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut connection, _) = listener.accept().await.unwrap();
            drop(listener);
            connection.read_u8().await.unwrap();
        });

        format!("http://{address}").parse().unwrap()
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    pub fn lines(&self) -> Vec<String> {
        self.asked().into_iter().map(|asked| asked.line).collect()
    }

    // The stream of a completed answer.
    pub fn completed(answer: &Value) -> (u16, String) {
        let end =
            json!({"stop": "completed", "message": {"parts": [{"text": answer.to_string()}]}});
        (200, format!(": beat\n\nevent: ended\ndata: {end}\n\n"))
    }

    pub fn broken_off() -> (u16, String) {
        (200, "event: started\ndata: {}\n\n: beat\n\n".to_owned())
    }

    async fn answer(
        State(played): State<Arc<Played>>,
        method: Method,
        uri: Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> (StatusCode, String) {
        let authorization = headers.get("authorization");
        played.asked.lock().unwrap().push(Asked {
            line: format!("{method} {uri}"),
            authorization: authorization.map(|value| value.to_str().unwrap().to_owned()),
            body: serde_json::from_slice(&body).unwrap_or(Value::Null),
        });

        let mut answers = played.answers.lock().unwrap();
        let (status, answer) = match answers.len() {
            1 => answers[0].clone(),
            _ => answers.pop_front().unwrap(),
        };
        (StatusCode::from_u16(status).unwrap(), answer)
    }
}
