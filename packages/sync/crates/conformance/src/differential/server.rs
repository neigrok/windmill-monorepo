use std::future::Future;

use sync_core::json::Json;

use crate::differential::step::Step;
use crate::errors::ServerFault;

// Answers each step as `oracle.js` would, `{op, error}` when unservable; fails only by silence or its own check.
pub trait DifferentialServer {
    fn answer(&mut self, step: &Step) -> impl Future<Output = Result<Json, ServerFault>>;

    // After a seed's last step: what the server checks of itself that no answer shows.
    fn finish(&mut self) -> impl Future<Output = Result<(), ServerFault>>;
}
