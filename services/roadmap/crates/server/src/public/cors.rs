use axum::http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_MAX_AGE, ORIGIN, VARY,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::config::AllowedOrigins;

// The listed origins alone may read the service's answers with their cookies, never one reflected (§8.1).
pub struct Cors {
    origins: AllowedOrigins,
}

impl Cors {
    pub const METHODS: &str = "GET, PUT, PATCH, POST, DELETE, OPTIONS";
    pub const HEADERS: &str = "content-type, authorization, sync-schema, x-windmill-installation";
    pub const MAX_AGE_SECONDS: &str = "600";

    // The one route whose preflight is its own: an MCP client asks it with its own headers.
    pub const OWN_PREFLIGHT: &str = "/roadmap/mcp";

    pub fn new(origins: AllowedOrigins) -> Self {
        Self { origins }
    }

    // Listed where the request names exactly one origin and it is one of the list, byte for byte.
    pub fn grant(&self, headers: &HeaderMap) -> Grant {
        let mut named = headers.get_all(ORIGIN).iter();
        let (Some(origin), None) = (named.next(), named.next()) else {
            return Grant::Unlisted;
        };

        match self.origins.values().iter().find(|listed| *listed == origin) {
            Some(listed) => Grant::Listed(listed.clone()),
            None => Grant::Unlisted,
        }
    }

    pub fn is_preflight(method: &Method, path: &str) -> bool {
        method == Method::OPTIONS && path != Self::OWN_PREFLIGHT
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

// What an answer tells the page that asked for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Grant {
    Listed(HeaderValue),
    Unlisted,
}

impl Grant {
    // Every answer varies by origin, and one to a listed origin lets it read the answer with its cookies.
    pub fn dress(self, headers: &mut HeaderMap) {
        headers.append(VARY, HeaderValue::from_static("Origin"));

        match self {
            Self::Listed(origin) => {
                headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin);
                headers.insert(
                    ACCESS_CONTROL_ALLOW_CREDENTIALS,
                    HeaderValue::from_static("true"),
                );
            }
            Self::Unlisted => {}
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
    fn only_one_listed_origin_is_granted_and_never_one_reflected() {
        let variables = BTreeMap::from([
            (
                "WINDMILL_APP_URL".to_string(),
                "https://windmill.works".to_string(),
            ),
            (
                "WINDMILL_ALLOWED_ORIGINS".to_string(),
                "http://localhost:5173".to_string(),
            ),
        ]);
        let cors = Cors::new(AllowedOrigins::new(&Variables::new(variables)).unwrap());
        let requests: [&[&str]; 6] = [
            &["https://windmill.works"],
            &["http://localhost:5173"],
            &[],
            &["https://evil.example"],
            &["https://windmill.works/"],
            &["https://windmill.works", "https://windmill.works"],
        ];

        let grants = requests.map(|origins| {
            let mut headers = HeaderMap::new();
            for &origin in origins {
                headers.append(ORIGIN, HeaderValue::from_static(origin));
            }
            cors.grant(&headers)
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
            ]
        );
    }

    #[test]
    fn a_preflight_is_any_options_but_mcps_and_answers_the_backends_policy() {
        let preflights = [
            (Method::OPTIONS, "/roadmap/v1/sync/push"),
            (Method::OPTIONS, "/v1/trees/t-1/fork"),
            (Method::OPTIONS, "/roadmap/mcp"),
            (Method::POST, "/roadmap/v1/sync/push"),
        ]
        .map(|(method, path)| Cors::is_preflight(&method, path));
        let listed = Cors::preflight(Grant::Listed(HeaderValue::from_static(
            "https://windmill.works",
        )));
        let unlisted = Cors::preflight(Grant::Unlisted);

        assert_eq!(preflights, [true, true, false, false]);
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
