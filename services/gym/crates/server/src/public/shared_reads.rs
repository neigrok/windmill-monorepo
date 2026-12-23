use std::sync::Arc;

use actions::read_shared_log::{ReadSharedLogAction, SharedLog};
use actions::read_shared_workout::ReadSharedWorkoutAction;
use axum::http::HeaderMap;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, REFERRER_POLICY};
use axum::response::{IntoResponse, Response};
use domain::reads::history::{HistoryFilter, HistoryWorkout};
use domain::share::ShareToken;
use serde::Serialize;
use service_shell::line::{Line, Place};
use service_shell::public::answer::{AddressRoom, HeldAnswer};
use storage::log_shares::PgLogShares;
use storage::sets::PgSets;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_core::limits::ByteCount;
use sync_http::allowance::Share;
use sync_http::head::Peer;
use sync_postgres::store::PgStore;
use sync_server::errors::StoreFault;
use tokio::runtime::Handle;
use tokio::task::spawn_blocking;

use crate::errors::ApiError;

// What links open. Whoever has one may ask, so all of it passes one line and is answered from one room, both its own.
pub struct SharedReads {
    room: AddressRoom,
    line: Line,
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
        room: AddressRoom,
        read_workout: ReadSharedWorkoutAction<PgStore, PgWorkouts, PgSets, PgWorkoutShares>,
        read_log: ReadSharedLogAction<PgStore, PgWorkouts, PgSets, PgLogShares>,
    ) -> Self {
        Self {
            room,
            line: Line::new(Self::AT_ONCE),
            read_workout: Arc::new(read_workout),
            read_log: Arc::new(read_log),
        }
    }

    pub async fn read_workout(
        &self,
        peer: Peer,
        headers: &HeaderMap,
        token: ShareToken,
    ) -> Result<(ReaderTurn, HistoryWorkout), ApiError> {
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

    // A share of the room at once or never, then a place in the line, and nothing is read before both.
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
        let share = self.room.share(peer, headers)?;
        let place = self.line.take_place().await?;

        // To its end though its reader hangs up, as its connection is busy till then, and off the threads that serve the rest.
        let runtime = Handle::current();
        let reading = spawn_blocking(move || (runtime.block_on(read), place));
        let (read, place) = reading.await?;
        let read = read?.ok_or_else(ApiError::no_such_link)?;

        let turn = ReaderTurn {
            share,
            _place: place,
        };
        Ok((turn, read))
    }
}

// One reader's turn, which ends once the answer is made, however slowly it is read.
pub struct ReaderTurn {
    share: Share,
    _place: Place,
}

impl ReaderTurn {
    // Kept by no cache, and its address, which holds the token, is told to no other site.
    pub fn answer<T: Serialize>(self, out: &T) -> Result<Response, ApiError> {
        let headers = [
            (CONTENT_TYPE, "application/json"),
            (CACHE_CONTROL, "no-store"),
            (REFERRER_POLICY, "no-referrer"),
        ];
        let answer = HeldAnswer::written(out, self.share)?;

        Ok((headers, answer.into_body()).into_response())
    }
}
