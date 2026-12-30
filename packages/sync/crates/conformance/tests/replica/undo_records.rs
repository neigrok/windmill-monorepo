use sync_core::id::ReplicaId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::errors::{BodyError, BodyFault};
use sync_replica::model::cancellation_receipt::CancellationReceipt;
use sync_replica::model::inverse_request::InverseRequest;
use sync_replica::model::reversible_act::ReversibleAct;
use sync_replica::store::key::{Handle, Table};

use crate::corpus_devices::CorpusDevices;

#[test]
fn every_undo_record_of_the_corpora_is_read_and_written_back_as_the_law_gives_it() {
    let mut acts = 0;
    let mut of_another_version = 0;
    let mut requests = 0;
    let mut receipts = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            for (handle, replica) in device.replicas() {
                let records =
                    |part: &str| replica.get(part).and_then(Json::as_array).unwrap_or_default();

                for act in records("journal") {
                    match ReversibleAct::new(handle.clone(), act) {
                        Ok(read) => {
                            assert_eq!(read.canonical(), Canonical::new(act), "{}", device.place());
                            acts += 1;
                        }
                        Err(refused) => {
                            let another_version = BodyFault::Version { read: 1 };
                            assert_eq!(
                                refused,
                                BodyError::new(Table::ReversibleAct, another_version),
                                "{}",
                                device.place()
                            );
                            of_another_version += 1;
                        }
                    }
                }

                for request in records("inverses") {
                    let read = InverseRequest::new(handle.clone(), request).unwrap();
                    assert_eq!(
                        read.canonical(),
                        Canonical::new(request),
                        "{}",
                        device.place()
                    );
                    requests += 1;
                }

                for receipt in records("cancellations") {
                    let read = CancellationReceipt::new(handle.clone(), receipt).unwrap();
                    assert_eq!(
                        read.canonical(),
                        Canonical::new(receipt),
                        "{}",
                        device.place()
                    );
                    receipts += 1;
                }
            }
        }
    }

    assert_eq!(acts, 204);
    assert_eq!(of_another_version, 2);
    assert_eq!(requests, 125);
    assert_eq!(receipts, 20);
}

// The corpora hold no record of the shapes below: each is written here by hand from the paragraph of the law its test names.

#[test]
fn a_slot_that_runs_a_products_inverse_command_is_read_and_written_as_the_law_gives_it() {
    let law = "engine.md §2.5, SlotRecipe of kind command, its evidence as §7.3 selects it";
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let request = br#"{"version":1,"requestId":"g2","sourceActId":"g1","inverseActId":"g3","state":"materialized",
        "requestedAt":3000,
        "slots":[{"localId":"g3/0","commitOrder":2,"originScope":"self/probe","state":"materialized",
            "recipe":{"kind":"command","command":"probe.uncapture","input":{"card":"cardAAAA0001"},
                "evidence":{
                    "ownedFields":[{"scope":"self/probe","t":"card","id":"cardAAAA0001","slot":{"kind":"field","name":"title"}}],
                    "unchangedCreatedRecords":[{"scope":"tree/b_00000001","t":"tag","id":"oak"}],
                    "unchangedCreatedScopes":["tree/b_00000001"]}}}]}"#;
    let request = Json::parse(request).unwrap();

    let read = InverseRequest::new(handle, &request).unwrap();

    assert_eq!(read.canonical(), Canonical::new(&request), "{law}");
}

#[test]
fn a_reference_of_each_kind_the_corpora_do_not_hold_is_read_and_written_as_the_law_gives_it() {
    let law = "engine.md §2.5, VersionReference of kinds pending, unbound and fieldAbsent, and an accepted text";
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let title = r#"{"scope":"self/probe","t":"card","id":"cardAAAA0001","slot":{"kind":"field","name":"title"}}"#;
    let body = r#"{"scope":"self/probe","t":"card","id":"cardAAAA0001","slot":{"kind":"text","name":"body"}}"#;
    let request = format!(
        r#"{{"version":1,"requestId":"g2","sourceActId":"g1","inverseActId":"g3","state":"waiting","requestedAt":3000,
            "slots":[{{"localId":"g3/0","commitOrder":2,"originScope":"self/probe","state":"waiting",
                "recipe":{{"kind":"restore","command":"probe.restore","operations":[
                    {{"kind":"field","target":{title},"before":"Original title",
                      "reference":{{"kind":"pending","localId":"g1/0","target":{title}}}}},
                    {{"kind":"field","target":{title},"before":"Original title","reference":{{"kind":"unbound"}}}},
                    {{"kind":"field","target":{title},"before":"Original title",
                      "reference":{{"kind":"fieldAbsent","epoch":"ep-1","recordBirth":null}}}},
                    {{"kind":"field","target":{body},"before":"First draft",
                      "reference":{{"kind":"fieldAbsent","epoch":null,"recordBirth":
                          {{"kind":"accepted","epoch":"ep-1","version":{{"kind":"text","revision":3}}}}}}}}]}}}}]}}"#
    );
    let request = Json::parse(request.as_bytes()).unwrap();

    let read = InverseRequest::new(handle, &request).unwrap();

    assert_eq!(read.canonical(), Canonical::new(&request), "{law}");
}

