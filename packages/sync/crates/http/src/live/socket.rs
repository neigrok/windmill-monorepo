use std::future::pending;
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::{SinkExt, StreamExt};
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use sync_core::limits::{ByteCount, LIVE_FRAME_BYTES};
use sync_server::live::inbox::Inbox;
use sync_server::live::outbox::{CloseReason, Outbox};
use tokio::task;
use tokio::time::{self, Instant};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::error::{Error, ProtocolError};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};
use tokio_util::sync::CancellationToken;

use crate::line::SocketLine;

// How a live socket ends, and so what its connection is sent last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    // The hub closed it while no text was being written: its close frame goes out through no gate.
    Closed(CloseReason),
    // The door closes it, for the stop or a client fault, its close frame through the gate behind any text under way.
    Closing(CloseReason),
    // Closed mid-write by the hub, a failed connection or a client silent for `CLOSE`: no more is sent, no code named.
    GivenUp(CloseReason),
    // Its connection ended or failed, or its client closed it: nothing more can be sent.
    Lost,
}

impl Ending {
    // How a read that failed ends it.
    pub fn misread(error: &Error) -> Self {
        match error {
            Error::ConnectionClosed
            | Error::AlreadyClosed
            | Error::Io(_)
            | Error::Protocol(ProtocolError::ResetWithoutClosingHandshake) => Self::Lost,
            Error::Capacity(_) => Self::Closing(CloseReason::TooLong),
            Error::Utf8(_) => Self::Closing(CloseReason::NotUtf8),
            Error::Protocol(_) | Error::AttackAttempt => Self::Closing(CloseReason::Broken),
            Error::WriteBufferFull(_)
            | Error::Tls(_)
            | Error::Url(_)
            | Error::Http(_)
            | Error::HttpFormat(_) => {
                unreachable!(
                    "a read of an open socket fails by none of its handshake, address or writes"
                )
            }
        }
    }

    // Clients end quietly on 1001, record a refusal on 1008 and a fault on the rest, then reopen after their backoff.
    pub fn code(self) -> Option<CloseCode> {
        match self {
            Self::Closed(reason) | Self::Closing(reason) => Some(match reason {
                CloseReason::SessionRevoked
                | CloseReason::SessionExpired { .. }
                | CloseReason::AccountErased => CloseCode::Policy,
                CloseReason::SlowReader { .. }
                | CloseReason::NoRoom { .. }
                | CloseReason::TooManyRequests { .. }
                | CloseReason::TooManySubscriptions { .. }
                | CloseReason::TooMuchFollowed { .. }
                | CloseReason::Unavailable => CloseCode::Again,
                CloseReason::AccessChanged
                | CloseReason::Silent { .. }
                | CloseReason::Stopping
                | CloseReason::Departed => CloseCode::Away,
                CloseReason::TooLong => CloseCode::Size,
                CloseReason::NotUtf8 => CloseCode::Invalid,
                CloseReason::Broken => CloseCode::Protocol,
            }),
            Self::GivenUp(_) | Self::Lost => None,
        }
    }

    // Its reason, by the name the hub counts its close under.
    pub fn name(self) -> &'static str {
        match self {
            Self::Closed(reason) | Self::Closing(reason) | Self::GivenUp(reason) => reason.name(),
            Self::Lost => CloseReason::Departed.name(),
        }
    }
}

// A live socket's door side in one task; every connection poll that may write passes one gate, so revocation wins.
pub struct LiveSocket {
    inbox: Inbox,
    outbox: Outbox,
}

impl LiveSocket {
    // What the close frame and its reply may take; dropped at once, the connection could reset and lose the code.
    pub const CLOSE: Duration = Duration::from_secs(5);

    // One whole text beside a pong and a close frame; the library's defaults are 128 KiB reads and unbounded writes.
    pub const READ_BUFFER: ByteCount = ByteCount::new(4_096);
    pub const WRITE_BUFFER: ByteCount = ByteCount::new(262_144);

    pub fn new(inbox: Inbox, outbox: Outbox) -> Self {
        Self { inbox, outbox }
    }

