use axum::http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_MAX_AGE, ORIGIN, VARY,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::config::AllowedOrigins;

// Only listed origins read the app's answers with cookies, none reflected; MCP's route keeps its own policy (§8.1).
pub struct Cors {
    origins: AllowedOrigins,
}

impl Cors {
    pub const METHODS: &str = "GET, PUT, PATCH, POST, DELETE, OPTIONS";
    pub const HEADERS: &str = "content-type, authorization, sync-schema, x-windmill-installation";
    pub const MAX_AGE_SECONDS: &str = "600";

    // The one route with a policy of its own, preflights included: `*` or the MCP origins, without cookies.
    pub const OWN_POLICY: &str = "/roadmap/mcp";

    pub fn new(origins: AllowedOrigins) -> Self {
        Self { origins }
    }

    // Listed where the request names exactly one origin and it is one of the list, byte for byte.
    pub fn grant(&self, path: &str, headers: &HeaderMap) -> Grant {
        if path == Self::OWN_POLICY {
            return Grant::Own;
        }

        let mut named = headers.get_all(ORIGIN).iter();
        let (Some(origin), None) = (named.next(), named.next()) else {
            return Grant::Unlisted;
        };

        match self.origins.values().iter().find(|listed| *listed == origin) {
            Some(listed) => Grant::Listed(listed.clone()),
            None => Grant::Unlisted,
        }
    }

    pub fn preflight(grant: Grant) -> Response {
        let mut response = (
            StatusCode::NO_CONTENT,
            [
                (ACCESS_CONTROL_ALLOW_METHODS, Self::METHODS),
                (ACCESS_CONTROL_ALLOW_HEADERS, Self::HEADERS),
                (ACCESS_CONTROL_MAX_AGE, Self::MAX_AGE_SECONDS),
            ],
        )
            .into_response();
        grant.dress(response.headers_mut());
        response
    }
}

// What an answer tells the page that asked for it, or that its route tells it by a policy of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Grant {
    Listed(HeaderValue),
    Unlisted,
    Own,
}

impl Grant {
    // An answer the layer dresses varies by origin, and a listed origin may read it with its cookies.
    pub fn dress(self, headers: &mut HeaderMap) {
        match self {
            Self::Listed(origin) => {
                headers.append(VARY, HeaderValue::from_static("Origin"));
                headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin);
                headers.insert(
                    ACCESS_CONTROL_ALLOW_CREDENTIALS,
                    HeaderValue::from_static("true"),
                );
            }
            Self::Unlisted => {
                headers.append(VARY, HeaderValue::from_static("Origin"));
            }
            Self::Own => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::config::Variables;

    fn lines(headers: &HeaderMap) -> Vec<(&str, &str)> {
        headers.iter().map(|(name, value)| (name.as_str(), value.to_str().unwrap())).collect()
    }

    #[test]
    fn only_one_listed_origin_is_granted_and_mcps_route_keeps_a_policy_of_its_own() {
        let variables = BTreeMap::from([
            ("WINDMILL_APP_URL".into(), "https://windmill.works".into()),
            (
                "WINDMILL_ALLOWED_ORIGINS".into(),
                "http://localhost:5173".into(),
            ),
        ]);
        let cors = Cors::new(AllowedOrigins::new(&Variables::new(variables)).unwrap());
        let requests: [(&str, &[&str]); 7] = [
            ("/roadmap/v1/sync/push", &["https://windmill.works"]),
            ("/roadmap/v1/sync/push", &["http://localhost:5173"]),
            ("/roadmap/v1/sync/push", &[]),
            ("/roadmap/v1/sync/push", &["https://evil.example"]),
            ("/roadmap/v1/sync/push", &["https://windmill.works/"]),
            (
                "/roadmap/v1/sync/push",
                &["https://windmill.works", "https://windmill.works"],
            ),
            ("/roadmap/mcp", &["https://windmill.works"]),
        ];

        let grants = requests.map(|(path, origins)| {
            let mut headers = HeaderMap::new();
            for &origin in origins {
                headers.append(ORIGIN, HeaderValue::from_static(origin));
            }
            cors.grant(path, &headers)
        });

        assert_eq!(
            grants,
            [
                Grant::Listed(HeaderValue::from_static("https://windmill.works")),
                Grant::Listed(HeaderValue::from_static("http://localhost:5173")),
                Grant::Unlisted,
                Grant::Unlisted,
                Grant::Unlisted,
                Grant::Unlisted,
                Grant::Own,
            ]
        );
    }

    #[test]
    fn a_preflight_answers_the_backends_policy() {
        let listed = Cors::preflight(Grant::Listed(HeaderValue::from_static(
            "https://windmill.works",
        )));
        let unlisted = Cors::preflight(Grant::Unlisted);

        assert_eq!(listed.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            lines(listed.headers()),
            [
                (
                    "access-control-allow-methods",
                    "GET, PUT, PATCH, POST, DELETE, OPTIONS"
                ),
                (
                    "access-control-allow-headers",
                    "content-type, authorization, sync-schema, x-windmill-installation"
                ),
                ("access-control-max-age", "600"),
                ("vary", "Origin"),
                ("access-control-allow-origin", "https://windmill.works"),
                ("access-control-allow-credentials", "true"),
            ]
        );
        assert_eq!(
            lines(unlisted.headers()),
            [
                (
                    "access-control-allow-methods",
                    "GET, PUT, PATCH, POST, DELETE, OPTIONS"
                ),
                (
                    "access-control-allow-headers",
                    "content-type, authorization, sync-schema, x-windmill-installation"
                ),
                ("access-control-max-age", "600"),
                ("vary", "Origin"),
            ]
        );
    }

    #[test]
    fn an_answer_keeps_its_own_vary_and_gains_origin() {
        let mut headers = HeaderMap::new();
        headers.insert(VARY, HeaderValue::from_static("Accept-Encoding"));

        Grant::Unlisted.dress(&mut headers);

        assert_eq!(
            lines(&headers),
            [("vary", "Accept-Encoding"), ("vary", "Origin")]
        );
    }
}
