use std::sync::Arc;

use actions::read_shared_log::{ReadSharedLogAction, SharedLog};
use actions::read_shared_workout::ReadSharedWorkoutAction;
use actions::reads::LogTurns;
use axum::http::HeaderMap;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, REFERRER_POLICY};
use axum::response::{IntoResponse, Response};
use product_gym::reads::history::HistoryFilter;
use product_gym::reads::shared_workout::SharedWorkout;
use product_gym::share::ShareToken;
use serde::Serialize;
use service_shell::line::Place;
use service_shell::public::heavy_reads::{HeavyReads, ReadTurn};
use storage::log_shares::PgLogShares;
use storage::sets::PgSets;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_core::limits::ByteCount;
use sync_http::head::{AddressSource, Peer};
use sync_postgres::store::PgStore;
use sync_server::client::Client;

use crate::errors::ApiError;
use crate::log_line::LogLine;

// What links open. Whoever has one may ask, so all of it passes one line and is answered from one room, both its own.
pub struct SharedReads {
    reads: HeavyReads,
    log_line: Arc<LogLine>,
    addresses: AddressSource,
    read_workout: Arc<ReadSharedWorkoutAction<PgStore, PgWorkouts, PgSets, PgWorkoutShares>>,
    read_log: Arc<ReadSharedLogAction<PgStore, PgWorkouts, PgSets, PgLogShares>>,
}

impl SharedReads {
    // So at most one stranger stands before a log's owner in the line to it, and takes one of the doors' connections.
    pub const AT_ONCE: usize = 1;

    // What the answers hold until they are read, of which the fullest page of a log takes over 1 MiB.
    pub const HELD: ByteCount = ByteCount::new(16 * 1024 * 1024);
    pub const ADDRESS_HELD: ByteCount = ByteCount::new(4 * 1024 * 1024);

    // Requests of one address, waiting, read or answered: a page of a shared log asks two at once.
    pub const ADDRESS_REQUESTS: usize = 8;

    pub fn new(
        reads: HeavyReads,
        log_line: Arc<LogLine>,
        addresses: AddressSource,
        read_workout: ReadSharedWorkoutAction<PgStore, PgWorkouts, PgSets, PgWorkoutShares>,
        read_log: ReadSharedLogAction<PgStore, PgWorkouts, PgSets, PgLogShares>,
    ) -> Self {
        Self {
            reads,
            log_line,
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
        let read = async move { Ok(action.run(&token).await?) };

        let (turn, workout) = self.read_in_turn(peer, headers, read).await?;
        let turn = ReaderTurn {
            turn,
            _log_turn: None,
        };
        Ok((turn, workout))
    }

    pub async fn read_log(
        &self,
        peer: Peer,
        headers: &HeaderMap,
        token: ShareToken,
        asked: HistoryFilter,
    ) -> Result<(ReaderTurn, SharedLog), ApiError> {
        let action = Arc::clone(&self.read_log);
        let log_line = Arc::clone(&self.log_line);
        let read = async move {
            let log_turn = log_line.take().await?;
            let log = action.run(&token, asked).await?;
            Ok(log.map(|log| (log_turn, log)))
        };

        let (turn, (log_turn, log)) = self.read_in_turn(peer, headers, read).await?;
        let turn = ReaderTurn {
            turn,
            _log_turn: Some(log_turn),
        };
        Ok((turn, log))
    }

    // By the address the request comes from. One with no address of its own is the peer's.
    async fn read_in_turn<T, R>(
        &self,
        peer: Peer,
        headers: &HeaderMap,
        read: R,
    ) -> Result<(ReadTurn, T), ApiError>
    where
        T: Send + 'static,
        R: Future<Output = Result<Option<T>, ApiError>> + Send + 'static,
    {
        let address = self.addresses.address(peer, headers).unwrap_or(peer.address());
        let (turn, read) = self.reads.read(Client::Address(address), read).await?;
        let read = read?.ok_or_else(ApiError::no_such_link)?;

        Ok((turn, read))
    }
}

// One reader's turn, by which alone what a link opens is answered, and its log's, which ends with it.
pub struct ReaderTurn {
    turn: ReadTurn,
    _log_turn: Option<Place>,
}

impl ReaderTurn {
    // Kept by no cache, and its address, which holds the token, is told to no other site.
    pub fn answer<T: Serialize>(self, out: &T) -> Result<Response, ApiError> {
        let headers = [
            (CONTENT_TYPE, "application/json"),
            (CACHE_CONTROL, "no-store"),
            (REFERRER_POLICY, "no-referrer"),
        ];
        let answer = self.turn.answer(out)?;

        Ok((headers, answer.into_body()).into_response())
    }
}
