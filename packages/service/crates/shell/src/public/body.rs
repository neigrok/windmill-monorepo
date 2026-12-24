use std::sync::Arc;
use std::time::Duration;

use axum::body::BodyDataStream;
use axum::http::HeaderMap;
use futures_util::StreamExt;
use sync_core::limits::ByteCount;
use sync_http::allowance::{Allowance, Share};
use sync_http::head::{AddressSource, Peer};
use sync_server::client::Client;
use sync_server::threads::EngineThreads;
use tokio::time::sleep;

use crate::errors::UnreadBody;

// A route's bodies, each read once the route knows its caller, in the room its allowance has for them.
pub struct BodyReader {
    allowance: Arc<Allowance>,
    engine: Arc<EngineThreads>,
    addresses: AddressSource,
    most: ByteCount,
}

impl BodyReader {
    // How long the rest of a refused body is waited for, and how much of it: its client reads the refusal once it is sent.
    pub const DISCARD: Duration = Duration::from_secs(5);
    pub const DISCARD_BYTES: usize = 8 * 1024 * 1024;

    // `most` bounds one body, `allowance` what it shares its room with, and `engine` closes as the service stops.
    pub fn new(
        allowance: Arc<Allowance>,
        engine: Arc<EngineThreads>,
        addresses: AddressSource,
        most: ByteCount,
    ) -> Self {
        Self {
            allowance,
            engine,
            addresses,
            most,
        }
    }

    // Counted against its client as it arrives, whatever its head says; once the service stops no more is waited for.
    pub async fn read(
        &self,
        client: Client,
        body: &mut BodyDataStream,
    ) -> Result<HeldBody, UnreadBody> {
        let share = self.allowance.share(client)?;
        let mut held = HeldBody::new(share);

        let arriving = async {
            while let Some(data) = body.next().await {
                held.extend(&data?, self.most)?;
            }
            Ok::<_, UnreadBody>(())
        };
        tokio::select! {
            biased;
            arrived = arriving => arrived?,
            () = self.engine.closed() => return Err(UnreadBody::Stopping),
        }

        Ok(held)
    }

    // The rest of a refused body, held by no one: an answer sent while its client still sends is lost to a reset.
    pub async fn discard(&self, peer: Peer, headers: &HeaderMap, body: &mut BodyDataStream) {
        let address = self.addresses.address(peer, headers).unwrap_or(peer.address());
        // An address with every exchange it may have is answered at once, and its connection closes on the body.
        let Ok(_share) = self.allowance.share(Client::Address(address)) else {
            return;
        };

        self.drain(body).await;
    }

    // The same with no share, for a listener that only the services beside this one reach.
    pub async fn drain(&self, body: &mut BodyDataStream) {
        let drained = async {
            let mut left = Self::DISCARD_BYTES;
            while left > 0 {
                let Some(Ok(data)) = body.next().await else {
                    return;
                };
                left = left.saturating_sub(data.len());
            }
        };
        tokio::select! {
            biased;
            () = drained => {}
            () = sleep(Self::DISCARD) => {}
            () = self.engine.closed() => {}
        }
    }
}

// A body's bytes and the share they are counted in, given back together as it is dropped.
pub struct HeldBody {
    bytes: Vec<u8>,
    share: Share,
}

