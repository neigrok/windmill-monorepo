use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::errors::HostError;
use sync_conformance::ledger::{LEDGER, Standing};
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepHosts, StepRunner};
use sync_replica::door::Door;
use sync_replica::errors::Refusal;
use sync_replica::replica::Replica;

use crate::corpus_devices::{CorpusDevice, CorpusDevices};

// The runner's frame: it takes its host and gives each vector one of its own, seeded from the vector's device.
#[test]
fn each_step_vectors_device_is_seeded_and_read_back_by_a_host_of_the_calls_and_by_one_of_the_door()
{
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();

    // The device each vector of the library's corpus starts from, by where it stands.
    let corpora = CorpusDevices::all();
    let given = corpora[0].devices().iter().map(|device| (device.place(), device));
    let given: BTreeMap<&str, &CorpusDevice> = given.collect();

    let mut seeded = Vec::new();
    let mut named_active_by_no_state = Vec::new();
    for hosts in [&replica as &dyn StepHosts, &door] {
        let runner = StepRunner::new(hosts);

        let mut step_files = 0;
        let mut vectors = 0;
        for path in corpus.files().unwrap() {
            // A client's file that is not a pure family's is one of steps, run from its devices whether its vectors are claimed yet or wait.
            let standing = LEDGER.standing(&path);
            if !matches!(standing, Some(Standing::Pending | Standing::Stepped)) {
                continue;
            }
            let file = corpus.read(&path).unwrap();
            if file.vectors().unwrap().iter().any(|vector| vector.input().get("steps").is_none()) {
                continue;
            }
            step_files += 1;

            for (vector, read_back) in runner.seeded_devices(&file).unwrap() {
                let place = format!("sync/{} · {} · input", path.as_str(), vector.as_str());
                let device = given[place.as_str()];
                vectors += 1;
                if read_back == device.canonical() {
                    continue;
                }

                // A meta its type does not read gives no state to name an active replica by, so the device reads back naming none.
                assert_eq!(read_back, device.naming_none(), "{place}");
                named_active_by_no_state.push(place);
            }
        }

        seeded.push((step_files, vectors));
    }

    let a_meta_that_does_not_decode = "sync/refusal/undecodable.json · a replica's meta that does not decode stops the engine too · input";
    assert_eq!(seeded, [(31, 663), (31, 663)]);
    assert_eq!(
        named_active_by_no_state,
        [a_meta_that_does_not_decode, a_meta_that_does_not_decode]
    );
}

// A claim changes the figures here in the same change. Each kind of host runs what is claimed, and one that passed a vector over would fall behind the others unseen.
#[test]
fn every_claimed_vector_is_run_by_each_kind_of_host() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();

    let claimed = LEDGER.claimed_steps(&corpus).unwrap();
    let by_calls = LEDGER.step(&corpus, &replica).unwrap();
    let through_the_door = LEDGER.step(&corpus, &door).unwrap();

    let vectors: usize = claimed.values().map(BTreeSet::len).sum();
    assert_eq!((claimed.len(), vectors), (28, 500));
    assert_eq!(by_calls.answered(), claimed);
    assert_eq!(through_the_door.answered(), claimed);
}

