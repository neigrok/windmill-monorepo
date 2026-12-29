use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::digest::{Digest, RowHash};
use sync_core::id::ReplicaId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::stamp::Actor;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::value::Instance;
use sync_replica::replica::Replica;

// A replica that takes a new id, because another device has the old one or because the server was restored. The queue and the journal these expect were read off the reference.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn entry(order: u64, state: &str, numbered: &str, more: &str) -> String {
    let release_at = if state == "held" { 9000 } else { 0 };
    format!(
        r#"{{"localId":"g{order}/0","gestureId":"g{order}","scope":"self/probe","state":"{state}","commitOrder":{order},
             "lineage":"John Doe","releaseAt":{release_at},"stamp":"2000:0:r_aaaaaaaaaaaa",
             "intent":{{"scope":"self/probe","gestureId":"g{order}",{numbered}"cmd":{{"name":"probe.capture","args":{{}}}},
                       "d":[{{"t":"card","id":"card000{order}","f":{{"title":["Big task","2000:0:r_aaaaaaaaaaaa"]}}}}]}}{more}}}"#
    )
}

// An act on one card, whose title before it was read in an epoch or before any, with what the server answered of it.
fn act(order: u64, epoch: &str, answered: &str) -> String {
    let title = format!(
        r#"{{"scope":"self/probe","t":"card","id":"card000{order}","slot":{{"kind":"field","name":"title"}}}}"#
    );
    format!(
        r#"{{"version":1,"actId":"g{order}","retained":true,"sourceEntries":[{{"localId":"g{order}/0","originScope":"self/probe",
             "recipes":[{{"kind":"fields","restoreCommand":"probe.restore","targets":[{{"target":{title}}}]}}],
             "preimages":[{{"target":{title},"value":"Old title","rowSeq":null,"epoch":{epoch}}}],
             "written":[{{"target":{title},"value":"Big task"}}],{answered}}}]}}"#
    )
}

fn accepted(order: u64) -> String {
    format!(
        r#""attempts":[{{"epoch":"ep-1","n":1,"outcome":"ok","acceptedEffects":[{{"scope":"self/probe","beforeSeq":2,"seq":3,
               "rows":[{{"t":"card","id":"card000{order}","beforeRowSeq":2,"rowSeq":3,
                         "slots":[{{"slot":{{"kind":"field","name":"title"}},
                                    "version":{{"kind":"stamp","stamp":"1000:0:r_aaaaaaaaaaaa"}}}}]}}]}}]}}]"#
    )
}

fn device(id: &str, epoch: &str, next_n: u64, acked_through: u64, parts: &str) -> String {
    format!(
        r#"{{"active":"rp_000000000000000000000000000000{id}","replicas":[{{
            "meta":{{"replica":"rp_000000000000000000000000000000{id}","state":"bound","account":"John Doe","nextN":{next_n},
                    "hlc":{{"ms":2000,"counter":0}},"hlcHigh":"2000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":"{epoch}","ackThrough":{acked_through},"authPaused":false}},{parts}}}]}}"#
    )
}

