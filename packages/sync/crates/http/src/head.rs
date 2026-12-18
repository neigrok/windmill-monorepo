use std::net::IpAddr;

use axum::http::{HeaderMap, HeaderName};
use sync_server::client::ClientAddress;

// A request's head as it was received: every line, its value as bytes, and the version where its operation
// carries it.
pub struct RequestHead {
    headers: HeaderMap,
    schema: Option<Box<str>>,
}

impl RequestHead {
    const VERSION: &str = "sync-schema";
    const UPGRADE_VERSION: &str = "schema";

    // The version of its first `Sync-Schema` line. One that is not text is as malformed as none.
    pub fn new(headers: HeaderMap) -> Self {
        let schema = headers.get(Self::VERSION).and_then(|value| value.to_str().ok());
        Self {
            schema: schema.map(Box::from),
            headers,
        }
    }

    // An upgrade's version is its query's last `schema` parameter, decoded as a framework presents it, and
    // never a line.
    pub fn with_query_schema(self, query: Option<&str>) -> Self {
        let parameters = form_urlencoded::parse(query.unwrap_or_default().as_bytes());
        let schema = parameters.filter(|(name, _)| name == Self::UPGRADE_VERSION).last();
        Self {
            schema: schema.map(|(_, value)| value.into()),
            ..self
        }
    }

    pub fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    pub fn lines(&self) -> Vec<(&str, &[u8])> {
        self.headers.iter().map(|(name, value)| (name.as_str(), value.as_bytes())).collect()
    }
}

// The other end of the connection a request came over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer(IpAddr);

impl Peer {
    pub fn new(address: IpAddr) -> Self {
        Self(address)
    }

    pub fn address(self) -> ClientAddress {
        ClientAddress::new(self.0)
    }
}

// Where the doors read a client's address, which the service chooses: the connection's peer, or the header
// its edge writes over anything a client sent. It names a header only where nothing but that edge reaches
// its listener, since whoever else does writes it as they like. A service's own layer in front of the doors
// reads it here too, so both count one client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddressSource {
    Peer,
    Edge(HeaderName),
}

impl AddressSource {
    // None where the edge's header comes twice, is empty or holds no address, which the edge never sends.
    pub fn address(&self, peer: Peer, headers: &HeaderMap) -> Option<ClientAddress> {
        let name = match self {
            Self::Peer => return Some(peer.address()),
            Self::Edge(name) => name,
        };

        let mut values = headers.get_all(name).iter();
        let value = match (values.next(), values.next()) {
            (Some(value), None) => value.to_str().ok(),
            (Some(_), Some(_)) | (None, _) => None,
        };
        let address = value?.parse().ok()?;
        Some(ClientAddress::new(address))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn a_client_is_where_its_edge_says_once_and_nowhere_otherwise() {
        let peer = Peer::new("10.0.0.1".parse().unwrap());
        let edge = AddressSource::Edge(HeaderName::from_static("cf-connecting-ip"));
        let requests: [&[&str]; 8] = [
            &["192.0.2.10"],
            &["::ffff:192.0.2.10"],
            &["2001:db8:1:2:3:4:5:6"],
            &["2001:db8:1:2::9"],
            &["192.0.2.10", "192.0.2.10"],
            &[""],
            &["192.0.2.10, 192.0.2.20"],
            &[],
        ];

        let addresses = requests.map(|values| {
            let mut headers = HeaderMap::new();
            for value in values {
                headers.append("cf-connecting-ip", HeaderValue::from_static(value));
            }
            let address = edge.address(peer, &headers);
            address.map(|address| address.ip().to_string())
        });

        assert_eq!(
            addresses,
            [
                Some("192.0.2.10".to_owned()),
                Some("192.0.2.10".to_owned()),
                Some("2001:db8:1:2::".to_owned()),
                Some("2001:db8:1:2::".to_owned()),
                None,
                None,
                None,
                None,
            ]
        );
    }

    #[test]
    fn an_upgrade_is_of_its_querys_last_schema_and_never_of_a_line() {
        let mut headers = HeaderMap::new();
        headers.append("sync-schema", HeaderValue::from_static("5"));
        let queries = [
            Some("schema=6"),
            Some("schema=5&schema=%36"),
            Some("schema=6&schema="),
            Some("version=6"),
            None,
        ];

        let schemas = queries.map(|query| {
            let head = RequestHead::new(headers.clone()).with_query_schema(query);
            head.schema().map(str::to_owned)
        });

        assert_eq!(
            schemas,
            [
                Some("6".to_owned()),
                Some("6".to_owned()),
                Some(String::new()),
                None,
                None,
            ]
        );
    }
}
