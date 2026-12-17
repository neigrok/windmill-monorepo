use axum::extract::Request;
use axum::http::header::{
    CONNECTION, ORIGIN, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, UPGRADE,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Version};
use axum::response::Response;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;

use crate::errors::HandshakeRefusal;

// The origins a browser's page may open a live socket from, as the service gives them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origins(Vec<HeaderValue>);

impl Origins {
    pub fn new(origins: &[HeaderValue]) -> Self {
        Self(origins.to_vec())
    }

    // Whether each origin a head names is one of them. An empty one names none, and a phone sends none.
    pub fn admit(&self, headers: &HeaderMap) -> bool {
        headers.get_all(ORIGIN).iter().all(|origin| origin.is_empty() || self.0.contains(origin))
    }
}

// A request to become a live socket, as far as its head says before anyone is served: from an origin the
// service names, and an upgrade to a WebSocket over HTTP/1.1, with the key its answer proves it read.
pub struct Handshake {
    accept: HeaderValue,
}

impl Handshake {
    const VERSION: &[u8] = b"13";

    pub fn new(request: &Request, origins: &Origins) -> Result<Self, HandshakeRefusal> {
        let headers = request.headers();
        if !origins.admit(headers) {
            return Err(HandshakeRefusal::Origin);
        }
        if request.version() != Version::HTTP_11 {
            return Err(HandshakeRefusal::NotHttp11);
        }

        let names = |name: HeaderName, token: &str| {
            let values = headers.get_all(name).into_iter().filter_map(|value| value.to_str().ok());
            values
                .flat_map(|value| value.split(','))
                .any(|item| item.trim().eq_ignore_ascii_case(token))
        };
        if !names(CONNECTION, "upgrade") || !names(UPGRADE, "websocket") {
            return Err(HandshakeRefusal::NotAnUpgrade);
        }
        if headers.get(SEC_WEBSOCKET_VERSION).map(HeaderValue::as_bytes) != Some(Self::VERSION) {
            return Err(HandshakeRefusal::NotVersion13);
        }
        let Some(key) = headers.get(SEC_WEBSOCKET_KEY) else {
            return Err(HandshakeRefusal::NoKey);
        };

        let Ok(accept) = HeaderValue::try_from(derive_accept_key(key.as_bytes())) else {
            unreachable!("an accept key is base64, which a header value holds");
        };
        Ok(Self { accept })
    }

    // The door's own `101` made the answer that switches its connection to the socket.
    pub fn accept(self, mut response: Response) -> Response {
        let headers = response.headers_mut();
        headers.insert(UPGRADE, HeaderValue::from_static("websocket"));
        headers.insert(CONNECTION, HeaderValue::from_static("upgrade"));
        headers.insert(SEC_WEBSOCKET_ACCEPT, self.accept);
        response
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;

    fn asked(version: Version, lines: &[(&str, &str)]) -> Request {
        let mut request = Request::builder().version(version).uri("/v1/sync/live?schema=6");
        for &(name, value) in lines {
            request = request.header(name, value);
        }
        request.body(Body::empty()).unwrap()
    }

    #[test]
    fn an_upgrade_is_refused_for_its_origin_first_then_for_what_is_no_websocket_over_http1() {
        let origins = Origins::new(&[HeaderValue::from_static("https://windmill.works")]);
        let upgrade = [
            ("connection", "keep-alive, Upgrade"),
            ("upgrade", "WebSocket"),
        ];
        let version = ("sec-websocket-version", "13");
        let key = ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
        let windmill = ("origin", "https://windmill.works");
        let elsewhere = ("origin", "https://elsewhere.example");

        let asked = [
            asked(
                Version::HTTP_11,
                &[upgrade[0], upgrade[1], version, key, windmill],
            ),
            asked(Version::HTTP_11, &[upgrade[0], upgrade[1], version, key]),
            asked(
                Version::HTTP_11,
                &[upgrade[0], upgrade[1], version, key, ("origin", "")],
            ),
            asked(
                Version::HTTP_2,
                &[upgrade[0], upgrade[1], version, key, elsewhere],
            ),
            asked(
                Version::HTTP_11,
                &[upgrade[0], upgrade[1], version, key, windmill, elsewhere],
            ),
            asked(
                Version::HTTP_2,
                &[upgrade[0], upgrade[1], version, key, windmill],
            ),
            asked(Version::HTTP_11, &[upgrade[0], version, key]),
            asked(
                Version::HTTP_11,
                &[upgrade[0], upgrade[1], ("sec-websocket-version", "12"), key],
            ),
            asked(Version::HTTP_11, &[upgrade[0], upgrade[1], version]),
        ];
        let refused: Vec<Option<HandshakeRefusal>> =
            asked.iter().map(|request| Handshake::new(request, &origins).err()).collect();

        assert_eq!(
            refused,
            [
                None,
                None,
                None,
                Some(HandshakeRefusal::Origin),
                Some(HandshakeRefusal::Origin),
                Some(HandshakeRefusal::NotHttp11),
                Some(HandshakeRefusal::NotAnUpgrade),
                Some(HandshakeRefusal::NotVersion13),
                Some(HandshakeRefusal::NoKey),
            ]
        );
    }

    #[test]
    fn an_upgrade_is_answered_with_the_accept_its_key_derives() {
        let lines = [
            ("connection", "Upgrade"),
            ("upgrade", "websocket"),
            ("sec-websocket-version", "13"),
            ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ];
        let handshake =
            Handshake::new(&asked(Version::HTTP_11, &lines), &Origins::new(&[])).unwrap();

        let switched = handshake.accept(Response::new(Body::empty()));

        let headers: Vec<(&str, &str)> = switched
            .headers()
            .iter()
            .map(|(name, value)| (name.as_str(), value.to_str().unwrap()))
            .collect();
        assert_eq!(
            headers,
            [
                ("upgrade", "websocket"),
                ("connection", "upgrade"),
                ("sec-websocket-accept", "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
            ]
        );
    }
}
