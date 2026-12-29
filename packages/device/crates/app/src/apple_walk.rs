use device_account::account_call::Secret;
use device_account::apple_walk::{AppleWalk, AppleWish};
use sync_core::id::AccountId;
use sync_replica_sqlite::entropy::SystemEntropy;

use crate::device::Device;
use crate::report::{CallName, Cause, Report};
use crate::turn::Turn;

// The way to Apple's page and back, by the phone's own random bytes and clock.
impl Device {
    pub fn begin_apple_walk(
        &self,
        wish: AppleWish,
        seat: Option<AccountId>,
    ) -> (Option<AppleWalk>, Turn) {
        let now = self.clock.now().wall();
        let Some(walk) = AppleWalk::new(wish, seat, &SystemEntropy, now) else {
            let call = CallName::new("apple_walk.begin");
            let report = Report::new(call, Cause::word("apple_walk.no_random_bytes"));
            return (None, Turn::default().with_report(report));
        };

        (Some(walk), Turn::default())
    }

    // The walk of another process, or none where its attempt leads nowhere any more and is to be forgotten.
    pub fn resume_apple_walk(
        &self,
        attempt: &Secret,
        seat: Option<&AccountId>,
        link: Option<&str>,
    ) -> Option<AppleWalk> {
        AppleWalk::resumed(attempt, seat, link, self.clock.now().wall())
    }
}
