use std::error::Error;
use std::fmt;

use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

// A product's shared catalog as a phone carries it: the abilities that Coach may have, and of each what a turn is built from. The product's build cuts it, so nobody writes it by hand.
pub struct PhoneCatalog(Json);

// The shared file does not have the shape of a catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogFault;

impl fmt::Display for CatalogFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the shared catalog holds no list of abilities, or one of them does not say whether Coach may have it")
    }
}

impl Error for CatalogFault {}

impl PhoneCatalog {
    // The rest of what an ability states is for the services and for the other apps.
    const MEMBERS: [&'static str; 8] = [
        "agent",
        "class",
        "declared",
        "description",
        "input",
        "name",
        "seats",
        "strict",
    ];

    pub fn new(shared: &str) -> Result<PhoneCatalog, CatalogFault> {
        let shared = Json::parse(shared.as_bytes()).map_err(|_| CatalogFault)?;
        let stated = shared.get("abilities").and_then(Json::as_array).ok_or(CatalogFault)?;

        let mut abilities = Vec::new();
        for ability in stated {
            let agent = ability.get("agent").and_then(Json::as_str).ok_or(CatalogFault)?;
            if agent == "withheld" {
                continue;
            }

            let mut kept = ObjectBuilder::new();
            for name in PhoneCatalog::MEMBERS {
                if let Some(value) = ability.get(name) {
                    kept = kept.json(name, value.clone());
                }
            }
            abilities.push(kept.object());
        }

        let abilities = Json::Array(abilities.into());
        Ok(PhoneCatalog(
            ObjectBuilder::new().json("abilities", abilities).object(),
        ))
    }

    pub fn text(&self) -> String {
        Canonical::new(&self.0).into_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_coach_may_not_have_and_what_no_phone_reads_is_cut() {
        let shared = r#"{
            "catalog": "catalog/1",
            "abilities": [
                { "name": "write", "description": "Write.", "input": { "type": "object" }, "result": { "maxBytes": 10 }, "class": "add", "agent": "runs", "seats": "any", "strict": true, "phrase": "Wrote", "ui": "write" },
                { "name": "erase", "description": "Erase.", "input": {}, "class": "remove", "agent": "withheld", "seats": "any", "strict": true },
                { "name": "read", "declared": false, "description": "Read.", "input": {}, "class": "read", "agent": "runs", "seats": "bound", "strict": false }
            ]
        }"#;

        assert_eq!(
            PhoneCatalog::new(shared).unwrap().text(),
            r#"{"abilities":[{"agent":"runs","class":"add","description":"Write.","input":{"type":"object"},"name":"write","seats":"any","strict":true},{"agent":"runs","class":"read","declared":false,"description":"Read.","input":{},"name":"read","seats":"bound","strict":false}]}"#
        );
    }

    #[test]
    fn a_file_of_another_shape_is_not_cut() {
        let unmarked = r#"{"abilities":[{"name":"write"}]}"#;
        let faults = ["[", "{}", unmarked].map(|shared| PhoneCatalog::new(shared).err());

        assert_eq!(faults, [Some(CatalogFault); 3]);
    }
}
