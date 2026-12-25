use std::net::{IpAddr, Ipv6Addr};

use sync_core::id::AccountId;

use crate::ports::principal::Principal;

// Whom a bound counts a request's or socket's holdings against: its account, or, anonymous or refused, its address.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Client {
    Account(AccountId),
    Address(ClientAddress),
}

impl Client {
    pub fn new(principal: &Principal, address: ClientAddress) -> Self {
        match principal.account() {
            Some(account) => Self::Account(account.clone()),
            None => Self::Address(address),
        }
    }

    pub fn is_anonymous(&self) -> bool {
        match self {
            Self::Account(_) => false,
            Self::Address(_) => true,
        }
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

    pub fn ip(self) -> IpAddr {
        self.0
    }
}
