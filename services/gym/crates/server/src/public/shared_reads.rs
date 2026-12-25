use std::sync::Arc;

use actions::read_shared_log::{ReadSharedLogAction, SharedLog};
use actions::read_shared_workout::ReadSharedWorkoutAction;
use axum::http::HeaderMap;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, REFERRER_POLICY};
use axum::response::{IntoResponse, Response};
use domain::reads::history::HistoryFilter;
use domain::reads::shared_workout::SharedWorkout;
use domain::share::ShareToken;
use serde::Serialize;
use service_shell::public::heavy_reads::{HeavyReads, ReadTurn};
use storage::log_shares::PgLogShares;
use storage::sets::PgSets;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_core::limits::ByteCount;
use sync_http::head::{AddressSource, Peer};
use sync_postgres::store::PgStore;
use sync_server::client::Client;
use sync_server::errors::StoreFault;

use crate::errors::ApiError;

// What links open. Whoever has one may ask, so all of it passes one line and is answered from one room, both its own.
pub struct SharedReads {
    reads: HeavyReads,
    addresses: AddressSource,
    read_workout: Arc<ReadSharedWorkoutAction<PgStore, PgWorkouts, PgSets, PgWorkoutShares>>,
    read_log: Arc<ReadSharedLogAction<PgStore, PgWorkouts, PgSets, PgLogShares>>,
}

impl SharedReads {
    // A read may load the whole log, and holds one of the doors' connections: the tools take two, and a phone needs one.
    pub const AT_ONCE: usize = 1;

    // What the answers hold until they are read, of which the fullest page of a log takes over 1 MiB.
    pub const HELD: ByteCount = ByteCount::new(16 * 1024 * 1024);
    pub const ADDRESS_HELD: ByteCount = ByteCount::new(4 * 1024 * 1024);

    // Requests of one address, waiting, read or answered: a page of a shared log asks two at once.
    pub const ADDRESS_REQUESTS: usize = 8;

    pub fn new(
        reads: HeavyReads,
        addresses: AddressSource,
        read_workout: ReadSharedWorkoutAction<PgStore, PgWorkouts, PgSets, PgWorkoutShares>,
        read_log: ReadSharedLogAction<PgStore, PgWorkouts, PgSets, PgLogShares>,
    ) -> Self {
        Self {
            reads,
            addresses,
            read_workout: Arc::new(read_workout),
            read_log: Arc::new(read_log),
        }
    }

    pub async fn read_workout(
        &self,
        peer: Peer,
        headers: &HeaderMap,
        token: ShareToken,
    ) -> Result<(ReaderTurn, SharedWorkout), ApiError> {
        let action = Arc::clone(&self.read_workout);
        let read = async move { action.run(&token).await };

        self.read_in_turn(peer, headers, read).await
    }

    pub async fn read_log(
        &self,
        peer: Peer,
        headers: &HeaderMap,
        token: ShareToken,
        asked: HistoryFilter,
    ) -> Result<(ReaderTurn, SharedLog), ApiError> {
        let action = Arc::clone(&self.read_log);
        let read = async move { action.run(&token, asked).await };

        self.read_in_turn(peer, headers, read).await
    }

    // By the address the request comes from. One with no address of its own is the peer's.
    async fn read_in_turn<T, R>(
        &self,
        peer: Peer,
        headers: &HeaderMap,
        read: R,
    ) -> Result<(ReaderTurn, T), ApiError>
    where
        T: Send + 'static,
        R: Future<Output = Result<Option<T>, StoreFault>> + Send + 'static,
    {
        let address = self.addresses.address(peer, headers).unwrap_or(peer.address());
        let (turn, read) = self.reads.read(Client::Address(address), read).await?;
        let read = read?.ok_or_else(ApiError::no_such_link)?;

        Ok((ReaderTurn(turn), read))
    }
}

// One reader's turn, by which alone what a link opens is answered.
pub struct ReaderTurn(ReadTurn);

impl ReaderTurn {
    // Kept by no cache, and its address, which holds the token, is told to no other site.
    pub fn answer<T: Serialize>(self, out: &T) -> Result<Response, ApiError> {
        let headers = [
            (CONTENT_TYPE, "application/json"),
            (CACHE_CONTROL, "no-store"),
            (REFERRER_POLICY, "no-referrer"),
        ];
        let answer = self.0.answer(out)?;

        Ok((headers, answer.into_body()).into_response())
    }
}
