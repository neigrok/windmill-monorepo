use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::json::{Json, Object};
use sync_probe::binding::ProbeBinding;
use sync_server::actions::hello::Hello;
use sync_server::envelope::Received;

use crate::recorded::Log;
use crate::{body, johns_phone, recorded_store};

#[test]
fn a_hello_reads_one_snapshot_tallies_visible_records_of_each_product_and_names_the_composition_from_version_17()
 {
    let state = r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
        "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 3,
            "counters": {"card": 3}, "digest": "00000000000000000000000000000000000000000000000000000000000000aa"},
          "acct:John Doe/notes": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1,
            "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000bb"}},
        "rows": {"acct:John Doe/notes": [
            {"t": "note", "id": "note0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
             "f": {"title": ["Big note", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}],
          "acct:John Doe/probe": [
            {"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
             "f": {"title": ["Big task", "3000:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1000, "ru": 3000},
            {"t": "card", "id": "card0002", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa",
             "f": {"title": ["Small task", "2000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 2000, "ru": 2000},
            {"t": "card", "id": "card0003", "life": ["dead", "4000:0:r_aaaaaaaaaaaa"], "born": "1500:0:r_aaaaaaaaaaaa",
             "seq": 3, "rc": 1500, "ru": 4000}]}}"#;
    let probe = Json::parse(ProbeBinding::REGISTRY).unwrap();
    let at_version = |version: &str, min_version: &str| {
        let mut members: BTreeMap<Box<str>, Json> =
            probe.as_object().unwrap().members().iter().cloned().collect();
        members.insert("version".into(), Json::parse(version.as_bytes()).unwrap());
        members.insert(
            "minVersion".into(),
            Json::parse(min_version.as_bytes()).unwrap(),
        );
        let mut products: BTreeMap<Box<str>, Json> =
            members["products"].as_object().unwrap().members().iter().cloned().collect();
        products.insert(
            "notes".into(),
            Json::parse(br#"{"surfaces": ["web"]}"#).unwrap(),
        );
        members.insert("products".into(), Json::Object(Object::new(products)));
        let note = br#"{"type": "note", "scope": "product:notes", "identity": "minted", "idSpace": "global",
            "idPattern": "^[a-z0-9]{8}$", "mint": {"prefix": "", "alphabet": "0123456789abcdef", "length": 8},
            "life": true, "revivable": false, "deadRows": "spent", "origins": ["replica", "server"],
            "fields": {"title": {"kind": "lww", "writer": "client", "unit": "chars", "max": 12,
                                 "domain": {"type": "string"}}}}"#;
        let mut types = members["types"].as_array().unwrap().to_vec();
        types.push(Json::parse(note).unwrap());
        members.insert("types".into(), Json::Array(types.into()));
        Arc::new(Registry::load(&Json::Object(Object::new(members))).unwrap())
    };
    let credentials = johns_phone().unwrap();
    let headers = [("Authorization", b"Bearer john-phone".as_slice())];

    let mut answered = Vec::new();
    for (version, min_version) in [("16", "2"), ("17", "17")] {
        let registry = at_version(version, min_version);
        let log = Arc::new(Log::default());
        let store = recorded_store(state, &registry, &log).unwrap();
        let received = Received::new(Some(version), &headers, &[]);

        let hello = Hello::new(&store, &credentials);
        let answer =
            log.record_run(hello.run(&received, EpochMs::new(1_000_000).unwrap())).unwrap();
        answered.push((answer.status().get(), body(&answer).unwrap(), log.events()));
    }

    let calls = [
        "open",
        "find_epoch",
        "find_account_state",
        "holds_visible",
        "tally_visible",
        "holds_visible",
        "close",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(
        answered,
        [
            (
                200,
                Json::parse(
                    br#"{"as": "John Doe", "epoch": "Epoch one", "schema": 16, "minSchema": 2, "serverTime": 1000000,
                        "holdsRecords": {"notes": false, "probe": true}, "holdings": {"probe": {"count": 2, "lastWrittenAt": 3000}}}"#
                )
                .unwrap(),
                calls.clone(),
            ),
            (
                200,
                Json::parse(
                    br#"{"as": "John Doe", "composition": "probe", "epoch": "Epoch one", "schema": 17, "minSchema": 17,
                        "serverTime": 1000000, "holdsRecords": {"notes": false, "probe": true},
                        "holdings": {"probe": {"count": 2, "lastWrittenAt": 3000}}}"#
                )
                .unwrap(),
                calls,
            ),
        ]
    );
}
