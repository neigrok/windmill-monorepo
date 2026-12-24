use axum::http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_EXPOSE_HEADERS, ACCESS_CONTROL_MAX_AGE, ORIGIN,
    VARY,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::settings::{AllowedOrigins, McpOrigins};

// The one route with a policy of its own, preflights included: `*` or the MCP origins, without cookies.
pub struct McpPolicy {
    path: String,
    origins: McpOrigins,
}

impl McpPolicy {
    pub fn new(path: String, origins: McpOrigins) -> Self {
        Self { path, origins }
    }
}

// Only listed origins read the app's answers with cookies, none reflected; an MCP route keeps its own policy.
pub struct Cors {
    origins: AllowedOrigins,
    mcp: Option<McpPolicy>,
}

impl Cors {
    pub const METHODS: &str = "GET, PUT, PATCH, POST, DELETE, OPTIONS";
    pub const HEADERS: &str = "content-type, authorization, sync-schema, x-windmill-installation";
    pub const MAX_AGE_SECONDS: &str = "600";

    // `mcp` is none where the product serves no MCP.
    pub fn new(origins: AllowedOrigins, mcp: Option<McpPolicy>) -> Self {
        Self { origins, mcp }
    }

    // Listed where the request names exactly one origin and it is one of the list, byte for byte.
    pub fn exposure(&self, path: &str, headers: &HeaderMap) -> Exposure {
        if let Some(mcp) = self.mcp.as_ref().filter(|mcp| mcp.path == path) {
            return Exposure::Own(McpExposure::new(&mcp.origins, headers));
        }

        let mut named = headers.get_all(ORIGIN).iter();
        let (Some(origin), None) = (named.next(), named.next()) else {
            return Exposure::Unlisted;
        };

        match self.origins.values().iter().find(|listed| *listed == origin) {
            Some(listed) => Exposure::Listed(listed.clone()),
            None => Exposure::Unlisted,
        }
    }

    pub fn preflight(exposure: Exposure) -> Response {
        let mut response = (
            StatusCode::NO_CONTENT,
            [
                (ACCESS_CONTROL_ALLOW_METHODS, Self::METHODS),
                (ACCESS_CONTROL_ALLOW_HEADERS, Self::HEADERS),
                (ACCESS_CONTROL_MAX_AGE, Self::MAX_AGE_SECONDS),
            ],
        )
            .into_response();
        exposure.dress(response.headers_mut());
        response
    }
}

// What an answer tells the page that asked for it, or that its route tells it by a policy of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exposure {
    Listed(HeaderValue),
    Unlisted,
    Own(McpExposure),
}

impl Exposure {
    // An answer the layer dresses varies by origin, and a listed origin may read it with its cookies.
    pub fn dress(self, headers: &mut HeaderMap) {
        let listed = match self {
            Self::Listed(origin) => Some(origin),
            Self::Unlisted => None,
            Self::Own(_) => return,
        };

        headers.append(VARY, HeaderValue::from_static("Origin"));

        let Some(origin) = listed else {
            return;
        };
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(
            ACCESS_CONTROL_ALLOW_CREDENTIALS,
            HeaderValue::from_static("true"),
        );
    }
}

impl Exposure {
    // The layer's own refusals wear the policy their path selects, a route's own included, so a browser can read them.
    pub fn dress_refusal(self, headers: &mut HeaderMap) {
        match self {
            Self::Own(own) => own.dress(headers),
            Self::Listed(_) | Self::Unlisted => self.dress(headers),
        }
    }
}

// MCP's own policy: `*` or a listed origin reads answers and the session header, never with cookies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpExposure(Option<HeaderValue>);

impl McpExposure {
    pub const METHODS: &str = "GET, POST, DELETE, OPTIONS";
    pub const HEADERS: &str =
        "content-type, authorization, mcp-session-id, mcp-protocol-version, last-event-id";
    pub const EXPOSED: &str = "Mcp-Session-Id";

