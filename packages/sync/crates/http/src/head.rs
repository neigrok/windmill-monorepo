use std::net::{IpAddr, Ipv6Addr};

use axum::http::{HeaderMap, HeaderName};

// A request's head as it was received: every line, its value as bytes.
pub struct RequestHead {
    headers: HeaderMap,
}

impl RequestHead {
    const VERSION: &str = "sync-schema";

    pub fn new(headers: HeaderMap) -> Self {
        Self { headers }
    }

    // The version of its first `Sync-Schema` line. One that is not text is as malformed as none.
    pub fn schema(&self) -> Option<&str> {
        self.headers.get(Self::VERSION)?.to_str().ok()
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

// Where a client is: one IPv4 address, or the /64 an IPv6 one is of, all of which one client may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClientAddress(IpAddr);

impl ClientAddress {
    pub fn new(address: IpAddr) -> Self {
        match address.to_canonical() {
            address @ IpAddr::V4(_) => Self(address),
            IpAddr::V6(address) => {
                let [a, b, c, d, ..] = address.segments();
                Self(IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0)))
            }
        }
    }
}

// Where the doors read a client's address, which the service chooses: the connection's peer, or the header
// its edge writes over anything a client sent. It names a header only where nothing but that edge reaches
// its listener, since whoever else does writes it as they like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddressSource {
    Peer,
    Edge(HeaderName),
}

impl AddressSource {
    // None where the edge's header comes twice, is empty or holds no address, which the edge never sends.
    pub fn address(&self, peer: Peer, head: &RequestHead) -> Option<ClientAddress> {
        let name = match self {
            Self::Peer => return Some(peer.address()),
            Self::Edge(name) => name,
        };

        let mut values = head.headers.get_all(name).iter();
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
            let address = edge.address(peer, &RequestHead::new(headers));
            address.map(|address| address.0.to_string())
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
}
