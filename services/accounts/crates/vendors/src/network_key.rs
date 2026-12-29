use std::net::IpAddr;

use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};
use domain::clock::EpochMillis;
use domain::installation::{NetworkAllowance, NetworkUse};
use domain::secrets::Digest;

// The key that networks are named under, so that no table holds an address or can be searched for one.
pub struct NetworkKey(Key);

impl NetworkKey {
    // None unless it is 32 to 1024 bytes.
    pub fn new(key: &str) -> Option<Self> {
        let is_whole = (32..=1024).contains(&key.len());
        is_whole.then(|| Self(Key::new(HMAC_SHA256, key.as_bytes())))
    }

    // Each window has a name of its own, so a count begins anew with it.
    pub fn allowance(
        &self,
        network: IpAddr,
        purpose: NetworkUse,
        most: i32,
        now: EpochMillis,
    ) -> NetworkAllowance {
        let window = purpose.window();
        let begun_at = now.before(std::time::Duration::from_millis(
            now.get().unsigned_abs() % window.as_millis() as u64,
        ));
        let name = match purpose {
            NetworkUse::Installing => "issue",
            NetworkUse::AskingForPass => "generation",
        };

        let named = format!("{name}:{}:{network}", begun_at.get());
        let tag = sign(&self.0, named.as_bytes());
        let hex = tag.as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
        NetworkAllowance {
            network: Digest::stored(hex),
            ends_at: begun_at.after(window),
            most,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_has_one_name_in_a_window_and_another_in_the_next() {
        let key = NetworkKey::new(&"k".repeat(40)).unwrap();
        let john = "192.0.2.10".parse().unwrap();
        let hour = 3_600_000;
        let at = |millis: i64| {
            key.allowance(
                john,
                NetworkUse::AskingForPass,
                30,
                EpochMillis::new(millis),
            )
        };

        let first = at(1_800_000_000_000);
        assert_eq!(first, at(1_800_000_000_000 + hour - 1));
        assert_eq!(first.ends_at, EpochMillis::new(1_800_000_000_000 + hour));
        assert_ne!(first.network, at(1_800_000_000_000 + hour).network);
        let installing = key.allowance(
            john,
            NetworkUse::Installing,
            30,
            EpochMillis::new(1_800_000_000_000),
        );
        assert_ne!(first.network, installing.network);
        assert!(NetworkKey::new("short").is_none());
    }
}
