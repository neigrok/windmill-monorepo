use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_EXPOSE_HEADERS, ACCESS_CONTROL_MAX_AGE, ORIGIN, VARY,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use service_process::environment::{VariableError, Variables, WebOrigin};

// The origins whose pages may speak MCP from a browser, or any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpOrigins {
    Any,
    Listed(Vec<HeaderValue>),
}

impl McpOrigins {
    pub const VARIABLE: &str = "WINDMILL_MCP_ALLOWED_ORIGINS";

    // Origins parted by commas, or `*`; unset, no page is let in.
    pub fn new(variables: &Variables) -> Result<Self, VariableError> {
        let named = variables.optional(Self::VARIABLE)?.unwrap_or_default();

        let mut listed = Vec::new();
        for origin in named.split(',').map(str::trim) {
            match origin {
                "" => {}
                "*" => return Ok(Self::Any),
                origin => {
                    let listed_origin = WebOrigin::new(Self::VARIABLE, origin)?;
                    listed.push(listed_origin.header().clone());
                }
            }
        }

        Ok(Self::Listed(listed))
    }

    // Granted to a request that names one origin the list holds, or any where every one is let in.
    pub fn exposure(&self, headers: &HeaderMap) -> Exposure {
        let mut named = headers.get_all(ORIGIN).iter();
        let (origin, None) = (named.next(), named.next()) else {
            return Exposure::Refused;
        };
        let Some(origin) = origin else {
            return Exposure::NoBrowser;
        };

        match self {
            Self::Any => Exposure::Granted(HeaderValue::from_static("*")),
            Self::Listed(listed) => match listed.contains(origin) {
                true => Exposure::Granted(origin.clone()),
                false => Exposure::Refused,
            },
        }
    }
}

// What a page may read of the answer: a bearer is all that opens anything here, so no cookie is let along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exposure {
    Granted(HeaderValue),
    Refused,
    NoBrowser,
}

impl Exposure {
    pub const METHODS: &str = "GET, POST, OPTIONS";
    pub const HEADERS: &str = "content-type, authorization, mcp-protocol-version, mcp-session-id";
    pub const MAX_AGE_SECONDS: &str = "600";

    // The one header beside the body that a client acts on: where a `401` sends it to sign in.
    pub const EXPOSED: &str = "WWW-Authenticate";

    pub fn dress(self, headers: &mut HeaderMap) {
        headers.append(VARY, HeaderValue::from_static("Origin"));

        match self {
            Self::Granted(origin) => {
                headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin);
                headers.insert(
                    ACCESS_CONTROL_EXPOSE_HEADERS,
                    HeaderValue::from_static(Self::EXPOSED),
                );
            }
            Self::Refused | Self::NoBrowser => {}
        }
    }

    pub fn preflight(self) -> Response {
        let mut response = (
            StatusCode::NO_CONTENT,
            [
                (ACCESS_CONTROL_ALLOW_METHODS, Self::METHODS),
                (ACCESS_CONTROL_ALLOW_HEADERS, Self::HEADERS),
                (ACCESS_CONTROL_MAX_AGE, Self::MAX_AGE_SECONDS),
            ],
        )
            .into_response();
        self.dress(response.headers_mut());
        response
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn a_page_is_let_in_by_its_one_listed_origin_and_a_request_of_no_browser_has_none_to_judge() {
        let origins = |named: &str| {
            let variables = BTreeMap::from([(McpOrigins::VARIABLE.into(), named.into())]);
            McpOrigins::new(&Variables::new(variables)).unwrap()
        };
        let listed = origins("https://garden.example, https://orchard.example");
        let any = origins("https://garden.example,*");
        let nobody = origins("");
        let requests: [&[&'static str]; 4] = [
            &[],
            &["https://garden.example"],
            &["https://field.example"],
            &["https://garden.example", "https://orchard.example"],
        ];

        let judged = [listed, any, nobody].map(|origins| {
            requests.map(|named| {
                let mut headers = HeaderMap::new();
                for origin in named {
                    headers.append(ORIGIN, HeaderValue::from_static(origin));
                }
                origins.exposure(&headers)
            })
        });

        let granted = |origin: &'static str| Exposure::Granted(HeaderValue::from_static(origin));
        assert_eq!(
            judged,
            [
                [
                    Exposure::NoBrowser,
                    granted("https://garden.example"),
                    Exposure::Refused,
                    Exposure::Refused,
                ],
                [
                    Exposure::NoBrowser,
                    granted("*"),
                    granted("*"),
                    Exposure::Refused
                ],
                [
                    Exposure::NoBrowser,
                    Exposure::Refused,
                    Exposure::Refused,
                    Exposure::Refused,
                ],
            ]
        );
    }
}
