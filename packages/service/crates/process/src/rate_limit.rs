use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use sync_server::client::ClientAddress;

// An allowance per key, by default a client's address, that comes back at a steady pace: each key keeps when its own is whole again.
pub struct RateLimit<K = ClientAddress> {
    turn: Duration,
    burst_span: Duration,
    full_at: Mutex<HashMap<K, Instant>>,
}

// What a public listener gives each client: 25 requests a second in bursts of 50.
impl RateLimit {
    pub const PER_SECOND: u32 = 25;
    pub const BURST: u32 = 50;

    pub fn new() -> Self {
        Self::with_pace(
            Duration::from_millis(1_000 / u64::from(Self::PER_SECOND)),
            Self::BURST,
        )
    }
}

impl<K: Eq + Hash> RateLimit<K> {
    // Past this many keys the idle go; while none is idle a new one passes uncounted, not refused for others.
    pub const MAX_KEYS: usize = 100_000;

    // One more is let through after every `turn`, and `burst` of them at once from a key that has rested.
    pub fn with_pace(turn: Duration, burst: u32) -> Self {
        Self {
            turn,
            burst_span: turn * burst,
            full_at: Mutex::new(HashMap::new()),
        }
    }

    pub fn admit(&self, key: K, now: Instant) -> bool {
        let mut full_at = self.full_at.lock().unwrap_or_else(PoisonError::into_inner);

        if full_at.len() >= Self::MAX_KEYS && !full_at.contains_key(&key) {
            full_at.retain(|_, whole_at| *whole_at > now);
            if full_at.len() >= Self::MAX_KEYS {
                return true;
            }
        }

        let whole_at = full_at.entry(key).or_insert(now);
        let taken = (*whole_at).max(now) + self.turn;
        if taken > now + self.burst_span {
            return false;
        }
        *whole_at = taken;
        true
    }
}

impl Default for RateLimit {
    fn default() -> Self {
        Self::new()
    }
}

// What a request past its address's limit is answered, ahead of any route.
pub struct RateLimited;

impl IntoResponse for RateLimited {
    fn into_response(self) -> Response {
        (
            StatusCode::TOO_MANY_REQUESTS,
            [(CONTENT_TYPE, "application/json")],
            r#"{"code":"rate_limited","error":"rate limited"}"#,
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use super::*;

    #[test]
    fn an_address_has_a_burst_of_fifty_and_then_twenty_five_a_second() {
        let limit = RateLimit::new();
        let john = ClientAddress::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)));
        let jane = ClientAddress::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)));
        let start = Instant::now();

        let burst: Vec<bool> = (0..51).map(|_| limit.admit(john, start)).collect();
        let jane_meanwhile = limit.admit(jane, start);
        let after_a_turn = [
            limit.admit(john, start + Duration::from_millis(39)),
            limit.admit(john, start + Duration::from_millis(40)),
            limit.admit(john, start + Duration::from_millis(40)),
        ];
        let rested: Vec<bool> =
            (0..51).map(|_| limit.admit(john, start + Duration::from_secs(10))).collect();

        let expected_burst: Vec<bool> = (0..51).map(|request| request < 50).collect();
        assert_eq!(burst, expected_burst);
        assert!(jane_meanwhile);
        assert_eq!(after_a_turn, [false, true, false]);
        assert_eq!(rested, expected_burst);
    }

    #[test]
    fn a_slower_pace_is_kept_for_everyone_together() {
        let limit = RateLimit::with_pace(Duration::from_secs(6), 2);
        let start = Instant::now();

        let admitted =
            [0, 0, 0, 5, 6].map(|second| limit.admit((), start + Duration::from_secs(second)));

        assert_eq!(admitted, [true, true, false, false, true]);
    }

    #[test]
    fn one_ipv6_network_is_one_client() {
        let limit = RateLimit::new();
        let start = Instant::now();
        let phone = ClientAddress::new(IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, 1, 0, 0, 0, 1)));
        let laptop = ClientAddress::new(IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, 1, 0, 0, 0, 2)));

        let phone_burst = (0..50).filter(|_| limit.admit(phone, start)).count();
        let laptop_after = limit.admit(laptop, start);

        assert_eq!(phone_burst, 50);
        assert!(!laptop_after);
    }

    #[test]
    fn a_full_table_lets_a_new_address_through_uncounted_until_its_idle_go() {
        let limit = RateLimit::new();
        let start = Instant::now();
        let address =
            |index: u32| ClientAddress::new(IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + index)));
        for index in 0..100_000 {
            limit.admit(address(index), start);
        }

        let newcomer = address(100_000);
        let while_full = (0..60).filter(|_| limit.admit(newcomer, start)).count();
        let once_idle =
            (0..60).filter(|_| limit.admit(newcomer, start + Duration::from_secs(1))).count();

        assert_eq!(while_full, 60);
        assert_eq!(once_idle, 50);
    }
}
