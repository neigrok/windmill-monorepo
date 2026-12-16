use std::sync::Arc;

use axum::Extension;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use sync_server::actions::open_live::Upgrade;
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
use crate::live::handshake::Handshake;
use crate::live::socket::LiveSocket;
use crate::live::sockets::LiveSockets;

// Becomes a live socket over HTTP/1.1, run where its connection's sockets run. Every refusal is an HTTP answer
// given before it is one: a bare one to an origin off the service's list and to what is no upgrade to a
// WebSocket, and the action's own to whomever it serves no socket.
pub async fn live<A: Actions>(
    State(doors): State<Arc<Doors<A>>>,
    Extension(peer): Extension<Peer>,
    Extension(sockets): Extension<Arc<LiveSockets>>,
    mut request: Request,
) -> Response {
    let upgrade = hyper::upgrade::on(&mut request);
    let handshake = Handshake::new(&request, doors.origins());
    let exchange = Exchange::new(Operation::Live, peer, doors.addresses(), request);
    let handshake = match handshake {
        Ok(handshake) => handshake,
        Err(refusal) => return exchange.answer_bare(refusal.status(), refusal.name()),
    };
    let head = Arc::clone(exchange.head());
    let address = exchange.address();

    let opened = async {
        let principal = doors.envelope(&head).await?.principal()?;
        let client = Client::new(&principal, address);
        let share = doors.allowance().share(client)?;

        let lines = head.lines();
        let received = Received::new(head.schema(), &lines, &[]);
        let upgrade = doors.actions().open_live(&received, address).await?;
        Ok::<_, Unserved>((upgrade, share))
    };
    let opened = Panic::catch(opened).await;

    let answered = match opened {
        Ok((Upgrade::Open(inbox, subscriber, outbox), _share)) => {
            let actions = Arc::clone(doors.actions());
            let subscribing = async move { actions.carry_out(subscriber).await };
            sockets.run(LiveSocket::new(inbox, outbox), upgrade, subscribing);
            let switched = exchange.answer_bare(StatusCode::SWITCHING_PROTOCOLS, "upgraded");
            return handshake.accept(switched);
        }
        Ok((Upgrade::Refused(answer), share)) => {
            HeldAnswer::new(answer, share).map_err(Unserved::from)
        }
        Err(unserved) => Err(unserved),
    };
    doors.answer(exchange, answered).await
}
