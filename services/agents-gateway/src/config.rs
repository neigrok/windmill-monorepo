use service_process::environment::{ListenAddress, VariableError, Variables, WebOrigin};
use service_process::telemetry::TelemetryConfig;

use crate::cors::McpOrigins;
use crate::errors::ConfigError;
use crate::products::Products;
use crate::waits::Waits;

// All the gateway is told: what stands behind it, and who may speak to it. It has no secret.
pub struct Config {
    address: ListenAddress,
    api_url: WebOrigin,
    origins: McpOrigins,
    products: Products,
    waits: Waits,
    telemetry: TelemetryConfig,
}

impl Config {
    pub const ADDRESS: &str = "0.0.0.0:8092";

    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let variable = "AGENTS_GATEWAY_ADDRESS";
        let address = variables.optional(variable)?.unwrap_or(Self::ADDRESS);
        let address = ListenAddress::new(address).ok_or(VariableError::NotAListenAddress {
            variable: variable.to_owned(),
            such_as: Self::ADDRESS.to_owned(),
        })?;

        let variable = "WINDMILL_API_URL";
        let api_url = WebOrigin::new(variable, variables.required(variable)?)?;

        Ok(Self {
            address,
            api_url,
            origins: McpOrigins::new(variables)?,
            products: Products::new(variables)?,
            waits: Waits::new(),
            telemetry: TelemetryConfig::new(variables)?,
        })
    }

    pub fn with_waits(self, waits: Waits) -> Self {
        Self { waits, ..self }
    }

    pub fn address(&self) -> &ListenAddress {
        &self.address
    }

    pub fn api_url(&self) -> &WebOrigin {
        &self.api_url
    }

    pub fn origins(&self) -> &McpOrigins {
        &self.origins
    }

    pub fn products(&self) -> &Products {
        &self.products
    }

    pub fn waits(&self) -> Waits {
        self.waits
    }

    pub fn telemetry(&self) -> &TelemetryConfig {
        &self.telemetry
    }
}
