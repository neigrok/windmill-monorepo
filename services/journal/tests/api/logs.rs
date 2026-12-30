use std::collections::BTreeSet;
use std::time::Duration;

use reqwest::Method;
use serde_json::{Value, json};
use service_process::telemetry::CapturedLines;
use sync_core::clock::EpochMs;
use tokio::time::{sleep, timeout};

use crate::played_services::PlayedServices;
use crate::support::{Served, answered, clock, with_database};

fn read(captured: &CapturedLines) -> Vec<Value> {
    captured.lines().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

// The first line on a derivation after so many lines calls its end `awaited`.
async fn derivation_ends(captured: &CapturedLines, after: usize, awaited: &str) {
    for _ in 0..200 {
        let lines = read(captured);
        let derived = lines[after..].iter().find(|line| line["operation"] == "journal.echo.derive");
        if let Some(line) = derived {
            assert_eq!(line["code"].as_str().unwrap_or("derived"), awaited);
            return;
        }
        sleep(Duration::from_millis(100)).await;
    }

    let told = &read(captured)[after..];
    panic!("{awaited} was awaited, and in 20 s no derivation was told, only {told:?}");
}

#[tokio::test]
async fn no_line_holds_a_word_a_rating_a_pass_or_the_name_of_a_call_whatever_door_or_failure() {
    with_database("logs", async |database_url| {
        let captured = CapturedLines::new();
        let _capturing = captured.install();
        let (services, played) = PlayedServices::serve().await;
        let clock = clock();
        let mut now = 1_790_812_800_000;
        let mut served = Served::new(database_url, &played, &clock).await;
        served.answer_echoes("John", true, 1).await;

        // A page with an echo, so that every answer has words to give.
        served.save("John", 100, "2026-01-01", "", "marta fed a quokka.").await;
        now += 8_000;
        clock.set(EpochMs::new(now).unwrap());
        served.explained("2026-01-01", "derived").await;
        let mut stood = "marta saw a quokka.".to_owned();
        served.save("John", 101, "2026-10-01", "", &stood).await;
        now += 8_000;
        clock.set(EpochMs::new(now).unwrap());
        served.explained("2026-10-01", "derived").await;
        let listed = answered(served.signed_in("John", Method::GET, "/journal/v1/echoes")).await;
        assert_eq!(
            listed.1["pages"][0]["matches"][0]["text"],
            "marta fed a quokka."
        );

        // Every door, asked by nobody, by one who may not and by one who may, with words where none belong.
        let words = r#"{"body": "marta saw a quokka", "mood": 7}"#;
        let public = [
            (Method::GET, "/journal/v1/sync/hello"),
            (Method::POST, "/journal/v1/sync/push"),
            (Method::POST, "/journal/v1/sync/pull"),
            (Method::GET, "/journal/v1/sync/live"),
            (Method::GET, "/journal/v1/echoes?from=quokka"),
            (Method::GET, "/journal/v1/echoes"),
            (Method::GET, "/journal/v1/admin/echoes/explain/2026-10-01"),
            (
                Method::POST,
                "/journal/v1/echoes/2026-10-01/2026-01-01/useful",
            ),
            (
                Method::POST,
                "/journal/v1/echoes/2026-10-01/2026-01-01/opened",
            ),
            (Method::POST, "/journal/v1/echoes/2026-10-01/quokka/dismiss"),
            (
                Method::POST,
                "/journal/v1/echoes/2026-10-01/2026-01-01/dismiss",
            ),
            (Method::POST, "/journal/v1/echoes/quokka/dismiss"),
            (Method::POST, "/journal/v1/echoes/2026-10-01/dismiss"),
            (Method::GET, "/quokka"),
        ];
        for (method, path) in public {
            for account in ["Jane", "John"] {
                let asked = served.signed_in(account, method.clone(), path);
                let asked = asked.header("sync-schema", "17");
                answered(asked.header("x-admin-token", "Big admin token").body(words)).await;
            }
            answered(served.public(method, path).bearer_auth("quokka").body(words)).await;
        }

        let internal = [
            (Method::GET, "/health"),
            (Method::PUT, "/internal/accounts/Mary"),
            (Method::PUT, "/internal/accounts/Mary/echoes"),
            (Method::DELETE, "/internal/accounts/Mary"),
            (Method::POST, "/internal/credentials/s-Mary/revoke"),
        ];
        for (method, path) in internal {
            let asked = served.internal(method.clone(), path).bearer_auth("Big internal secret");
            answered(asked.body(words)).await;
            answered(served.internal(method, path).bearer_auth("quokka").body(words)).await;
        }

        // Each way a call ends, a fault in words among them. A service that has just started asks at once.
        let ends: [(&[&str], Option<&str>, &str); 14] = [
            (&["declined"], None, "declined"),
            (&["too_large"], None, "unusable"),
            (&["marta saw a quokka"], None, "unexpected"),
            (&["provider_failed"], None, "provider_failed"),
            (&["result_gone"], None, "result_gone"),
            (&["subject_exhausted"], None, "subject_exhausted"),
            (&["concurrency_exhausted"], None, "account_busy"),
            (&["busy"], None, "service_unavailable"),
            (&["no_answer", "no_answer"], None, "no_answer"),
            (&["pass_expired", "pass_expired"], None, "pass_expired"),
            (&["pass_signature"], None, "pass_refused"),
            (&[], Some("no_account"), "account_gone"),
            (&[], Some("feature_off"), "echoes_off"),
            (&[], None, "derived"),
        ];
        for (count, (codes, unsigned, told)) in ends.into_iter().enumerate() {
            served.answer_echoes("John", true, now).await;
            let words = format!("marta saw a quokka {count} times.");
            served.save("John", count as u32, "2026-10-01", &stood, &words).await;
            served.stop().await;
            stood = words;

            now += 8 * 3_600 * 1_000;
            clock.set(EpochMs::new(now).unwrap());
            services.refuse_next(codes);
            services.sign_nothing(unsigned);
            let told_before = read(&captured).len();
            served = Served::new(database_url, &played, &clock).await;
            derivation_ends(&captured, told_before, told).await;

            // Its answer stands no longer than this end: a pass that comes after the person's next yes would hear it.
            services.sign_nothing(None);
        }

        // The embedder is lost while it has the page, and then it is not there at all.
        served.save("John", 200, "2026-10-01", &stood, "marta met a quokka.").await;
        services.hold("embed");
        let told_before = read(&captured).len();
        now += 8 * 3_600 * 1_000;
        clock.set(EpochMs::new(now).unwrap());
        timeout(Duration::from_secs(20), services.reached()).await.unwrap();
        services.embed_by(None);
        services.let_go();
        derivation_ends(&captured, told_before, "embedder_failed").await;
        served.stop().await;
        let told_before = read(&captured).len();
        now += 8 * 3_600 * 1_000;
        clock.set(EpochMs::new(now).unwrap());
        served = Served::new(database_url, &played, &clock).await;
        derivation_ends(&captured, told_before, "no_embedder").await;
        served.stop().await;

        let mut kept_out = vec!["marta", "quokka", "pass-", "session-of-", "Big "];
        let names = services.names.lock().unwrap().clone();
        kept_out.extend(names.iter().map(String::as_str));
        let told = captured.lines();
        let telling: Vec<&str> =
            told.lines().filter(|line| kept_out.iter().any(|word| line.contains(word))).collect();
        assert!(names.len() > 10, "{names:?}");
        assert_eq!(telling, [""; 0]);

        let mut fields = BTreeSet::new();
        for line in read(&captured) {
            fields.extend(line.as_object().unwrap().keys().cloned());
        }
        assert_eq!(
            json!(fields),
            json!([
                "addressed",
                "asks",
                "cause",
                "code",
                "cut",
                "duration_ms",
                "error",
                "kept",
                "level",
                "message",
                "method",
                "micros",
                "neglected",
                "oldest_wait_ms",
                "operation",
                "outcome",
                "path",
                "proposed",
                "ready",
                "received",
                "replicas",
                "requests",
                "results",
                "revisions",
                "rows",
                "scopes",
                "sent",
                "status",
                "step",
                "timestamp",
                "trees_killed",
                "unanswered",
                "unanswered_ms",
                "work",
            ])
        );
    })
    .await;
}
