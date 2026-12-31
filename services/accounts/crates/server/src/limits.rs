use std::time::{Duration, Instant};

use service_process::rate_limit::RateLimit;
use sync_server::client::ClientAddress;

// What some doors take beside the listener's own limit, so that no one mails, guesses or claims at will.
pub struct DoorLimits {
    mails: RateLimit,
    all_mails: RateLimit<()>,
    codes: RateLimit,
    restores: RateLimit,
    claims: RateLimit,
}

impl DoorLimits {
    pub fn new() -> Self {
        Self {
            mails: RateLimit::with_pace(Duration::from_secs(20), 30),
            all_mails: RateLimit::with_pace(Duration::from_secs(2), 60),
            codes: RateLimit::with_pace(Duration::from_secs(6), 10),
            restores: RateLimit::with_pace(Duration::from_secs(6), 10),
            claims: RateLimit::with_pace(Duration::from_secs(3), 10),
        }
    }

    // An address past its own limit takes nothing of everyone's. A request the edge named no address for is not counted.
    pub fn admits_mail(&self, client: Option<ClientAddress>) -> bool {
        let Some(client) = client else {
            return true;
        };

        let now = Instant::now();
        self.mails.admit(client, now) && self.all_mails.admit((), now)
    }

    pub fn admits_code(&self, client: Option<ClientAddress>) -> bool {
        client.is_none_or(|client| self.codes.admit(client, Instant::now()))
    }

    // Nobody guesses a signature. This keeps the challenges handed out, and the answers looked up, few.
    pub fn admits_restore(&self, client: Option<ClientAddress>) -> bool {
        client.is_none_or(|client| self.restores.admit(client, Instant::now()))
    }

    // Each claim waits on the ledger, so one address must not keep everyone's waiting.
    pub fn admits_claim(&self, client: Option<ClientAddress>) -> bool {
        client.is_none_or(|client| self.claims.admit(client, Instant::now()))
    }
}

impl Default for DoorLimits {
    fn default() -> Self {
        Self::new()
    }
}
