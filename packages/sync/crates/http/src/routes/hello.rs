use std::sync::Arc;

use axum::Extension;
use axum::extract::{Request, State};
use axum::response::Response;
use sync_server::client::Client;
use sync_server::envelope::Received;
use sync_server::errors::Panic;

use crate::actions::Actions;
use crate::answer::HeldAnswer;
use crate::doors::Doors;
use crate::errors::Unserved;
use crate::exchange::Exchange;
use crate::head::Peer;
use crate::line::Operation;

// Read where the doors run, so it waits for no push or pull.
pub async fn hello<A: Actions>(
    State(doors): State<Arc<Doors<A>>>,
    Extension(peer): Extension<Peer>,
    request: Request,
) -> Response {
    let exchange = Exchange::new(Operation::Hello, peer, doors.addresses(), request);
    let head = Arc::clone(exchange.head());
    let address = exchange.address();

    let answered = async {
        let principal = doors.envelope(&head).await?.principal()?;
        let client = Client::new(&principal, address);
        let share = doors.allowance().share(client)?;

        let lines = head.lines();
        let received = Received::new(head.schema(), &lines, &[]);
        let answer = doors.actions().hello(&received).await?;
        let held = HeldAnswer::new(answer, share)?;
        Ok::<_, Unserved>(held)
    };
    let answered = Panic::catch(answered).await;

    doors.answer(exchange, answered).await
}
