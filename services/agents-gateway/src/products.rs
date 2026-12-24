use service_process::environment::Variables;

use crate::errors::ConfigError;

// A product whose service answers agents: the name its tools and documents open with, and where the service is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Product {
    name: String,
    authority: String,
}

impl Product {
    // Where every product's service answers MCP, on its internal listener.
    pub const ENDPOINT: &str = "/mcp";

    pub fn new(name: &str, authority: String) -> Self {
        Self {
            name: name.to_owned(),
            authority,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    // As a person calls it: `garden` is Garden.
    pub fn title(&self) -> String {
        let (first, rest) = self.name.split_at(1);
        format!("{}{rest}", first.to_ascii_uppercase())
    }

    // The host and the port of its service, such as `garden-internal:8081`.
    pub fn authority(&self) -> &str {
        &self.authority
    }

    // `garden_list_beds` is garden's.
    pub fn owns_tool(&self, tool: &str) -> bool {
        tool.strip_prefix(&self.name).is_some_and(|rest| rest.starts_with('_'))
    }

    // `windmill://garden/almanac` is garden's.
    pub fn owns_document(&self, uri: &str) -> bool {
        let path = uri.strip_prefix("windmill://").and_then(|path| path.strip_prefix(&self.name));
        path.is_some_and(|rest| rest.starts_with('/'))
    }
}

// Every product behind the gateway, in the order its lists are joined in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Products(Vec<Product>);

impl Products {
    pub const VARIABLE: &str = "AGENTS_GATEWAY_SERVICES";

    // Read as `garden=http://garden-internal:8081,orchard=http://orchard-internal:8083`.
    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let mut products: Vec<Product> = Vec::new();
        for entry in variables.required(Self::VARIABLE)?.split(',') {
            let (name, url) = entry.trim().split_once('=').ok_or(ConfigError::NotServices)?;
            let is_name = !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_lowercase());
            if !is_name {
                return Err(ConfigError::NotServices);
            }
            if products.iter().any(|product| product.name == name) {
                return Err(ConfigError::NamedTwice(name.to_owned()));
            }
            let service = Variables::parsed_service_url(Self::VARIABLE, url)?;
            let ("http", Some(host), Some(port)) = (
                service.scheme(),
                service.host_str(),
                service.port_or_known_default(),
            ) else {
                return Err(ConfigError::NotServices);
            };
            products.push(Product::new(name, format!("{host}:{port}")));
        }

        Ok(Self(products))
    }

    pub fn all(&self) -> &[Product] {
        &self.0
    }

    pub fn owner_of_tool(&self, tool: &str) -> Option<&Product> {
        self.0.iter().find(|product| product.owns_tool(tool))
    }

    pub fn owner_of_document(&self, uri: &str) -> Option<&Product> {
        self.0.iter().find(|product| product.owns_document(uri))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn products(services: &str) -> Result<Products, ConfigError> {
        let variables = BTreeMap::from([(Products::VARIABLE.into(), services.into())]);
        Products::new(&Variables::new(variables))
    }

    #[test]
    fn a_name_opens_with_its_products_and_with_no_other_that_begins_alike() {
        let products =
            products("garden=http://garden-internal:8081, gardens=http://gardens-internal")
                .unwrap();

        let tools = [
            "garden_list_beds",
            "gardens_list",
            "garden",
            "orchard_pick",
            "_garden_dig",
        ];
        let tools = tools.map(|tool| products.owner_of_tool(tool).map(Product::title));
        let documents = [
            "windmill://garden/almanac",
            "windmill://gardens/map",
            "windmill://garden",
            "garden/almanac",
        ];
        let documents = documents.map(|uri| products.owner_of_document(uri).map(Product::name));
        let authorities: Vec<&str> = products.all().iter().map(Product::authority).collect();

        let [garden, gardens] = ["Garden", "Gardens"].map(|title| Some(title.to_owned()));
        assert_eq!(tools, [garden, gardens, None, None, None]);
        assert_eq!(documents, [Some("garden"), Some("gardens"), None, None]);
        assert_eq!(authorities, ["garden-internal:8081", "gardens-internal:80"]);
    }

    #[test]
    fn a_list_the_gateway_cannot_route_by_is_refused_by_what_is_wrong_with_it() {
        let refused = [
            "",
            "garden",
            "Garden=http://garden-internal:8081",
            "garden=http://garden-internal:8081,",
            "garden=https://garden-internal:8081",
            "garden=garden-internal:8081",
            "garden=http://garden-internal:8081,garden=http://garden-internal:8083",
        ]
        .map(|services| products(services).unwrap_err().to_string());

        let not_services = "AGENTS_GATEWAY_SERVICES is not a list of products and their services, such as \
                            garden=http://garden-internal:8081,orchard=http://orchard-internal:8083";
        assert_eq!(
            refused,
            [
                "AGENTS_GATEWAY_SERVICES is not set",
                not_services,
                not_services,
                not_services,
                not_services,
                "AGENTS_GATEWAY_SERVICES is not a service beside this one as http or https, a host and a port at \
                 most, such as http://server:8081",
                "AGENTS_GATEWAY_SERVICES names garden twice",
            ]
        );
    }
}
