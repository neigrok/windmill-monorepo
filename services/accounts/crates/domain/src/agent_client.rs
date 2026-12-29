use std::time::Duration;

use crate::secrets::Token;

// The name an agent's program registered under. Anyone may register, so it proves nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientId(String);

impl ClientId {
    pub fn new(minted: &Token) -> Self {
        Self(minted.as_str().to_owned())
    }

    // None where no id is spelled so.
    pub fn parse(sent: &str) -> Option<Self> {
        let is_spelled = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
        let is_whole = !sent.is_empty() && sent.bytes().all(is_spelled);
        is_whole.then(|| Self(sent.to_owned()))
    }

    pub fn stored(id: String) -> Self {
        Self(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Where a browser is sent back to an agent: over https, or to its own machine. One that could be read two ways is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedirectUri {
    uri: String,
    is_loopback: bool,
    host: String,
    port: String,
    target: String,
}

impl RedirectUri {
    pub const MOST_BYTES: usize = 512;
    // These alone, since `localhost.example.com` is a host of anyone's.
    const LOOPBACKS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

    pub fn parse(uri: &str) -> Option<Self> {
        let is_clean = uri.bytes().all(|byte| byte > b' ' && byte != 0x7f && byte != b'#');
        if !is_clean || uri.len() > Self::MOST_BYTES {
            return None;
        }

        let (scheme, rest) = uri.split_once("://")?;
        let (authority, target) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        let host_end = if authority.starts_with('[') {
            authority.find(']')? + 1
        } else {
            authority.find(':').unwrap_or(authority.len())
        };
        let (host, port) = authority.split_at(host_end);
        if !Self::is_host(host) || !Self::is_port(port) {
            return None;
        }

        let host = host.to_ascii_lowercase();
        let is_loopback = match scheme.to_ascii_lowercase().as_str() {
            "https" => false,
            "http" if Self::LOOPBACKS.contains(&host.as_str()) => true,
            _ => return None,
        };
        Some(Self {
            uri: uri.to_owned(),
            is_loopback,
            host,
            port: port.to_owned(),
            target: target.to_owned(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.uri
    }

    // An agent on its person's machine listens on whichever port is free, so there the port may differ.
    pub fn is_same_place(&self, registered: &Self) -> bool {
        self.is_loopback == registered.is_loopback
            && self.host == registered.host
            && self.target == registered.target
            && (self.is_loopback || self.port == registered.port)
    }

    pub fn with_query(&self, query: &str) -> String {
        let joint = if self.target.contains('?') { '&' } else { '?' };
        format!("{}{joint}{query}", self.uri)
    }

    fn is_host(host: &str) -> bool {
        match host.strip_prefix('[').and_then(|host| host.strip_suffix(']')) {
            Some(address) => {
                let is_spelled =
                    |byte: u8| byte.is_ascii_hexdigit() || byte == b':' || byte == b'.';
                !address.is_empty() && address.bytes().all(is_spelled)
            }
            None => {
                let is_spelled =
                    |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.';
                !host.is_empty() && host.bytes().all(is_spelled)
            }
        }
    }

    fn is_port(port: &str) -> bool {
        let Some(digits) = port.strip_prefix(':') else {
            return port.is_empty();
        };
        (1..=5).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit())
    }
}

// What an agent's program calls itself, which heads the page its person decides on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientName(String);

impl ClientName {
    pub const MOST_BYTES: usize = 64;

    pub fn new(sent: &str) -> Self {
        let mut name: String = sent.chars().filter(|letter| !letter.is_control()).collect();
        name.truncate(name.floor_char_boundary(Self::MOST_BYTES));
        Self(name)
    }

    pub fn stored(name: String) -> Self {
        Self(name)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// An agent's program as it registered itself, never changed after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentClient {
    id: ClientId,
    redirects: Vec<RedirectUri>,
    name: ClientName,
}

impl AgentClient {
    pub const MOST_REDIRECTS: usize = 5;
    // Registering is open to anyone, so those no person approved yet are counted over the last hour.
    pub const MOST_UNAPPROVED: i64 = 10_000;
    pub const UNAPPROVED_KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
    pub const UNAPPROVED_WINDOW: Duration = Duration::from_secs(60 * 60);

    // None unless it names one to five redirects, each a whole one.
    pub fn new(id: ClientId, redirects: &[String], name: ClientName) -> Option<Self> {
        if !(1..=Self::MOST_REDIRECTS).contains(&redirects.len()) {
            return None;
        }

        let redirects =
            redirects.iter().map(|uri| RedirectUri::parse(uri)).collect::<Option<_>>()?;
        Some(Self {
            id,
            redirects,
            name,
        })
    }

    pub fn stored(id: ClientId, redirects: Vec<RedirectUri>, name: ClientName) -> Self {
        Self {
            id,
            redirects,
            name,
        }
    }

    pub fn id(&self) -> &ClientId {
        &self.id
    }

    pub fn redirects(&self) -> &[RedirectUri] {
        &self.redirects
    }

    pub fn name(&self) -> &ClientName {
        &self.name
    }

    // The redirect a request names, where it is one of the client's.
    pub fn redirect(&self, sent: &str) -> Option<RedirectUri> {
        let redirect = RedirectUri::parse(sent)?;
        let is_registered =
            self.redirects.iter().any(|registered| redirect.is_same_place(registered));
        is_registered.then_some(redirect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_redirect_is_https_or_the_agents_own_machine_and_reads_one_way() {
        let whole = [
            "https://app.example/cb?next=%2Fhome",
            "https://app.example:8443/cb",
            "http://localhost:9000/callback",
            "http://127.0.0.1/cb",
            "http://[::1]:9000/cb",
        ];
        let refused = [
            "",
            "//app.example/cb",
            "ftp://host/cb",
            "cursor://callback",
            "http://app.example/cb",
            "http://localhost.evil.example/cb",
            "http://127.0.0.1:80@evil.example/cb",
            "https://user:pass@app.example/cb",
            "https://app.example/cb#f",
            "https://app.example/c b",
            "https://app.example/cb\r\nSet-Cookie:a=b",
            "https://app.example\\@evil.example/cb",
            "http:///cb",
            "http://localhost:/cb",
            "http://localhost:80:90/cb",
            "http://localhost:abc/cb",
            "http://localhost:123456/cb",
            "http://[::1/cb",
            "http://[]/cb",
            "http://[::1]evil.example/cb",
        ];

        assert_eq!(
            whole.map(|uri| RedirectUri::parse(uri).is_some()),
            [true; 5]
        );
        assert_eq!(
            refused.map(|uri| RedirectUri::parse(uri).is_some()),
            [false; 20]
        );
        assert_eq!(
            RedirectUri::parse(&format!("https://app.example/{}", "a".repeat(493))),
            None
        );
    }

    #[test]
    fn a_redirect_is_the_clients_byte_for_byte_but_for_the_port_on_its_own_machine() {
        let registered = [
            "https://app.example/cb",
            "http://localhost:7777/callback",
            "http://[::1]/cb",
        ];
        let registered = registered.map(str::to_owned);
        let id = ClientId::parse("claude").unwrap();
        let client = AgentClient::new(id, &registered, ClientName::new("Claude")).unwrap();
        let known = [
            "https://APP.example/cb",
            "http://localhost:63264/callback",
            "http://localhost/callback",
            "http://[::1]:60999/cb",
        ];
        let foreign = [
            "https://app.example/CB",
            "https://app.example/cb/extra",
            "https://app.example:8443/cb",
            "https://app.example/cb?next=home",
            "https://localhost:7777/callback",
            "http://localhost:63264/other",
            "http://127.0.0.1:7777/callback",
        ];

        assert_eq!(known.map(|uri| client.redirect(uri).is_some()), [true; 4]);
        assert_eq!(
            foreign.map(|uri| client.redirect(uri).is_some()),
            [false; 7]
        );
    }

    #[test]
    fn a_client_registers_one_to_five_redirects() {
        let client = |count: usize| {
            let redirects = vec!["https://app.example/cb".to_owned(); count];
            AgentClient::new(
                ClientId::stored("claude".to_owned()),
                &redirects,
                ClientName::default(),
            )
        };
        let counts = [0, 1, 5, 6].map(|count| client(count).is_some());
        let plain = RedirectUri::parse("https://app.example/cb").unwrap();
        let queried = RedirectUri::parse("https://app.example/cb?next=home").unwrap();

        assert_eq!(counts, [false, true, true, false]);
        assert_eq!(plain.with_query("code=1"), "https://app.example/cb?code=1");
        assert_eq!(
            queried.with_query("code=1"),
            "https://app.example/cb?next=home&code=1"
        );
        assert_eq!(ClientName::new("Cla\r\nude").as_str(), "Claude");
    }
}
