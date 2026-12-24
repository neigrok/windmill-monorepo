use std::path::{Path, PathBuf};

use service_process::environment::Variables;
use service_shell::errors::ConfigError;
use service_shell::settings::Settings;

use crate::product::ROADMAP;

// The environment read once as the service starts: what every service reads, and the web it serves pages from.
pub struct Config {
    settings: Settings,
    web_root: PathBuf,
}

impl Config {
    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        Ok(Self {
            settings: Settings::new(ROADMAP, variables)?,
            web_root: PathBuf::from(variables.required("WINDMILL_WEB_ROOT")?),
        })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    // The deployed web, mounted read-only, whose shells the pages serve.
    pub fn web_root(&self) -> &Path {
        &self.web_root
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::OsStringExt;

    use service_process::environment::ListenAddress;
    use sync_core::limits::ByteCount;

    use super::*;

    #[test]
    fn a_deployment_is_read_into_the_piece_each_part_takes() {
        let deployment = [
            (
                "ROADMAP_DATABASE_URL",
                "postgresql://roadmap:secret@db:5432/windmill_roadmap",
            ),
            ("ROADMAP_PUBLIC_ADDRESS", "[::1]:9086"),
            ("ROADMAP_INTERNAL_ADDRESS", "roadmap-internal:8087"),
            ("ROADMAP_ENGINE_CONNECTIONS", "16"),
            ("ROADMAP_DOORS_HELD_MIB", "128"),
            ("WINDMILL_APP_URL", "https://windmill.works/"),
            (
                "WINDMILL_ALLOWED_ORIGINS",
                " https://beta.windmill.works/, ,http://localhost:5173",
            ),
            ("ROADMAP_PLATFORM_URL", "http://server:8081"),
            ("ROADMAP_PLATFORM_SECRET", "Big secret"),
            ("ROADMAP_INTERNAL_SECRET", "Big internal secret"),
            ("SENTRY_RELEASE", ""),
            ("WINDMILL_WEB_ROOT", "/srv/windmill-web"),
        ];
        let deployment = deployment.map(|(name, value)| (name.into(), value.into()));

        let config = Config::new(&Variables::new(BTreeMap::from(deployment))).unwrap();

        let settings = config.settings();
        let database = settings.database();
        let addresses =
            [settings.public_address(), settings.internal_address()].map(ListenAddress::as_str);
        let origins: Vec<&str> =
            settings.origins().values().iter().map(|origin| origin.to_str().unwrap()).collect();
        assert_eq!(addresses, ["[::1]:9086", "roadmap-internal:8087"]);
        assert_eq!(
            [
                database.engine_connections().get(),
                database.door_connections().get()
            ],
            [16, 4]
        );
        let agents = settings.held().agents().unwrap();
        let held = [
            settings.held().doors(),
            agents.held(),
            agents.account_held(),
        ];
        let held = held.map(ByteCount::get);
        assert_eq!(held, [100_663_296, 33_554_432, 16_777_216]);
        assert_eq!(database.connect().get_database(), Some("windmill_roadmap"));
        assert_eq!(
            database.connect().get_application_name(),
            Some("windmill-roadmap")
        );
        assert_eq!(
            origins,
            [
                "https://windmill.works",
                "https://beta.windmill.works",
                "http://localhost:5173"
            ]
        );
        assert_eq!(settings.origins().app().as_str(), "https://windmill.works");
        assert_eq!(settings.platform().url().as_str(), "http://server:8081/");
        assert_eq!(settings.platform().secret().expose(), "Big secret");
        assert_eq!(settings.internal_secret().expose(), "Big internal secret");
        assert_eq!(settings.telemetry().release(), None);
        assert_eq!(config.web_root(), Path::new("/srv/windmill-web"));
    }

    #[test]
    fn a_variable_the_service_cannot_start_by_is_named_with_what_it_must_hold() {
        let complete = [
            ("ROADMAP_DATABASE_URL", "postgresql://db/windmill_roadmap"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("ROADMAP_PLATFORM_URL", "http://server:8081"),
            ("ROADMAP_PLATFORM_SECRET", "Big secret"),
            ("ROADMAP_INTERNAL_SECRET", "Big internal secret"),
            ("WINDMILL_WEB_ROOT", "/srv/windmill-web"),
        ];
        let changes: [(&str, Option<OsString>); 13] = [
            ("ROADMAP_DATABASE_URL", None),
            (
                "ROADMAP_DATABASE_URL",
                Some("mysql://db/windmill_roadmap".into()),
            ),
            ("ROADMAP_ENGINE_CONNECTIONS", Some("0".into())),
            ("ROADMAP_DOORS_HELD_MIB", Some("90".into())),
            ("ROADMAP_INTERNAL_ADDRESS", Some("localhost".into())),
            ("ROADMAP_INTERNAL_ADDRESS", Some("big host:8087".into())),
            (
                "ROADMAP_PUBLIC_ADDRESS",
                Some("roadmap-internal:80870".into()),
            ),
            (
                "WINDMILL_ALLOWED_ORIGINS",
                Some("https://Windmill.works".into()),
            ),
            (
                "WINDMILL_ALLOWED_ORIGINS",
                Some("https://windmill.works/app".into()),
            ),
            (
                "ROADMAP_PLATFORM_URL",
                Some("http://server:8081/internal".into()),
            ),
            (
                "ROADMAP_PLATFORM_SECRET",
                Some(OsString::from_vec(b"Big \xff secret".to_vec())),
            ),
            ("ROADMAP_INTERNAL_SECRET", None),
            ("WINDMILL_WEB_ROOT", None),
        ];

        let refusals = changes.map(|(name, value)| {
            let mut deployment =
                BTreeMap::from(complete.map(|(name, value)| (name.into(), value.into())));
            match value {
                Some(value) => deployment.insert(name.into(), value),
                None => deployment.remove(OsStr::new(name)),
            };
            Config::new(&Variables::new(deployment)).err().unwrap().to_string()
        });

        assert_eq!(
            refusals,
            [
                "ROADMAP_DATABASE_URL is not set",
                "ROADMAP_DATABASE_URL is not a PostgreSQL URL, such as postgresql://user:password@host:5432/database",
                "ROADMAP_ENGINE_CONNECTIONS is not a whole number above 0",
                "ROADMAP_DOORS_HELD_MIB is below 91, the MiB whose part for the sync doors holds the 68 their longest answer \
                 takes",
                "ROADMAP_INTERNAL_ADDRESS is not a host and a port, such as 0.0.0.0:8086",
                "ROADMAP_INTERNAL_ADDRESS is not a host and a port, such as 0.0.0.0:8086",
                "ROADMAP_PUBLIC_ADDRESS is not a host and a port, such as 0.0.0.0:8086",
                "WINDMILL_ALLOWED_ORIGINS names something other than an origin as a browser sends it: a scheme, a \
                 lowercase host and a port at most, such as https://windmill.works",
                "WINDMILL_ALLOWED_ORIGINS names something other than an origin as a browser sends it: a scheme, a \
                 lowercase host and a port at most, such as https://windmill.works",
                "ROADMAP_PLATFORM_URL is not a service beside this one as http or https, a host and a port at most, \
                 such as http://server:8081",
                "ROADMAP_PLATFORM_SECRET holds bytes that are not UTF-8",
                "ROADMAP_INTERNAL_SECRET is not set",
                "WINDMILL_WEB_ROOT is not set",
            ]
        );
    }
}
