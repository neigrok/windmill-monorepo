use std::future::Future;

use sync_core::json::Json;

use crate::differential::step::Step;
use crate::errors::ServerFault;

// A server the differential runs beside another: it answers each step of the protocol with the line
// `reference/server/oracle.js` writes, `{op, ...}`, and a request it cannot serve with `{op, error}`. It
// fails only where it gives no answer at all, or, once a seed's steps are done, where it fails its own check.
pub trait DifferentialServer {
    fn answer(&mut self, step: &Step) -> impl Future<Output = Result<Json, ServerFault>>;

    // After a seed's last step: what the server checks of itself that no answer shows.
    fn finish(&mut self) -> impl Future<Output = Result<(), ServerFault>>;
}