// The corpus answers every throw alike, so a gesture refused for another reason than its vector's would pass. Each host says why each was, and both say the same.
#[test]
fn each_throw_of_a_claimed_vector_is_the_fault_its_vector_names() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let waiting = LEDGER.waiting().unwrap();

    // A host of the calls holds the library's own errors and a host of the door what frame 0 said. Both are told in the same words here.
    let refused =
        |code: &str, reason: Option<&str>, change: Option<usize>, segment: Option<usize>| {
            let change = change.map_or(String::new(), |change| format!(" at change {change}"));
            let segment = segment.map_or(String::new(), |segment| format!(" of segment {segment}"));
            format!(
                "{code}, {}{change}{segment}",
                reason.unwrap_or("with no reason")
            )
        };
    let unreadable = |frame: usize, fault: &str, place: Option<&str>| {
        format!(
            "unreadable frame {frame}, {fault} at {}",
            place.unwrap_or("no place")
        )
    };
    let why = |error: &HostError| match error {
        HostError::Refused(refusal) => {
            let malformed = match refusal {
                Refusal::Malformed(malformed) => Some(malformed),
                Refusal::StoreNotEmpty { .. }
                | Refusal::NotWritable
                | Refusal::ReplicaChanged
                | Refusal::SignedIn
                | Refusal::SignedOut
                | Refusal::SignOutOpen
                | Refusal::SignOutEnded
                | Refusal::NotDormant
                | Refusal::DeviceRowsDiffer
                | Refusal::Misanswered(_)
                | Refusal::UnreadAnswer => None,
            };
            let reason = malformed.map(|malformed| malformed.reason().name());
            refused(
                refusal.code(),
                reason,
                malformed.and_then(|malformed| malformed.change()),
                malformed.and_then(|malformed| malformed.segment()),
            )
        }
        HostError::DoorRefused {
            code,
            reason,
            change,
            segment,
        } => refused(code, reason.as_deref(), *change, *segment),
        HostError::Arguments(fault) => unreadable(0, fault.code(), fault.place()),
        HostError::DoorUnreadable {
            frame,
            fault,
            place,
        } => unreadable(*frame, fault, place.as_deref()),
        HostError::Corrupt(_)
        | HostError::ActRefused(_)
        | HostError::NothingNew(_)
        | HostError::LacksIds { .. }
        | HostError::LacksDraws { .. }
        | HostError::Answer(_)
        | HostError::DoorCorrupt { .. }
        | HostError::OutcomeUnread { .. } => {
            unreachable!("the runner keeps no such error as a throw")
        }
    };

    let hosts: [&dyn StepHosts; 2] = [&replica, &door];
    let thrown = hosts.map(|hosts| {
        let runner = StepRunner::new(hosts);
        let mut thrown = Vec::new();
        for path in corpus.files().unwrap() {
            if LEDGER.standing(&path) != Some(Standing::Stepped) {
                continue;
            }
            let file = corpus.read(&path).unwrap();
            let none = BTreeSet::new();
            let waits = waiting.get(&path).unwrap_or(&none);

            for stepped in runner.stepped(&file, waits).unwrap() {
                let reasons = stepped.thrown().iter().map(&why);
                thrown.extend(reasons.map(|why| format!("{} · {why}", stepped.vector().as_str())));
            }
        }
        thrown
    });

    // A throw is one of three things: a gesture the replica refuses as malformed, with the change it stands at, arguments its reader cannot read, at their place, or an account change the store's state refuses.
    let named = [
        "a later malformed segment rolls back earlier entries and local rows · unreadable frame 0, shape at args.changes.t",
        "supersede a gesture from another scope throws atomically · malformed, supersede-gesture",
        "supersede fails before a malformed replacement can remove source · unreadable frame 0, shape at args.changes.f",
        "bound-ready supersede is refused as a programming error · malformed, supersede-bound",
        "unknown anonymous supersede gesture throws atomically · malformed, supersede-gesture",
        "a predicted delete with a unknown serial field throws before any write or push · unreadable frame 0, shape at args.opts.predict.v",
        "a predicted delete with a zero serial throws before any write or push · unreadable frame 0, shape at args.opts.predict.v",
        "a prediction with a unknown serial field throws without writing its gesture or clock · unreadable frame 0, shape at args.opts.predict.v",
        "a prediction with a nonserial field throws without writing its gesture or clock · unreadable frame 0, shape at args.opts.predict.v",
        "a prediction with a zero serial throws without writing its gesture or clock · unreadable frame 0, shape at args.opts.predict.v",
        "a prediction with a negative serial throws without writing its gesture or clock · unreadable frame 0, shape at args.opts.predict.v",
        "a prediction with a fractional serial throws without writing its gesture or clock · unreadable frame 0, shape at args.opts.predict.v",
        "a prediction with a unsafe serial throws without writing its gesture or clock · unreadable frame 0, shape at args.opts.predict.v",
        "a prediction with a string serial throws without writing its gesture or clock · unreadable frame 0, shape at args.opts.predict.v",
        "a prediction with a null serial throws without writing its gesture or clock · unreadable frame 0, shape at args.opts.predict.v",
        "a predicted delete of an absent minted record throws atomically · malformed, absent",
        "a predicted put keeping absent keyed presence throws atomically · malformed, absent",
        "a predicted unsupported operation throws atomically · unreadable frame 0, shape at args.opts.predict.op",
        "a predicted delete of a lifeless record throws · unreadable frame 0, shape at args.opts.predict.op",
        "an update of a record absent from drawn throws · malformed, absent at change 0",
        "a delete of a record absent from drawn throws · malformed, absent at change 0",
        "a client change to a server-written field throws · unreadable frame 0, shape at args.changes.f",
        "a client change to a serial field throws · unreadable frame 0, shape at args.changes.f",
        "a revive with neither a drawn row nor a spent id throws · malformed, no-born at change 0",
        "an anchor absent from both views throws · malformed, anchor at change 0",
        "an anchored create of an id already in drawn checks its anchor before it is dropped: an absent anchor throws · malformed, anchor at change 0",
        "a value for the anchored field beside the anchor throws · unreadable frame 0, shape at args.changes.f",
        "a listed text field throws: a text merges and is never guarded · unreadable frame 0, shape at args.opts.guard",
        "a listed life throws · unreadable frame 0, shape at args.opts.guard",
        "a guard on a type another scope holds throws · unreadable frame 0, shape at args.opts.guard",
        "a listed field the type does not declare throws · unreadable frame 0, shape at args.opts.guard",
        "two changes that give one record two deltas throw: an intent changes a record at most once · malformed, twice at change 1",
        "an update writing the field a move of the same record places throws · unreadable frame 0, shape at args.changes.f",
        "a gestureId an outbox entry already carries throws · malformed, gesture-taken",
        "a gestureId a notice already carries throws: a too-large gesture's id is not reused · malformed, gesture-taken",
        "a gestureId a dormant replica's outbox entry carries throws: gesture ids are unique on the device · malformed, gesture-taken",
        "a change holding U+0000 throws, as the server would refuse it · malformed, nul at change 0",
        "a command argument holding U+0000 throws · malformed, nul",
        "an opts.gestureId holding U+0000 throws · malformed, nul",
        "U+0000 throws before the cap check: a gesture over the cap holding it throws rather than answering cap · malformed, nul at change 0",
        "a whole put that leaves out a client-written field throws · unreadable frame 0, shape at args.changes.f",
        "a removing put of a whole fact that names a field value throws: a removal carries its life alone · unreadable frame 0, shape at args.changes.f",
        "a delete of a whole fact that names a field value throws · unreadable frame 0, shape at args.changes.f",
        "a whole put carrying a text edit throws: a wholePut type has no text field · unreadable frame 0, shape at args.changes.x",
        "a device row whose key matches none of its product's rows throws · unreadable frame 0, shape at args.opts.local",
        "a throwing change leaves the gesture's earlier changes and the clock unwritten · malformed, absent at change 1",
        "a store bound to another account does not bind for the session: its sign-out comes first · signed-in, with no reason",
        "a cancel after the sign-in completed refuses and changes nothing · signed-in, with no reason",
        "no second sign-out opens over the first · sign-out-open, with no reason",
        "no sign-out opens on a replica that is not bound · signed-out, with no reason",
        "the finish of a sign-out a Cancel ended throws and changes nothing · sign-out-ended, with no reason",
        "no sign-in passes an open sign-out · sign-out-open, with no reason",
        "a sign-out step that names no holder does not finish the one another began · sign-out-open, with no reason",
        "a gap with missing epoch cannot reset the epoch or lose an acknowledged create and its pending delete · unread-answer, with no reason",
        "a gap with empty epoch cannot reset the epoch or lose an acknowledged create and its pending delete · unread-answer, with no reason",
        "a gap with non-string epoch cannot reset the epoch or lose an acknowledged create and its pending delete · unread-answer, with no reason",
        "a gap with negative time cannot reset the epoch or lose an acknowledged create and its pending delete · unread-answer, with no reason",
        "a gap with missing time cannot reset the epoch or lose an acknowledged create and its pending delete · unread-answer, with no reason",
        "a gap with unknown conflict cannot reset the epoch or lose an acknowledged create and its pending delete · unread-answer, with no reason",
        "a sprout whose step is not a string throws before any change · unreadable frame 0, shape at args.opts.cmd",
        "a predicted parent without its tree throws before any change · unreadable frame 0, shape at args.opts.predict.f",
        "a predicted parent naming no board id throws before any change · unreadable frame 0, shape at args.opts.predict.f",
        "invalid scoped prediction shape 0 leaves no partial entry · unreadable frame 0, shape at args.opts.scopedPredict",
        "invalid scoped prediction shape 1 leaves no partial entry · malformed, nul",
        "invalid continuation 0 changes neither offset nor ACK state · unread-answer, with no reason",
        "invalid continuation 5 changes neither offset nor ACK state · unread-answer, with no reason",
        "invalid continuation 2 changes neither offset nor ACK state · unread-answer, with no reason",
    ];
    let named: Vec<String> = named.iter().map(|named| named.to_string()).collect();
    assert_eq!(thrown, [named.clone(), named]);
}
