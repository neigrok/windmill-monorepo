use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

// A failed assertion still stops the service, so no orphan holds the test's pipes open.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_service_announces_its_start_and_stops_cleanly_on_sigterm_and_sigint() {
    for signal in ["TERM", "INT"] {
        let mut service = Running(
            Command::new(env!("CARGO_BIN_EXE_analytics"))
                .env_clear()
                .env("SENTRY_RELEASE", "0123abcd")
                .stdout(Stdio::piped())
                .spawn()
                .expect("the binary starts with an empty environment"),
        );
        let stdout = service.0.stdout.take().expect("stdout is piped");
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let next_line = || {
            let line = lines
                .recv_timeout(Duration::from_secs(30))
                .expect("the service writes its next line within 30 s");
            let mut fields: Value = serde_json::from_str(&line).expect("every line is JSON");
            fields
                .as_object_mut()
                .and_then(|fields| fields.remove("timestamp"))
                .expect("every line is timestamped");
            fields
        };

        assert_eq!(
            next_line(),
            json!({
                "level": "INFO",
                "message": "started",
                "operation": "service.start",
                "product": "analytics",
                "release": "0123abcd",
            })
        );
        let sent = Command::new("kill")
            .arg(format!("-{signal}"))
            .arg(service.0.id().to_string())
            .status()
            .expect("kill runs");
        assert!(sent.success(), "kill -{signal} reaches the service");
        assert_eq!(
            next_line(),
            json!({
                "level": "INFO",
                "message": "stopped",
                "operation": "service.stop",
                "product": "analytics",
                "signal": format!("SIG{signal}"),
            })
        );
        assert_eq!(
            lines.recv_timeout(Duration::from_secs(30)),
            Err(RecvTimeoutError::Disconnected)
        );
        assert_eq!(service.0.wait().expect("the service exits").code(), Some(0));
    }
}