#[test]
fn a_recipes_target_whose_default_is_null_keeps_it_as_a_value_and_one_without_keeps_none() {
    let law = "engine.md §7.3 Undo of an act, an unset slot takes the target's defaultValue, and null is a value";
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let title = r#"{"scope":"self/probe","t":"card","id":"cardAAAA0001","slot":{"kind":"field","name":"title"}}"#;
    let act = format!(
        r#"{{"version":1,"actId":"g1","retained":true,
            "sourceEntries":[{{"localId":"g1/0","originScope":"self/probe",
                "recipes":[{{"kind":"fields","restoreCommand":"probe.restore","targets":[
                    {{"target":{title},"defaultValue":null}},
                    {{"target":{title}}}]}}],
                "preimages":[],"written":[],"attempts":[]}}]}}"#
    );
    let act = Json::parse(act.as_bytes()).unwrap();

    let read = ReversibleAct::new(handle, &act).unwrap();

    assert_eq!(read.canonical(), Canonical::new(&act), "{law}");
}

#[test]
fn a_result_no_transaction_stores_is_still_read_by_the_type_the_api_answers_with() {
    let law = "engine.md §2.5, InverseRequest.result, of the kinds pending and unavailable that §7.3 readInverseResult answers";
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let request = |result: &str| {
        let request = format!(
            r#"{{"version":1,"requestId":"g2","sourceActId":"g1","inverseActId":"g3","state":"waiting",
                "requestedAt":3000,"slots":[],"result":{result}}}"#
        );
        Json::parse(request.as_bytes()).unwrap()
    };
    let pending =
        request(r#"{"kind":"pending","requestId":"g2","inverseActId":"g3","localChanged":true}"#);
    let unavailable =
        request(r#"{"kind":"unavailable","requestId":null,"reason":"product-redo-required"}"#);
    let of_no_kind = request(r#"{"kind":"postponed","requestId":"g2"}"#);

    let read_pending = InverseRequest::new(handle.clone(), &pending).unwrap();
    let read_unavailable = InverseRequest::new(handle.clone(), &unavailable).unwrap();
    let refused = InverseRequest::new(handle, &of_no_kind).unwrap_err();

    assert_eq!(read_pending.canonical(), Canonical::new(&pending), "{law}");
    assert_eq!(
        read_unavailable.canonical(),
        Canonical::new(&unavailable),
        "{law}"
    );
    let no_kind = BodyFault::NotA {
        member: "kind",
        expected: "cancelled, pending, settled or unavailable",
    };
    assert_eq!(refused, BodyError::new(Table::InverseRequest, no_kind));
}

#[test]
fn a_cancellation_its_product_released_keeps_retained_false_and_reads_no_other_value_of_it() {
    let law = "engine.md §2.5, CancellationReceipt.retained, a unit without restoredValue, and the texts of redoValues";
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let receipt = |retained: &str| {
        let receipt = format!(
            r#"{{"version":1,"inverseActId":"g5","cancelledActId":"g4",{retained}
                "sourceEntries":[{{"localId":"g4/0","originScope":"self/probe","command":true}}],
                "units":[
                    {{"kind":"field","ownerLocalId":"g4/0","redoValue":"Small task","restored":{{"kind":"unbound"}},
                      "target":{{"scope":"self/probe","t":"card","id":"cardAAAA0001","slot":{{"kind":"life"}}}}}},
                    {{"kind":"createdRecord","ownerLocalId":"g4/0","record":{{"scope":"self/probe","t":"card","id":"cardAAAA0002"}},
                      "redoValues":{{"f":{{"title":"Big task"}},"x":{{"body":"First draft"}}}},
                      "restored":{{"kind":"recordAbsent","epoch":null}}}}]}}"#
        );
        Json::parse(receipt.as_bytes()).unwrap()
    };
    let released = receipt(r#""retained":false,"#);
    let retained_in_words = receipt(r#""retained":true,"#);

    let read = CancellationReceipt::new(handle.clone(), &released).unwrap();
    let refused = CancellationReceipt::new(handle, &retained_in_words).unwrap_err();

    assert_eq!(read.canonical(), Canonical::new(&released), "{law}");
    let only_false = BodyFault::NotA {
        member: "retained",
        expected: "false, the only value it holds",
    };
    assert_eq!(
        refused,
        BodyError::new(Table::CancellationReceipt, only_false)
    );
}
