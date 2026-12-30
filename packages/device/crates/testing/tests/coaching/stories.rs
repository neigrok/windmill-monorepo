use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::played::{Meddling, Played, at, text};

// Every story this engine plays. One that is not here, or is here and not there, breaks the test.
fn claimed() -> Vec<&'static str> {
    vec![
        "answer-deadline",
        "call-id-widths",
        "connection-lost-after-check",
        "declined",
        "delete-during-write",
        "duplicate-tool-ids",
        "executor-refusal-counts",
        "failed-accounting_unavailable",
        "failed-provider_failed",
        "failed-provider_rejected",
        "failed-provider_unavailable",
        "first-refused",
        "gate-offered",
        "gate-once",
        "gate-product",
        "gate-seat",
        "gate-shape",
        "gate-stop",
        "gate-volume",
        "gate-write-volume",
        "later-refused",
        "lost-after-again",
        "lost-after-gone",
        "lost-after-unknown",
        "lost-before-again",
        "lost-before-gone",
        "lost-before-unknown",
        "lost-then-concurrency_exhausted",
        "lost-then-paused",
        "lost-then-provider_unavailable",
        "lost-then-refused",
        "model-call-limit",
        "no-connection-later-round",
        "no-connection-no-pass",
        "no-connection-pass-ready",
        "no-connection-picture",
        "offline-before-pass",
        "offline-send-asked-again",
        "pass-door-refused",
        "pass-door-unavailable",
        "pass-expired-once",
        "pass-expired-twice",
        "picture-repair",
        "picture-repair-twice",
        "proxy-after-event",
        "proxy-before-event",
        "recover-completed",
        "recover-declined",
        "recover-gone",
        "recover-no-call",
        "recover-provider_failed",
        "recover-tool_calls",
        "recover-truncated",
        "recover-unknown",
        "refresh-loss-after-refusal-deadline",
        "refresh-offline-after-accounting_unavailable",
        "refresh-offline-after-busy",
        "refresh-offline-deadline",
        "refresh-offline-resumes",
        "refusal-deadline",
        "refusal-passes",
        "seat-completed",
        "seat-during-gate",
        "seat-pending-open",
        "seat-pending-round",
        "several-calls",
        "stale-completed",
        "stop-completed",
        "stop-during-execution",
        "stop-pending-open",
        "stop-pending-round",
        "stop-retry",
        "stop-tool_calls",
        "text",
        "truncated",
        "turned-off-before-first-round",
        "turned-off-later-round",
        "two-rounds",
    ]
}

fn stories() -> BTreeMap<String, Json> {
    let folder = "../../../api-contract/agent/turns";
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(folder);
    let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap().path());

    let stories = files.map(|file| {
        let name = file.file_name().unwrap().to_str().unwrap().strip_suffix(".json").unwrap();
        (
            name.to_owned(),
            Json::parse(&fs::read(&file).unwrap()).unwrap(),
        )
    });
    stories.collect()
}

// Which of the asks carry what a person wrote, by their paths.
fn carries_words(path: &str) -> bool {
    path.starts_with("/v1/pictures/") || path.contains("/text?")
}

#[test]
fn every_shared_story_is_claimed_and_no_other() {
    let stories = stories();

    let found: Vec<&str> = stories.keys().map(String::as_str).collect();
    assert_eq!(found, claimed());
}

#[test]
fn every_shared_story_ends_as_it_says() {
    let mut differing = Vec::new();
    for (name, story) in stories() {
        let played = Played::new(&story, None);

        let expected = at(&story, "expected").as_object().unwrap().members();
        for (part, expected) in expected {
            let expected = Canonical::new(expected).into_string();
            let actual = Canonical::new(at(&played.trace, part)).into_string();
            if actual != expected {
                differing.push(format!("{name} {part}\n  is   {actual}\n  says {expected}"));
            }
        }
    }

    assert!(differing.is_empty(), "{}", differing.join("\n"));
}

#[test]
fn nothing_a_person_wrote_leaves_once_coach_is_off() {
    let mut turned_off = 0;
    for (name, story) in stories() {
        for before in 0..Played::new(&story, None).things {
            let played = Played::new(&story, Some((before, Meddling::TurnOff)));

            let left = played.asked_after.iter().filter(|path| carries_words(path));
            assert_eq!(left.count(), 0, "{name}, off before its thing {before}");
            turned_off += 1;
        }
    }

    assert!(turned_off > 700, "{turned_off}");
}

#[test]
fn nothing_new_leaves_once_a_person_pressed_stop() {
    for (name, story) in stories() {
        for before in 0..Played::new(&story, None).things {
            let played = Played::new(&story, Some((before, Meddling::Stop)));

            let left = played.asked_after.iter().filter(|path| carries_words(path));
            assert_eq!(left.count(), 0, "{name}, stopped before its thing {before}");
        }
    }
}

#[test]
fn a_seat_that_changes_ends_the_turn_at_once() {
    for (name, story) in stories() {
        for before in 0..Played::new(&story, None).things {
            let played = Played::new(&story, Some((before, Meddling::ChangeSeat)));

            assert_eq!(
                played.asked_after, [""; 0],
                "{name}, before its thing {before}"
            );
            let calls = at(&played.trace, "hostCalls").as_array().unwrap().iter();
            let ends = calls.filter(|call| matches!(&*text(call, "op"), "end" | "withdraw"));
            assert!(ends.count() <= 1, "{name}, before its thing {before}");
        }
    }
}

#[test]
fn a_picture_that_hangs_gives_the_question_back() {
    let story = &stories()["picture-repair"];

    let played = Played::new(story, Some((0, Meddling::LosePicture)));
    let end = Canonical::new(at(&played.trace, "end")).into_string();
    assert_eq!(
        end,
        r#"{"code":null,"state":"interrupted","text":"","truncated":false}"#
    );
    let calls = at(&played.trace, "hostCalls").as_array().unwrap().iter();
    let calls: Vec<String> = calls.map(|call| text(call, "op")).collect();
    assert_eq!(calls, ["open", "withdraw"]);
    assert_eq!(played.asked_after.len(), 1);
}

#[test]
fn nothing_printed_holds_a_word_of_the_person_or_the_model() {
    for (name, story) in stories() {
        let mut story = Canonical::new(&story).into_string();
        for word in ["Help", "Earlier", "Now", "First", "Last", "opaque"] {
            story = story.replace(word, "Zebra");
        }
        let story = Json::parse(story.as_bytes()).unwrap();

        let printed = Played::new(&story, None).printed;
        assert!(!printed.contains("Zebra"), "{name}: {printed}");
        let calls = at(&story, "runtime.callIds").as_array().unwrap();
        let is_named = calls.iter().any(|call| printed.contains(call.as_str().unwrap()));
        assert!(!is_named, "{name}: {printed}");
    }
}
