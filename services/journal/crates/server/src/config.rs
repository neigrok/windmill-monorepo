use service_process::environment::Variables;
use service_shell::errors::ConfigError;
use service_shell::settings::Settings;
use service_web::secret::Secret;
use url::Url;

use crate::product::JOURNAL;

// The environment read once as the service starts: what every service reads, and what Echoes asks and is explained by.
pub struct Config {
    settings: Settings,
    ai_service: Url,
    embedder: Url,
    admin_token: Option<Secret>,
}

impl Config {
    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let admin_token = variables.optional(&JOURNAL.variable("ADMIN_TOKEN"))?;

        Ok(Self {
            settings: Settings::new(JOURNAL, variables)?,
            ai_service: variables.service_url(&JOURNAL.variable("AI_SERVICE_URL"))?,
            embedder: variables.service_url(&JOURNAL.variable("EMBEDDER_URL"))?,
            admin_token: admin_token.map(Secret::new),
        })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn ai_service(&self) -> &Url {
        &self.ai_service
    }

    pub fn embedder(&self) -> &Url {
        &self.embedder
    }

    // What opens the explanation of a page, which nobody is given where it is not set.
    pub fn admin_token(&self) -> Option<&Secret> {
        self.admin_token.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsStr;

    use service_process::environment::ListenAddress;
    use sync_core::limits::ByteCount;

    use super::*;

    #[test]
    fn a_deployment_is_read_into_the_piece_each_part_takes() {
        let deployment = [
            (
                "JOURNAL_DATABASE_URL",
                "postgresql://journal:secret@db:5432/windmill_journal",
            ),
            ("JOURNAL_ENGINE_CONNECTIONS", "4"),
            ("JOURNAL_DOOR_CONNECTIONS", "3"),
            ("JOURNAL_DOORS_HELD_MIB", "128"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("JOURNAL_PLATFORM_URL", "http://server:8081"),
            ("JOURNAL_PLATFORM_SECRET", "Big secret"),
            ("JOURNAL_INTERNAL_SECRET", "Big internal secret"),
            ("JOURNAL_AI_SERVICE_URL", "http://ai:8084"),
            ("JOURNAL_EMBEDDER_URL", "http://embedder:8081"),
            ("JOURNAL_ADMIN_TOKEN", "Big admin token"),
        ];
        let deployment = deployment.map(|(name, value)| (name.into(), value.into()));

        let config = Config::new(&Variables::new(BTreeMap::from(deployment))).unwrap();

        let settings = config.settings();
        let database = settings.database();
        let addresses =
            [settings.public_address(), settings.internal_address()].map(ListenAddress::as_str);
        assert_eq!(addresses, ["0.0.0.0:8090", "0.0.0.0:8091"]);
        assert_eq!(
            [
                database.engine_connections().get(),
                database.door_connections().get()
            ],
            [4, 3]
        );
        assert_eq!(
            settings.held().doors(),
            ByteCount::new(128 * 1024 * 1024),
            "journal serves no agents, so its doors hold all of it"
        );
        assert_eq!(settings.platform().url().as_str(), "http://server:8081/");
        assert_eq!(config.ai_service().as_str(), "http://ai:8084/");
        assert_eq!(config.embedder().as_str(), "http://embedder:8081/");
        assert_eq!(config.admin_token().unwrap().expose(), "Big admin token");
    }

    #[test]
    fn a_variable_the_service_cannot_start_by_is_named_with_what_it_must_hold() {
        let complete = [
            ("JOURNAL_DATABASE_URL", "postgresql://db/windmill_journal"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("JOURNAL_PLATFORM_URL", "http://server:8081"),
            ("JOURNAL_PLATFORM_SECRET", "Big secret"),
            ("JOURNAL_INTERNAL_SECRET", "Big internal secret"),
            ("JOURNAL_AI_SERVICE_URL", "http://ai:8084"),
            ("JOURNAL_EMBEDDER_URL", "http://embedder:8081"),
        ];
        let changes = [
            ("JOURNAL_PLATFORM_SECRET", None),
            ("JOURNAL_DOORS_HELD_MIB", Some("67")),
            ("JOURNAL_AI_SERVICE_URL", None),
            ("JOURNAL_AI_SERVICE_URL", Some("http://ai:8084/v1")),
            ("JOURNAL_EMBEDDER_URL", Some("embedder:8081")),
        ];

        let refusals = changes.map(|(name, value)| {
            let mut deployment =
                BTreeMap::from(complete.map(|(name, value)| (name.into(), value.into())));
            match value {
                Some(value) => deployment.insert(name.into(), value.into()),
                None => deployment.remove(OsStr::new(name)),
            };
            Config::new(&Variables::new(deployment)).err().unwrap().to_string()
        });
        let complete = complete.map(|(name, value)| (name.into(), value.into()));
        let without_token = Config::new(&Variables::new(BTreeMap::from(complete))).unwrap();

        assert_eq!(
            refusals,
            [
                "JOURNAL_PLATFORM_SECRET is not set",
                "JOURNAL_DOORS_HELD_MIB is below 68, the MiB whose part for the sync doors holds the 68 their longest answer \
                 takes",
                "JOURNAL_AI_SERVICE_URL is not set",
                "JOURNAL_AI_SERVICE_URL is not a service beside this one as http or https, a host and a port at most, \
                 such as http://server:8081",
                "JOURNAL_EMBEDDER_URL is not a service beside this one as http or https, a host and a port at most, \
                 such as http://server:8081",
            ]
        );
        assert!(without_token.admin_token().is_none());
    }
}
