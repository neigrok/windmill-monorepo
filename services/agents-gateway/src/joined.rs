use serde::Deserialize;
use serde_json::{Value, json};
use service_mcp::protocol_version::ProtocolVersion;

use crate::products::Product;

// What a service told of itself: of the three members it holds the one it was asked for.
#[derive(Debug, Default, Deserialize)]
pub struct Told {
    instructions: Option<String>,
    #[serde(default)]
    tools: Vec<Value>,
    #[serde(default)]
    resources: Vec<Value>,
}

impl Told {
    // None where the service's answer holds no such result.
    pub fn new(answer: &[u8]) -> Option<Self> {
        let answer: AnswerIn = serde_json::from_slice(answer).ok()?;
        Some(answer.result)
    }
}

#[derive(Deserialize)]
struct AnswerIn {
    result: Told,
}

// What the services told, each beside its product in the order of the list, none where one did not answer.
#[derive(Debug)]
pub struct Joined<'a>(Vec<(&'a Product, Option<Told>)>);

impl<'a> Joined<'a> {
    pub const NAME: &'static str = "windmill";
    pub const INSTRUCTIONS: &'static str = "Windmill is one account for self-growth products, and each tool's name \
                                            opens with the product it belongs to.";

    pub fn new(products: &'a [Product], told: Vec<Option<Told>>) -> Self {
        Self(products.iter().zip(told).collect())
    }

    pub fn is_silent(&self) -> bool {
        self.0.iter().all(|(_, told)| told.is_none())
    }

    // The model reads what is missing here, since no list has a place to say it.
    pub fn introduction(&self, version: ProtocolVersion) -> Value {
        let mut instructions = vec![Self::INSTRUCTIONS.to_owned()];
        for (product, told) in &self.0 {
            match told {
                Some(told) => instructions.extend(told.instructions.clone()),
                None => instructions.push(format!(
                    "{} did not answer as you connected, so its tools may be missing. To have them, ask the person \
                     to reconnect Windmill.",
                    product.title()
                )),
            }
        }

        json!({
            "capabilities": {
                "resources": {"listChanged": false, "subscribe": false},
                "tools": {"listChanged": false},
            },
            "instructions": instructions.join("\n\n"),
            "protocolVersion": version.name(),
            "serverInfo": {"name": Self::NAME, "version": env!("CARGO_PKG_VERSION")},
        })
    }

    // A tool whose name does not open with its product's is left out: a call of it would find no service.
    pub fn tools(&self) -> Value {
        let mut listed = Vec::new();
        for (product, told) in &self.0 {
            for tool in told.iter().flat_map(|told| &told.tools) {
                match tool["name"].as_str().is_some_and(|name| product.owns_tool(name)) {
                    true => listed.push(tool),
                    false => Self::report_stray(product, &tool["name"]),
                }
            }
        }

        json!({"tools": listed})
    }

    pub fn documents(&self) -> Value {
        let mut listed = Vec::new();
        for (product, told) in &self.0 {
            for document in told.iter().flat_map(|told| &told.resources) {
                match document["uri"].as_str().is_some_and(|uri| product.owns_document(uri)) {
                    true => listed.push(document),
                    false => Self::report_stray(product, &document["uri"]),
                }
            }
        }

        json!({"resources": listed})
    }

    // A service lists what its code names, so the name holds no person's words.
    pub fn report_stray(product: &Product, listed: &Value) {
        tracing::error!(
            operation = "gateway.mcp.stray",
            product = product.name(),
            listed = listed.as_str(),
            "what a service lists is left out: its name does not open with its product's"
        );
    }
}

#[cfg(test)]
mod tests {
    use service_process::telemetry::CapturedLines;
    use url::Url;

    use super::*;

    fn product(name: &str) -> Product {
        let service = Url::parse("http://internal:8081").unwrap();
        Product::new(name, &service)
    }

