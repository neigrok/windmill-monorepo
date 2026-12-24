use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use echoes::ids::AccountId;
use echoes::ports::{CallId, Curator, Embedder, Pass, PassSigner, Segmenter};
use echoes::versions::EmbedVersion;
use models::ai_service::AiServiceClient;
use models::embedder::EmbedderClient;
use models::platform::PlatformClient;
use serde_json::json;
use tracing_subscriber::fmt::MakeWriter;

use crate::ai_service::question;
use crate::played::Played;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for Captured {
    type Writer = Captured;

    fn make_writer(&self) -> Captured {
        self.clone()
    }
}

#[tokio::test]
async fn no_line_holds_a_word_a_verdict_a_pass_or_the_name_of_a_call_however_a_call_ends() {
    let captured = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .without_time()
        .with_target(false)
        .with_writer(captured.clone())
        .finish();
    // For the whole process, since a line first reached under no subscriber is written for none after it. So the lines of the other tests are searched as well.
    tracing::subscriber::set_global_default(subscriber).unwrap();

    // Whatever a service repeats of what it was sent, the line says how the call ended and no more.
    let echoed = "marta saw a quokka, signed for it";
    let verdicts = json!({"verdicts": [
        {"pairing": 1, "related": true, "relation": 0.875, "speaker_is_self": true}]});
    for answers in [
        vec![Played::completed(&verdicts)],
        vec![(
            400,
            json!({"code": "too_large", "message": echoed}).to_string(),
        )],
        vec![(400, json!({ "code": echoed }).to_string())],
        vec![(400, json!({ "code": "quokka" }).to_string())],
        vec![(200, format!("event: failed\ndata: {echoed}\n\n"))],
        vec![(500, echoed.to_owned())],
        vec![(404, echoed.to_owned())],
        vec![Played::broken_off()],
    ] {
        let (_, address) = Played::serve(answers).await;
        let platform = PlatformClient::new(address.clone(), "platform secret").unwrap();
        let ai_service = AiServiceClient::new(address.clone()).unwrap();
        let embedder = EmbedderClient::new(address).unwrap();
        let pass = Pass::new("signed").unwrap();
        let call = CallId::new([7; 16]);

        let _ = platform.sign(&AccountId::new("John")).await;
        let _ = ai_service.find_starts(&pass, &call, echoed).await;
        let _ = ai_service.judge(&pass, &call, &question()).await;
        let _ = embedder.embed(&EmbedVersion::new("one"), &[echoed]).await;
    }

    let lines = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    for code in ["completed", "too_large", "unknown", "unreadable", "broken"] {
        for step in ["cut", "judge"] {
            let line =
                format!("operation=\"journal.echo.call\" step=\"{step}\" code=\"{code}\" asks=");
            assert!(lines.contains(&line), "no {line} in {lines}");
        }
    }
    for told in [
        "marta",
        "quokka",
        "signed for",
        "0.875",
        "07070707",
        "platform secret",
        "John",
    ] {
        assert!(!lines.contains(told), "{told} in {lines}");
    }
}
