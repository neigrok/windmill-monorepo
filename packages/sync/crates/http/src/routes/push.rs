use std::sync::Arc;

use axum::Extension;
use axum::extract::{Request, State};
use axum::response::Response;
use sync_server::client::Client;
use sync_server::envelope::Received;
use sync_server::errors::Panic;

use crate::actions::Actions;
use crate::doors::Doors;
use crate::exchange::Exchange;
use crate::head::Peer;
use crate::line::Operation;

// Read under its account's share, then run on the engine's threads to its end, though its client leaves.
pub async fn push<A: Actions>(
    State(doors): State<Arc<Doors<A>>>,
    Extension(peer): Extension<Peer>,
    request: Request,
) -> Response {
    let mut exchange = Exchange::new(Operation::Push, peer, doors.addresses(), request);

    let answered = async {
        let sessions = doors.envelope(exchange.head()).await?.sessions()?;
        let client = Client::Account(sessions.account().clone());
        let mut share = doors.allowance().share(client)?;
        let body = doors.read_body(&mut exchange, &mut share).await?;

        let actions = Arc::clone(doors.actions());
        let head = Arc::clone(exchange.head());
        // On the heap: the state of a whole push is too large to hand along on a thread's stack.
        let work = Box::pin(async move {
            let lines = head.lines();
            actions.push(&Received::new(head.schema(), &lines, &body)).await
        });
        doors.run(Operation::Push, share, work).await
    };
    let answered = Panic::catch(answered).await;

    doors.answer(exchange, answered).await
}