// The replica of an account whose server took one write, may have another, was never sent the next and has not heard of the one that is held; which reads a scope it has followed since a boot, over what a new boot staged.
fn johns() -> String {
    let answered =
        r#""n":1,"digest":"5204c96c125d25bc0ddeddcfae82f5c55bb4fa72bf7622f552748d12027c4a3f""#;
    let taken = format!(r#",{answered},"resultSeq":3,"resultEpoch":"ep-1""#);
    let (staged, staged_digest) = row("card0007", "Staged task");
    let parts = format!(
        r#"{},"staging":{{"self/probe":{{"digest":"{staged_digest}","rows":[{staged}]}}}},
           "outbox":[{},{},{},{}],"journal":[{},{}]"#,
        followed(r#""eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6M30""#),
        entry(1, "acked", r#""n":1,"#, &taken),
        entry(2, "sent", r#""n":1,"#, &format!(",{answered}")),
        entry(3, "held", "", ""),
        entry(4, "ready", "", ""),
        act(1, "null", &accepted(1)),
        act(5, "null", &accepted(5)),
    );
    device("b1", "ep-1", 3, 1, &parts)
}

fn followed(cursor: &str) -> String {
    let (row, digest) = row("card0006", "Old task");
    format!(
        r#""confirmed":{{"self/probe":[{row}]}},
           "cursors":{{"self/probe":{{"cursor":{cursor},"booted":true,"digest":"{digest}"}}}}"#
    )
}

// A card as the server sent it, and the digest of a scope that holds it alone.
fn row(id: &str, title: &str) -> (String, Digest) {
    let row = format!(
        r#"{{"t":"card","id":"{id}","seq":1,"rc":1000,"ru":1000,"f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"]}}}}"#
    );
    let digest = Digest::ZERO.add_hash(RowHash::new(&Canonical::new(&json(&row))));
    (row, digest)
}

fn minted() -> (ReplicaId, EngineActor) {
    let actor = EngineActor::new(Actor::new("r_cccccccccccc").unwrap()).unwrap();
    (
        ReplicaId::new("rp_000000000000000000000000000000b2").unwrap(),
        actor,
    )
}

fn changes<'h>(host: &'h MemoryHost<'_>) -> Vec<&'h str> {
    host.changes().iter().map(Canonical::as_str).collect()
}

// The server may have numbered another device's writes under the old id: what it was sent is sent again under the new one, from one, and what it answered stands.
#[test]
fn a_replica_whose_id_is_another_devices_too_sends_again_what_it_had_sent() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&json(&johns()))).unwrap();

    let (replica, actor) = minted();
    let first_tab = starting_actor();
    let reidentify = StepCall::reidentify(first_tab, &[replica], &[actor]);
    let decided = host.decide_step(&reidentify, None).unwrap();

    let sent = entry(
        2,
        "sent",
        r#""n":1,"#,
        r#","n":1,"digest":"5204c96c125d25bc0ddeddcfae82f5c55bb4fa72bf7622f552748d12027c4a3f""#,
    );
    let renamed = johns()
        .replace("000000b1", "000000b2")
        .replace(r#""nextN":3"#, r#""nextN":1"#)
        .replace(r#""ackThrough":1"#, r#""ackThrough":0"#)
        .replace(&sent, &entry(2, "ready", "", ""));
    assert_eq!(
        json(host.query(&StepCall::device()).unwrap().as_str()),
        json(&renamed)
    );
    assert_eq!(
        changes(&host),
        [r#"{"ended":[],"entries":["g2/0"],"notices":[],"rows":[],"scopes":[]}"#]
    );
    assert_eq!(decided.instance().map(Instance::actor), Some(&actor));
}

// What an epoch answered is no proof in the next: the write it took is sent again, an act whose entry is gone can no longer be taken back, and each scope is read from its start over the rows a screen goes on showing.
#[test]
fn a_server_that_was_restored_is_sent_again_every_write_no_answer_of_its_epoch_covers() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&json(&johns()))).unwrap();

    let (replica, actor) = minted();
    let restored = json(r#"{"op":"epochChange","epoch":"ep-2"}"#);
    let first_tab = starting_actor();
    let epoch_change = StepCall::epoch_change(&restored, first_tab, &[replica], &[actor]);
    let decided = host.decide_step(&epoch_change, None).unwrap();

    let parts = format!(
        r#"{},"outbox":[{},{},{},{}],"journal":[{},{}]"#,
        followed("null"),
        entry(1, "ready", "", r#","writeTargets":[]"#),
        entry(2, "ready", "", ""),
        entry(3, "held", "", ""),
        entry(4, "ready", "", ""),
        act(1, r#""ep-1""#, r#""attempts":[]"#),
        act(5, r#""ep-1""#, r#""attempts":[],"unavailable":true"#),
    );
    assert_eq!(
        json(host.query(&StepCall::device()).unwrap().as_str()),
        json(&device("b2", "ep-2", 1, 0, &parts))
    );
    assert_eq!(
        changes(&host),
        [concat!(
            r#"{"ended":[],"entries":["g1/0","g2/0"],"notices":[],"rows":[],"#,
            r#""scopes":[{"records":[{"id":"card0001","t":"card"}],"scope":"self/probe"}]}"#
        )]
    );
    assert_eq!(decided.instance().map(Instance::actor), Some(&actor));
}

// An answer of the new epoch stands. What was read before the replica held any epoch is of the one it held, wherever the journal keeps a version; and what an entry draws in another scope is drawn again, though a cursor had covered it.
#[test]
fn an_answer_of_the_new_epoch_stands_and_a_version_of_no_epoch_is_of_the_one_before() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let digest = r#""digest":"5204c96c125d25bc0ddeddcfae82f5c55bb4fa72bf7622f552748d12027c4a3f""#;
    let answered =
        |n: u64, epoch: &str| format!(r#","n":{n},{digest},"resultSeq":3,"resultEpoch":"{epoch}""#);
    let drawn = |covered: &str| {
        format!(
            r#","predictions":[{{"scope":"self/probe","d":[{{"t":"card","id":"card0003","f":{{"title":["Drawn task","2000:0:r_aaaaaaaaaaaa"]}}}}]{covered}}}]"#
        )
    };
    let title = |card: &str| {
        format!(
            r#"{{"scope":"self/probe","t":"card","id":"{card}","slot":{{"kind":"field","name":"title"}}}}"#
        )
    };
    let journal = |epoch: &str| {
        let version = format!(
            r#"{{"kind":"accepted","epoch":{epoch},"version":{{"kind":"stamp","stamp":"1000:0:r_aaaaaaaaaaaa"}}}}"#
        );
        format!(
            r#""inverses":[{{"version":1,"requestId":"r1","sourceActId":"g1","inverseActId":"g9","state":"waiting","requestedAt":2000,
                 "localChanged":true,"slots":[{{"localId":"g9/0","commitOrder":9,"originScope":"self/probe","state":"waiting",
                 "recipe":{{"kind":"restore","command":"probe.restore",
                           "operations":[{{"kind":"field","target":{},"before":"Old title","reference":{version}}}]}}}}]}}],
               "cancellations":[{{"version":1,"inverseActId":"g8","cancelledActId":"g7","sourceEntries":[{{"localId":"g7/0","originScope":"self/probe"}}],
                 "units":[{{"kind":"field","ownerLocalId":"g7/0","target":{},"redoValue":"New title",
                           "restored":{version},"restoredValue":"Old title"}}]}}]"#,
            title("card0001"),
            title("card0004")
        )
    };

    let taken = answered(1, "ep-1") + &drawn(r#","resultSeq":3,"covered":true"#);
    let taken_since = entry(2, "acked", r#""n":2,"#, &answered(2, "ep-2"));
    let parts = format!(
        r#""outbox":[{},{taken_since}],{}"#,
        entry(1, "acked", r#""n":1,"#, &taken),
        journal("null")
    );
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&json(&device(
        "b1", "ep-1", 3, 2, &parts,
    ))))
    .unwrap();

    let (replica, actor) = minted();
    let restored = json(r#"{"op":"epochChange","epoch":"ep-2"}"#);
    let first_tab = starting_actor();
    host.request(&StepCall::epoch_change(
        &restored,
        first_tab,
        &[replica],
        &[actor],
    ))
    .unwrap();

    let again = drawn("") + r#","writeTargets":[]"#;
    let parts = format!(
        r#""outbox":[{},{taken_since}],{}"#,
        entry(1, "ready", "", &again),
        journal(r#""ep-1""#)
    );
    assert_eq!(
        json(host.query(&StepCall::device()).unwrap().as_str()),
        json(&device("b2", "ep-2", 1, 0, &parts))
    );
}
