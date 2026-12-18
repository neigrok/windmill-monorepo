use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, CorpusFile, Document};
use sync_conformance::families::admit::{AdmitVector, admitted};
use sync_conformance::names::CorpusPath;
use sync_conformance::stores::InMemory;
use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::support::RailsAdmission;

// `update_kind`'s repaint through `roadmap.recolourKind`: a step dead at the recolouring comes back in the new hue.
#[tokio::test]
async fn a_step_dead_when_its_kind_was_recoloured_comes_back_under_the_kind() {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/roadmap/sync/corpus"
    );
    let rails = Corpus::new(PathBuf::from(root)).read(&CorpusPath::new("admit.json")).unwrap();
    let recolour = rails
        .vectors()
        .unwrap()
        .iter()
        .find(|vector| vector.name().as_str().starts_with("recolourKind writes the kind's hue"))
        .unwrap();

    let recolouring = AdmitVector::new(&rails, recolour).unwrap();
    let recoloured = admitted(&RailsAdmission, &recolouring, recolour, &InMemory).await;

    let state = Canonical::new(recoloured.get("state").unwrap());
    let revival = format!(
        r#"[{{"name": "the dead wearer revived", "expect": {{}}, "input": {{
            "state": {},
            "origin": {{"kind": "replica", "account": "A", "replica": "rp_0000000000000000000000000000000a", "n": 1}},
            "intent": {{"scope": "tree/t_0000000000000001", "d": [
                {{"t": "node", "id": "macros", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", "20000:0:r_aaaaaaaaaaaa"]}}
            ]}},
            "serverNow": 20000
        }}}}]"#,
        state.as_str()
    );
    let path = CorpusPath::new("revival.json");
    let file = CorpusFile::new(
        path.clone(),
        Document::new(&path, revival.as_bytes()).unwrap(),
    );
    let revive = &file.vectors().unwrap()[0];

    let reviving = AdmitVector::new(&file, revive).unwrap();
    let revived = admitted(&RailsAdmission, &reviving, revive, &InMemory).await;

    let steps = revived
        .get("state")
        .and_then(|state| state.get("rows"))
        .and_then(|rows| rows.get("tree:t_0000000000000001"))
        .and_then(Json::as_array)
        .unwrap();
    let macros = steps.iter().find(|row| row.get("id").and_then(Json::as_str) == Some("macros"));

    assert_eq!(
        revived.get("result").map(|result| Canonical::new(result).as_str().to_owned()),
        Some(r#"{"s":"ok","seq":6}"#.to_owned())
    );
    assert_eq!(
        Canonical::new(macros.unwrap()).as_str(),
        r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"branch":["t_0000000000000005","2500:0:srv"],"color":["sky","10000:0:srv"],"label":["macros","1000:0:r_aaaaaaaaaaaa"],"ord":["a2","1000:0:r_aaaaaaaaaaaa"]},"id":"macros","life":["alive","20000:0:r_aaaaaaaaaaaa"],"rc":400,"ru":20000,"seq":6,"t":"node"}"#
    );
}