    // Runs until the socket ends, then lets its connection go and says how; `line` counts what passes.
    pub async fn run(
        self,
        upgrade: OnUpgrade,
        subscribing: BoxFuture<'static, ()>,
        stop: CancellationToken,
        line: &SocketLine,
    ) -> Ending {
        let Self {
            mut inbox,
            mut outbox,
        } = self;
        let Ok(upgraded) = upgrade.await else {
            return Ending::Lost;
        };

        let config = WebSocketConfig::default()
            .read_buffer_size(Self::READ_BUFFER.get())
            .write_buffer_size(0)
            .max_write_buffer_size(Self::WRITE_BUFFER.get())
            .max_message_size(Some(LIVE_FRAME_BYTES.get()))
            .max_frame_size(Some(LIVE_FRAME_BYTES.get()));
        let io = TokioIo::new(upgraded);
        let connection = WebSocketStream::from_raw_socket(io, Role::Server, Some(config)).await;
        let (mut sink, mut stream) = connection.split();

        // Let go of once the socket has closed, and what it follows with it: before, that would close it with no reason.
        let mut subscribing = subscribing;
        let carrying_out = async {
            (&mut subscribing).await;
            pending::<()>().await;
        };
        let reading = async {
            loop {
                let message = match inbox.while_open(stream.next()).await {
                    Ok(Some(Ok(message))) => message,
                    Ok(Some(Err(error))) => return Ending::misread(&error),
                    Ok(None) => return Ending::Lost,
                    // Only the writer knows whether a text was under way, so it says how the socket ends.
                    Err(_closed) => return pending().await,
                };
                match message {
                    Message::Text(text) => inbox.receive(text.as_bytes()),
                    Message::Binary(_) => inbox.receive_binary(),
                    Message::Ping(_) | Message::Pong(_) | Message::Close(_) => inbox.hear(),
                    Message::Frame(_) => unreachable!("a read gives whole messages, never a frame"),
                }
                line.read(inbox.received(), inbox.ignored());

                // A flood of messages leaves the writer its turn, to send their pongs.
                task::yield_now().await;
            }
        };
        let writing = async {
            loop {
                let text = match outbox.next().await {
                    Ok(text) => text,
                    Err(reason) => return Ending::Closed(reason),
                };
                let bytes = text.as_str().len();
                let message = Message::Text(Utf8Bytes::from(text.into_string()));
                match outbox.while_open(sink.send(message)).await {
                    Ok(Ok(())) => line.send(bytes),
                    Ok(Err(_failed)) => return Ending::Lost,
                    Err(reason) => return Ending::GivenUp(reason),
                }
            }
        };
        let ending = tokio::select! {
            ending = reading => ending,
            ending = writing => ending,
            () = stop.cancelled() => Ending::Closing(CloseReason::Stopping),
            () = carrying_out => unreachable!("the subscriber runs on after the socket closes"),
        };

        let Ok(mut connection) = sink.reunite(stream) else {
            unreachable!("both halves are of the one connection");
        };
        let close = ending.code().map(|code| CloseFrame {
            code,
            reason: Utf8Bytes::default(),
        });
        match ending {
            Ending::GivenUp(_) | Ending::Lost => ending,
            // The hub closed it while nothing was written, so no text needs the gate, which refuses a closed socket.
            Ending::Closed(_) => {
                drop(subscribing);
                let closes = async {
                    if connection.close(close).await.is_ok() {
                        while let Some(Ok(_)) = connection.next().await {}
                    }
                };
                let _closed = time::timeout(Self::CLOSE, closes).await;
                ending
            }
            // Behind any text under way and through the gate, so a revocation wins; after it, nothing is written.
            Ending::Closing(reason) => {
                let until = Instant::now() + Self::CLOSE;
                let closed =
                    time::timeout_at(until, outbox.while_open(connection.close(close))).await;
                outbox.leave(reason);
                drop(subscribing);

                match closed {
                    Ok(Ok(Ok(()))) => {
                        let replies = async { while let Some(Ok(_)) = connection.next().await {} };
                        let _replied = time::timeout_at(until, replies).await;
                        ending
                    }
                    // The hub closed it first, so the gate refused the frame and no code was sent.
                    Ok(Err(closed_first)) => Ending::GivenUp(closed_first),
                    // Its connection failed, or its client read nothing for `CLOSE`: the frame may not have passed.
                    Ok(Ok(Err(_))) | Err(_) => Ending::GivenUp(reason),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use sync_core::clock::EpochMs;
    use sync_core::limits::LIVE_FRAME_BYTES;
    use tokio_tungstenite::tungstenite::error::CapacityError;

    use super::*;

    #[test]
    fn each_ending_closes_with_the_code_its_clients_understand_and_a_failed_read_names_its_ending()
    {
        let after = Duration::from_secs(70);
        let endings = [
            Ending::Closed(CloseReason::SessionRevoked),
            Ending::Closed(CloseReason::SessionExpired {
                at: EpochMs::new(2_000).unwrap(),
            }),
            Ending::Closed(CloseReason::AccountErased),
            Ending::Closed(CloseReason::SlowReader {
                frames: 257,
                bytes: 3_341,
            }),
            Ending::Closed(CloseReason::NoRoom {
                held: 4_194_305,
                max: 4_194_304,
            }),
            Ending::Closed(CloseReason::TooManyRequests {
                bytes: 1_048_577,
                max: 1_048_576,
            }),
            Ending::Closed(CloseReason::TooManySubscriptions { max: 4_096 }),
            Ending::Closed(CloseReason::TooMuchFollowed {
                held: 4_194_305,
                max: 4_194_304,
            }),
            Ending::Closed(CloseReason::Unavailable),
            Ending::Closed(CloseReason::AccessChanged),
            Ending::Closed(CloseReason::Silent { after }),
            Ending::Closed(CloseReason::Departed),
            Ending::Closing(CloseReason::Stopping),
            Ending::Closing(CloseReason::TooLong),
            Ending::Closing(CloseReason::NotUtf8),
            Ending::Closing(CloseReason::Broken),
            Ending::GivenUp(CloseReason::SessionRevoked),
            Ending::Lost,
        ];
        let failed = [
            Error::ConnectionClosed,
            Error::Io(io::Error::from(io::ErrorKind::ConnectionReset)),
            Error::Protocol(ProtocolError::ResetWithoutClosingHandshake),
            Error::Capacity(CapacityError::MessageTooLong {
                size: LIVE_FRAME_BYTES.get() + 1,
                max_size: LIVE_FRAME_BYTES.get(),
            }),
            Error::Utf8("John Doe's note".to_string()),
            Error::Protocol(ProtocolError::NonZeroReservedBits),
        ];

        let closes: Vec<(&str, Option<u16>)> =
            endings.iter().map(|ending| (ending.name(), ending.code().map(u16::from))).collect();
        let misread: Vec<Ending> = failed.iter().map(Ending::misread).collect();

        assert_eq!(
            closes,
            [
                ("session-revoked", Some(1008)),
                ("session-expired", Some(1008)),
                ("account-erased", Some(1008)),
                ("slow-reader", Some(1013)),
                ("no-room", Some(1013)),
                ("too-many-requests", Some(1013)),
                ("too-many-subscriptions", Some(1013)),
                ("too-much-followed", Some(1013)),
                ("unavailable", Some(1013)),
                ("access-changed", Some(1001)),
                ("silent", Some(1001)),
                ("departed", Some(1001)),
                ("stopping", Some(1001)),
                ("too-long", Some(1009)),
                ("not-utf8", Some(1007)),
                ("broken", Some(1002)),
                ("session-revoked", None),
                ("departed", None),
            ]
        );
        assert_eq!(
            misread,
            [
                Ending::Lost,
                Ending::Lost,
                Ending::Lost,
                Ending::Closing(CloseReason::TooLong),
                Ending::Closing(CloseReason::NotUtf8),
                Ending::Closing(CloseReason::Broken),
            ]
        );
    }
}
