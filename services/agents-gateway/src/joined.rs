use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use service_mcp::protocol_version::ProtocolVersion;

use crate::products::Product;

// What a service told of itself: of the three members it holds the one it was asked for. What it lists stays the text it came as, since parsed it takes many times that.
#[derive(Debug, Default, Deserialize)]
pub struct Told {
    instructions: Option<String>,
    #[serde(default)]
    tools: Vec<Box<RawValue>>,
    #[serde(default)]
    resources: Vec<Box<RawValue>>,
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

// What a tool or a document is called by, as its service lists it.
#[derive(Default, Deserialize)]
struct ListedIn {
    name: Option<Value>,
    uri: Option<Value>,
}

impl ListedIn {
    fn new(listed: &RawValue) -> Self {
        serde_json::from_str(listed.get()).unwrap_or_default()
    }
}

// What a request is answered with: the gateway's own words, or what the services list.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Reply {
    Said(Value),
    Tools { tools: Vec<Box<RawValue>> },
    Documents { resources: Vec<Box<RawValue>> },
}

impl Reply {
    // A result that says it is an error, which is how a call is refused.
    pub fn is_refusal(&self) -> bool {
        match self {
            Self::Said(said) => said["isError"] == true,
            Self::Tools { .. } | Self::Documents { .. } => false,
        }
    }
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
    pub fn introduction(self, version: ProtocolVersion) -> Reply {
        let mut instructions = vec![Self::INSTRUCTIONS.to_owned()];
        for (product, told) in self.0 {
            match told {
                Some(told) => instructions.extend(told.instructions),
                None => instructions.push(format!(
                    "{} did not answer as you connected, so its tools may be missing. To have them, ask the person \
                     to reconnect Windmill.",
                    product.title()
                )),
            }
        }

        Reply::Said(json!({
            "capabilities": {
                "resources": {"listChanged": false, "subscribe": false},
                "tools": {"listChanged": false},
            },
            "instructions": instructions.join("\n\n"),
            "protocolVersion": version.name(),
            "serverInfo": {"name": Self::NAME, "version": env!("CARGO_PKG_VERSION")},
        }))
    }

    // A tool whose name does not open with its product's is left out: a call of it would find no service.
    pub fn tools(self) -> Reply {
        let mut tools = Vec::new();
        for (product, told) in self.0 {
            for tool in told.unwrap_or_default().tools {
                let name = ListedIn::new(&tool).name;
                let name = name.as_ref().and_then(Value::as_str);
                match name.is_some_and(|name| product.owns_tool(name)) {
                    true => tools.push(tool),
                    false => Self::report_stray(product, name),
                }
            }
        }

        Reply::Tools { tools }
    }

    pub fn documents(self) -> Reply {
        let mut resources = Vec::new();
        for (product, told) in self.0 {
            for document in told.unwrap_or_default().resources {
                let uri = ListedIn::new(&document).uri;
                let uri = uri.as_ref().and_then(Value::as_str);
                match uri.is_some_and(|uri| product.owns_document(uri)) {
                    true => resources.push(document),
                    false => Self::report_stray(product, uri),
                }
            }
        }

        Reply::Documents { resources }
    }

    // A service lists what its code names, so the name holds no person's words.
    pub fn report_stray(product: &Product, listed: Option<&str>) {
        tracing::error!(
            operation = "gateway.mcp.stray",
            product = product.name(),
            listed,
            "what a service lists is left out: its name does not open with its product's"
        );
    }
}

#[cfg(test)]
mod tests {
    use service_process::telemetry::CapturedLines;

    use super::*;

    fn product(name: &str) -> Product {
        Product::new(name, format!("{name}-internal:8081"))
    }

    // What the services answered to one question, joined.
    fn joined<'a>(products: &'a [Product], answers: &[Option<Value>]) -> Joined<'a> {
        let told = answers.iter().map(|answer| Told::new(answer.as_ref()?.to_string().as_bytes()));
        Joined::new(products, told.collect())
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

        let answers = [Some(garden), Some(orchard)];
        let introduction = joined(&products, &answers).introduction(ProtocolVersion::V2025_03_26);
        let tools = joined(&products, &answers).tools();
        let documents = joined(&products, &answers).documents();

        assert_eq!(
            json!(introduction),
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
            json!(tools),
            json!({"tools": [
                {"name": "garden_dig"},
                {"name": "garden_list_beds"},
                {"name": "orchard_pick"},
            ]})
        );
        assert_eq!(
            json!(documents),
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

        let answers = [None, Some(orchard)];
        let silent = [
            joined(&products, &answers).is_silent(),
            joined(&products, &[None, None]).is_silent(),
        ];
        let introduction = joined(&products, &answers).introduction(ProtocolVersion::V2025_06_18);
        let tools = joined(&products, &answers).tools();

        assert_eq!(
            json!(introduction)["instructions"],
            "Windmill is one account for self-growth products, and each tool's name opens with the product it belongs \
             to.\n\nGarden did not answer as you connected, so its tools may be missing. To have them, ask the person \
             to reconnect Windmill.\n\nOrchard: pick in the morning."
        );
        assert_eq!(json!(tools), json!({"tools": [{"name": "orchard_pick"}]}));
        assert_eq!(silent, [false, true]);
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

        let answers = [Some(garden)];
        let tools = joined(&products, &answers).tools();
        let documents = joined(&products, &answers).documents();

        assert_eq!(json!(tools), json!({"tools": [{"name": "garden_dig"}]}));
        assert_eq!(json!(documents), json!({"resources": []}));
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
