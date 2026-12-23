use pages::clock::DocumentStamp;
use pages::document::{Document, Rating, Source};
use serde_json::{Value, json};

use crate::decode::Command;

pub fn args(command: &Command) -> Value {
    let (day, document) = match command {
        Command::Save { day, document, .. } => (day, document),
        Command::Claim { day, claim } => (day, claim.document()),
    };
    let mut args = self::document(document);
    args["day"] = json!(day.text());

    match command {
        Command::Save { stamp, .. } => args["stamp"] = self::stamp(stamp),
        Command::Claim { claim, .. } => args["claimId"] = json!(claim.id().as_str()),
    }
    args
}

pub fn stamp(stamp: &DocumentStamp) -> Value {
    json!({
        "ms": stamp.pair().millis(),
        "counter": stamp.pair().counter(),
        "actor": stamp.actor(),
    })
}

fn document(document: &Document) -> Value {
    let held = document.clone().into_held();
    json!({
        "body": held.body(),
        "mood": held.mood().map(Rating::value),
        "energy": held.energy().map(Rating::value),
        "source": match held.source() {
            Source::Typed => "typed",
            Source::Spoken => "spoken",
        },
    })
}
