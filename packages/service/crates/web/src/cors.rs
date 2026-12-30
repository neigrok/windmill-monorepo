use axum::http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_MAX_AGE, ORIGIN, VARY,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use service_process::environment::{VariableError, Variables, WebOrigin};

// The app's origin and those WINDMILL_ALLOWED_ORIGINS adds, each as a browser sends it, read as the accounts service does.
#[derive(Clone)]
pub struct AllowedOrigins {
    app: WebOrigin,
    values: Vec<HeaderValue>,
}

impl AllowedOrigins {
    pub fn new(variables: &Variables) -> Result<Self, VariableError> {
        let app = WebOrigin::new("WINDMILL_APP_URL", variables.required("WINDMILL_APP_URL")?)?;
        let added = variables.optional("WINDMILL_ALLOWED_ORIGINS")?.unwrap_or_default();

        let mut values = vec![app.header().clone()];
        for named in added.split(',') {
            let named = named.trim_matches(' ').trim_end_matches('/');
            if named.is_empty() {
                continue;
            }
            values.push(WebOrigin::new("WINDMILL_ALLOWED_ORIGINS", named)?.header().clone());
        }

        Ok(Self { app, values })
    }

    pub fn app(&self) -> &WebOrigin {
        &self.app
    }

    pub fn values(&self) -> &[HeaderValue] {
        &self.values
    }
}

// Only listed origins read the app's answers with cookies, none reflected.
pub struct Cors {
    origins: AllowedOrigins,
}

impl Cors {
    pub const METHODS: &str = "GET, PUT, PATCH, POST, DELETE, OPTIONS";
    pub const HEADERS: &str = "content-type, authorization, sync-schema, x-windmill-installation";
    pub const MAX_AGE_SECONDS: &str = "600";

    pub fn new(origins: AllowedOrigins) -> Self {
        Self { origins }
    }

    // Listed where the request names exactly one origin and it is one of the list, byte for byte.
    pub fn exposure(&self, headers: &HeaderMap) -> Exposure {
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

// What an answer tells the page that asked for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exposure {
    Listed(HeaderValue),
    Unlisted,
}

impl Exposure {
    // An answer the layer dresses varies by origin, and a listed origin may read it with its cookies.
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

    fn lines(headers: &HeaderMap) -> Vec<(&str, &str)> {
        headers.iter().map(|(name, value)| (name.as_str(), value.to_str().unwrap())).collect()
    }

    #[test]
    fn only_one_listed_origin_is_granted() {
        let variables = BTreeMap::from([
            ("WINDMILL_APP_URL".into(), "https://windmill.works".into()),
            (
                "WINDMILL_ALLOWED_ORIGINS".into(),
                "http://localhost:5173".into(),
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

        let exposures = requests.map(|origins| {
            let mut headers = HeaderMap::new();
            for &origin in origins {
                headers.append(ORIGIN, HeaderValue::from_static(origin));
            }
            cors.exposure(&headers)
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
