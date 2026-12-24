use service_process::environment::Variables;
use service_shell::errors::ConfigError;
use service_shell::settings::{McpConfig, Settings};

use crate::product::GYM;

// The environment read once as the service starts: what every service reads, and its MCP's.
pub struct Config {
    settings: Settings,
    mcp: McpConfig,
}

impl Config {
    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        Ok(Self {
            settings: Settings::new(GYM, variables)?,
            mcp: McpConfig::new(variables)?,
        })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn mcp(&self) -> &McpConfig {
        &self.mcp
    }
}