impl HeldBody {
    pub fn new(share: Share) -> Self {
        Self {
            bytes: Vec::new(),
            share,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    // For a route whose answer goes on holding what its body held.
    pub fn into_parts(self) -> (Vec<u8>, Share) {
        (self.bytes, self.share)
    }

    // Its room doubles as it grows, never past `most`, and is asked for before it is taken.
    pub fn extend(&mut self, data: &[u8], most: ByteCount) -> Result<(), UnreadBody> {
        let length = self.bytes.len() + data.len();
        if length > most.get() {
            return Err(UnreadBody::TooLong { most });
        }

        if length > self.bytes.capacity() {
            let room = (2 * self.bytes.capacity()).clamp(length, most.get());
            self.share.hold(room)?;
            self.bytes.reserve_exact(room - self.bytes.len());
        }

        self.bytes.extend_from_slice(data);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use axum::body::{Body, Bytes};
    use futures_util::{FutureExt, stream};
    use sync_core::id::AccountId;
    use sync_http::errors::ShareRefusal;
    use tokio::time::Instant;

    use super::*;

    #[test]
    fn a_body_s_room_doubles_as_it_grows_and_never_passes_its_bound() {
        let allowance = Arc::new(Allowance::new(ByteCount::new(1_000), 2));
        let john = Client::Account(AccountId::new("John Doe").unwrap());
        let most = ByteCount::new(100);

        let mut body = HeldBody::new(allowance.share(john).unwrap());
        let mut rooms = Vec::new();
        for length in [10, 20, 30, 39, 1] {
            body.extend(&vec![b'x'; length], most).unwrap();
            rooms.push((
                body.bytes().len(),
                body.bytes.capacity(),
                body.share.bytes(),
            ));
        }
        let past = body.extend(b"x", most).map_err(|unread| unread.to_string());

        assert_eq!(
            rooms,
            [
                (10, 10, 10),
                (30, 30, 30),
                (60, 60, 60),
                (99, 100, 100),
                (100, 100, 100),
            ]
        );
        assert_eq!(past, Err("the body is longer than 100 bytes".to_owned()));
    }

    #[tokio::test]
    async fn a_caller_holds_as_much_and_sends_as_many_as_it_may_and_no_one_else_waits() {
        let reader = BodyReader::new(
            Arc::new(Allowance::new(ByteCount::new(128 * 1024 * 1024), 2)),
            Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap()),
            AddressSource::Peer,
            ByteCount::new(8 * 1024 * 1024),
        );
        let john = Client::Account(AccountId::new("John Doe").unwrap());
        let jane = Client::Account(AccountId::new("Jane Roe").unwrap());
        let half = Bytes::from(vec![b'x'; 4 * 1024 * 1024]);
        let longest = || {
            let halves = stream::iter([Ok::<_, axum::Error>(half.clone()), Ok(half.clone())]);
            Body::from_stream(halves).into_data_stream()
        };

        let mut johns = Vec::new();
        for _ in 0..8 {
            johns.push(reader.read(john.clone(), &mut longest()).await.unwrap());
        }
        let past_his_bytes = reader.read(john.clone(), &mut longest()).await.err();
        let janes = reader.read(jane, &mut longest()).await;

        for _ in 0..8 {
            let small = Body::from("[]");
            johns.push(reader.read(john.clone(), &mut small.into_data_stream()).await.unwrap());
        }
        let small = Body::from("[]");
        let past_his_exchanges =
            reader.read(john.clone(), &mut small.into_data_stream()).await.err();

        let refused = [past_his_bytes, past_his_exchanges].map(|unread| match unread {
            Some(UnreadBody::NoRoom(refusal)) => refusal,
            other => panic!("the body was not refused for want of room: {other:?}"),
        });
        assert_eq!(
            refused,
            [
                ShareRefusal::ClientHeld {
                    asked: ByteCount::new(72 * 1024 * 1024),
                    bound: Allowance::CLIENT_HELD,
                },
                ShareRefusal::ClientExchanges { most: 16 },
            ]
        );
        assert_eq!(janes.unwrap().bytes().len(), 8 * 1024 * 1024);
    }

    #[tokio::test]
    async fn a_refused_body_is_discarded_to_its_bound_unless_its_address_has_its_exchanges() {
        let allowance = Arc::new(Allowance::new(ByteCount::new(1_000), 2));
        let reader = BodyReader::new(
            Arc::clone(&allowance),
            Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap()),
            AddressSource::Peer,
            ByteCount::new(100),
        );
        let peer = Peer::new("192.0.2.10".parse().unwrap());
        let headers = HeaderMap::new();
        let endless = || {
            let chunk = Bytes::from(vec![b' '; 1024 * 1024]);
            let chunks = stream::repeat_with(move || Ok::<_, axum::Error>(chunk.clone()));
            Body::from_stream(chunks.take(1_000)).into_data_stream()
        };

        let mut refused = endless();
        reader.discard(peer, &headers, &mut refused).await;

        let taken: Vec<Share> = (0..Allowance::CLIENT_EXCHANGES)
            .map(|_| allowance.share(Client::Address(peer.address())).unwrap())
            .collect();
        let mut crowded = endless();
        let at_once = reader.discard(peer, &headers, &mut crowded).now_or_never();
        drop(taken);

        assert_eq!([refused.count().await, crowded.count().await], [992, 1_000]);
        assert_eq!(at_once, Some(()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_body_that_stops_arriving_is_waited_for_five_seconds() {
        let reader = BodyReader::new(
            Arc::new(Allowance::new(ByteCount::new(1_000), 2)),
            Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap()),
            AddressSource::Peer,
            ByteCount::new(100),
        );
        let peer = Peer::new("192.0.2.10".parse().unwrap());
        let begun = Bytes::from("0123456789");
        let stalled = stream::iter([Ok::<_, axum::Error>(begun)]).chain(stream::pending());

        let from = Instant::now();
        let mut body = Body::from_stream(stalled).into_data_stream();
        reader.discard(peer, &HeaderMap::new(), &mut body).await;

        assert_eq!(from.elapsed(), Duration::from_secs(5));
    }
}
