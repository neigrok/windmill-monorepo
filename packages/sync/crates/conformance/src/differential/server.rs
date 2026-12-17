use std::future::Future;

use sync_core::json::Json;

// A server the differential runs beside another: it answers each line of the protocol (`Step::line`) with
// the line `reference/server/oracle.js` writes, `{op, ...}`, and a request it cannot serve with
// `{op, error}`, so it never fails a run but by answering otherwise.
pub trait DifferentialServer {
    fn answer(&mut self, line: &Json) -> impl Future<Output = Json>;
}