    #[test]
    fn what_the_services_tell_is_joined_in_the_order_of_the_list() {
        let products = [product("garden"), product("orchard")];
        let garden = json!({"result": {
            "instructions": "Garden: water at dusk.",
            "tools": [{"name": "garden_dig"}, {"name": "garden_list_beds"}],
            "resources": [{"uri": "windmill://garden/almanac"}],
        }});
        let orchard = json!({"result": {
            "tools": [{"name": "orchard_pick"}],
            "resources": [],
        }});

        let told = [garden, orchard].map(|answer| Told::new(answer.to_string().as_bytes()));
        let joined = Joined::new(&products, told.into());

        assert_eq!(
            joined.introduction(ProtocolVersion::V2025_03_26),
            json!({
                "capabilities": {
                    "resources": {"listChanged": false, "subscribe": false},
                    "tools": {"listChanged": false},
                },
                "instructions": "Windmill is one account for self-growth products, and each tool's name opens with \
                                 the product it belongs to.\n\nGarden: water at dusk.",
                "protocolVersion": "2025-03-26",
                "serverInfo": {"name": "windmill", "version": "1.0.0"},
            })
        );
        assert_eq!(
            joined.tools(),
            json!({"tools": [
                {"name": "garden_dig"},
                {"name": "garden_list_beds"},
                {"name": "orchard_pick"},
            ]})
        );
        assert_eq!(
            joined.documents(),
            json!({"resources": [{"uri": "windmill://garden/almanac"}]})
        );
    }

    #[test]
    fn a_product_that_did_not_answer_is_named_to_the_model_and_the_others_are_listed() {
        let products = [product("garden"), product("orchard")];
        let orchard = json!({"result": {
            "instructions": "Orchard: pick in the morning.",
            "tools": [{"name": "orchard_pick"}],
        }});

        let told = vec![None, Told::new(orchard.to_string().as_bytes())];
        let joined = Joined::new(&products, told);
        let nobody = Joined::new(&products, vec![None, None]);

        assert_eq!(
            joined.introduction(ProtocolVersion::V2025_06_18)["instructions"],
            "Windmill is one account for self-growth products, and each tool's name opens with the product it belongs \
             to.\n\nGarden did not answer as you connected, so its tools may be missing. To have them, ask the person \
             to reconnect Windmill.\n\nOrchard: pick in the morning."
        );
        assert_eq!(joined.tools(), json!({"tools": [{"name": "orchard_pick"}]}));
        assert_eq!([joined.is_silent(), nobody.is_silent()], [false, true]);
    }

    #[test]
    fn what_breaks_its_products_promise_is_left_out_and_reported() {
        let products = [product("garden")];
        let garden = json!({"result": {
            "tools": [{"name": "garden_dig"}, {"name": "orchard_pick"}, {}],
            "resources": [{"uri": "windmill://almanac"}],
        }});
        let captured = CapturedLines::new();
        let _capturing = captured.install();

        let told = vec![Told::new(garden.to_string().as_bytes())];
        let joined = Joined::new(&products, told);

        assert_eq!(joined.tools(), json!({"tools": [{"name": "garden_dig"}]}));
        assert_eq!(joined.documents(), json!({"resources": []}));
        let lines = captured.lines();
        let reported: Vec<(Value, Value)> = lines
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .map(|line| (line["level"].clone(), line["listed"].clone()))
            .collect();
        assert_eq!(
            reported,
            [
                (json!("ERROR"), json!("orchard_pick")),
                (json!("ERROR"), Value::Null),
                (json!("ERROR"), json!("windmill://almanac")),
            ]
        );
    }

    #[test]
    fn an_answer_with_no_result_of_the_kind_tells_nothing() {
        let answers = [
            r#"{"id":1,"error":{"code":-32601,"message":"unknown method: tools/list"}}"#,
            r#"{"id":1,"result":{"tools":"garden_dig"}}"#,
            "<html>",
        ];

        let told = answers.map(|answer| Told::new(answer.as_bytes()).is_some());

        assert_eq!(told, [false, false, false]);
    }
}