    // Granted to a request that names one origin the list holds, or any where it holds `*`.
    pub fn new(origins: &McpOrigins, headers: &HeaderMap) -> Self {
        let mut named = headers.get_all(ORIGIN).iter();
        let (Some(origin), None) = (named.next(), named.next()) else {
            return Self(None);
        };

        match origins {
            McpOrigins::Any => Self(Some(HeaderValue::from_static("*"))),
            McpOrigins::Listed(listed) => {
                Self(listed.iter().find(|listed| *listed == origin).cloned())
            }
        }
    }

    // A request a browser sent from an origin the policy does not grant; one with no origin is no browser's.
    pub fn refuses(&self, headers: &HeaderMap) -> bool {
        self.0.is_none() && headers.contains_key(ORIGIN)
    }

    pub fn dress(self, headers: &mut HeaderMap) {
        headers.append(VARY, HeaderValue::from_static("Origin"));

        let Some(origin) = self.0 else {
            return;
        };
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(
            ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static(Self::EXPOSED),
        );
    }

    pub fn dressed(self, mut response: Response) -> Response {
        self.dress(response.headers_mut());
        response
    }

    pub fn preflight(self) -> Response {
        let mut response = (
            StatusCode::NO_CONTENT,
            [
                (ACCESS_CONTROL_ALLOW_METHODS, Self::METHODS),
                (ACCESS_CONTROL_ALLOW_HEADERS, Self::HEADERS),
                (ACCESS_CONTROL_MAX_AGE, Cors::MAX_AGE_SECONDS),
            ],
        )
            .into_response();
        self.dress(response.headers_mut());
        response
    }
}

#[cfg(test)]
mod tests {
    use service_process::environment::Variables;
    use std::collections::BTreeMap;

    use super::*;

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
        let cors = Cors::new(
            AllowedOrigins::new(&Variables::new(variables)).unwrap(),
            Some(McpPolicy::new("/garden/mcp".to_owned(), McpOrigins::Any)),
        );
        let requests: [(&str, &[&str]); 7] = [
            ("/garden/v1/sync/push", &["https://windmill.works"]),
            ("/garden/v1/sync/push", &["http://localhost:5173"]),
            ("/garden/v1/sync/push", &[]),
            ("/garden/v1/sync/push", &["https://evil.example"]),
            ("/garden/v1/sync/push", &["https://windmill.works/"]),
            (
                "/garden/v1/sync/push",
                &["https://windmill.works", "https://windmill.works"],
            ),
            ("/garden/mcp", &["https://windmill.works"]),
        ];

        let exposures = requests.map(|(path, origins)| {
            let mut headers = HeaderMap::new();
            for &origin in origins {
                headers.append(ORIGIN, HeaderValue::from_static(origin));
            }
            cors.exposure(path, &headers)
        });

        assert_eq!(
            exposures,
            [
                Exposure::Listed(HeaderValue::from_static("https://windmill.works")),
                Exposure::Listed(HeaderValue::from_static("http://localhost:5173")),
                Exposure::Unlisted,
                Exposure::Unlisted,
                Exposure::Unlisted,
                Exposure::Unlisted,
                Exposure::Own(McpExposure(Some(HeaderValue::from_static("*")))),
            ]
        );
    }

    #[test]
    fn a_preflight_answers_the_backends_policy() {
        let listed = Cors::preflight(Exposure::Listed(HeaderValue::from_static(
            "https://windmill.works",
        )));
        let unlisted = Cors::preflight(Exposure::Unlisted);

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
    fn an_answer_keeps_its_own_vary_and_gains_origin_whether_listed_or_not() {
        let mut listed = HeaderMap::new();
        listed.insert(VARY, HeaderValue::from_static("Accept-Encoding"));
        let mut unlisted = listed.clone();

        Exposure::Listed(HeaderValue::from_static("https://windmill.works")).dress(&mut listed);
        Exposure::Unlisted.dress(&mut unlisted);

        assert_eq!(
            lines(&listed),
            [
                ("vary", "Accept-Encoding"),
                ("vary", "Origin"),
                ("access-control-allow-origin", "https://windmill.works"),
                ("access-control-allow-credentials", "true"),
            ]
        );
        assert_eq!(
            lines(&unlisted),
            [("vary", "Accept-Encoding"), ("vary", "Origin")]
        );
    }
}
