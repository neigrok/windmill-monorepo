use std::sync::Arc;

use serde::Serialize;
use sync_http::allowance::{Allowance, Share};
use sync_server::client::Client;
use tokio::runtime::Handle;
use tokio::task::spawn_blocking;

use crate::errors::UnservedRead;
use crate::line::{Line, Place};
use crate::public::answer::HeldAnswer;

// Reads that each take much of the memory and one of the doors' connections: one line lets a few through at once, and a room of their own holds their answers.
pub struct HeavyReads {
    room: Arc<Allowance>,
    line: Line,
}

impl HeavyReads {
    pub fn new(room: Arc<Allowance>, at_once: usize) -> Self {
        Self {
            room,
            line: Line::new(at_once),
        }
    }

    // A share of the room at once or never, then a place in the line, and nothing is read before both.
    pub async fn read<T: Send + 'static>(
        &self,
        client: Client,
        read: impl Future<Output = T> + Send + 'static,
    ) -> Result<(ReadTurn, T), UnservedRead> {
        let share = self.room.share(client)?;
        let place = self.line.take_place().await?;

        // To its end though its reader hangs up, as its connection is busy till then, and off the threads that serve the rest.
        let runtime = Handle::current();
        let reading = spawn_blocking(move || (runtime.block_on(read), place));
        let (read, place) = reading.await?;

        let turn = ReadTurn {
            share,
            _place: place,
        };
        Ok((turn, read))
    }
}

// The turn of what was read, which ends once the answer is made, however slowly that is taken.
pub struct ReadTurn {
    share: Share,
    _place: Place,
}

impl ReadTurn {
    pub fn answer<T: Serialize>(self, out: &T) -> Result<HeldAnswer, UnservedRead> {
        Ok(HeldAnswer::written(out, self.share)?)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::AccountId;
    use sync_core::limits::ByteCount;
    use tokio::sync::oneshot;
    use tokio::time::{advance, pause, resume};

    use super::*;

    fn client(name: &str) -> Client {
        Client::Account(AccountId::new(name).unwrap())
    }

    // One read at once, and of one client's one that is read beside one that waits.
    fn reads() -> Arc<HeavyReads> {
        let doors = Allowance::new(ByteCount::new(1), 2);
        let room = doors.beside(ByteCount::new(20), ByteCount::new(10), 2);
        Arc::new(HeavyReads::new(Arc::new(room), 1))
    }

    #[tokio::test]
    async fn a_read_keeps_its_place_to_its_end_though_its_reader_is_gone_and_the_next_wait_for_it()
    {
        let reads = reads();
        let (begun, has_begun) = oneshot::channel();
        let (go_on, may_go_on) = oneshot::channel::<()>();
        let long = async move {
            begun.send(()).unwrap();
            may_go_on.await.unwrap();
        };
        let reader = tokio::spawn({
            let reads = Arc::clone(&reads);
            async move { reads.read(client("John"), long).await.map(|_| ()) }
        });
        has_begun.await.unwrap();

        // The wait alone is skipped.
        let mut impatient = Box::pin(reads.read(client("John"), async {}));
        assert!(futures_util::poll!(&mut impatient).is_pending());
        pause();
        advance(Line::PATIENCE).await;
        resume();
        let impatient = impatient.await.map(|_| ());

        reader.abort();
        reader.await.unwrap_err();
        let mut waiting = Box::pin(reads.read(client("Jane"), async { "Small answer" }));
        let is_waiting = futures_util::poll!(&mut waiting).is_pending();
        go_on.send(()).unwrap();
        let (_, read) = waiting.await.unwrap();

        assert_eq!(
            impatient.unwrap_err().to_string(),
            "no place came free within 10 s in a line that lets 1 through at once"
        );
        assert!(is_waiting);
        assert_eq!(read, "Small answer");
    }

    #[tokio::test]
    async fn an_answer_is_held_until_it_is_let_go_and_a_client_past_its_share_is_refused_at_once() {
        let reads = reads();
        let answer = async |name: &str| {
            let (turn, read) = reads.read(client(name), async { "x".repeat(6) }).await?;
            turn.answer(&read)
        };

        let unread = answer("John").await.unwrap();
        let second = answer("John").await.map(|_| ()).unwrap_err().to_string();
        let another = answer("Jane").await.unwrap();
        let past_the_room = answer("Mary").await.map(|_| ()).unwrap_err().to_string();

        let short = async || reads.read(client("John"), async {}).await;
        let (waiting, _) = short().await.unwrap();
        let past_its_requests = short().await.map(|_| ()).unwrap_err().to_string();
        drop((waiting, unread));
        let once_read = answer("John").await.is_ok();

        assert_eq!(
            [second, past_the_room, past_its_requests],
            [
                "its client would hold 16 bytes of the 10 it may",
                "the doors would hold 24 bytes of the 20 they may",
                "its client has 2 exchanges under way already",
            ],
        );
        assert!(once_read);
        drop(another);
    }

    #[tokio::test]
    async fn a_read_that_panics_gives_its_place_back_and_is_told_as_reported() {
        let reads = reads();

        let panicked = reads.read(client("John"), async { panic!("Big panic") }).await;
        let unserved = panicked.map(|_: (ReadTurn, ())| ()).unwrap_err();
        let next = reads.read(client("John"), async { "Small answer" }).await;

        assert_eq!(unserved.to_string(), "the read ended before its answer");
        assert_eq!(next.unwrap().1, "Small answer");
    }
}
