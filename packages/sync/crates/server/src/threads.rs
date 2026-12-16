use std::future::Future;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{io, panic};

use sync_core::limits::ENGINE_QUEUE;
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::{Semaphore, watch};
use tracing::instrument::WithSubscriber;

use crate::errors::EngineRefusal;

// The threads a service runs its engine on, apart from those its doors read and write on. Work takes its
// turn in the order it came, one turn for each thread; what begins runs to its end, whoever still waits
// for it, so no transaction is dropped half done while the process lives.
pub struct EngineThreads {
    runtime: Option<Runtime>,
    handle: Handle,
    workers: usize,
    places: Arc<Semaphore>,
    turns: Arc<Semaphore>,
    closed: watch::Sender<bool>,
    unclaimed: Arc<AtomicUsize>,
}

impl EngineThreads {
    // A thread for each connection of the store's pool, and as many again for its CPU-bound work.
    pub fn new(workers: NonZeroUsize) -> io::Result<Self> {
        let workers = workers.get();
        let runtime = Builder::new_multi_thread()
            .worker_threads(workers)
            .max_blocking_threads(workers)
            .thread_name("sync-engine")
            .enable_all()
            .build()?;

        Ok(Self {
            handle: runtime.handle().clone(),
            runtime: Some(runtime),
            workers,
            places: Arc::new(Semaphore::new(workers + ENGINE_QUEUE)),
            turns: Arc::new(Semaphore::new(workers)),
            closed: watch::Sender::new(false),
            unclaimed: Arc::default(),
        })
    }

    pub fn workers(&self) -> usize {
        self.workers
    }

    // The work's output once it has had its turn. Dropped while it waits, it never begins and its place is
    // free at once; a panic in it goes on in whoever asked.
    pub async fn run<W>(&self, work: W) -> Result<W::Output, EngineRefusal>
    where
        W: Future<Output: Send> + Send + 'static,
    {
        if self.turns.is_closed() {
            return Err(EngineRefusal::Closed);
        }
        let Ok(place) = Arc::clone(&self.places).try_acquire_owned() else {
            return Err(EngineRefusal::QueueFull);
        };
        let Ok(turn) = Arc::clone(&self.turns).acquire_owned().await else {
            return Err(EngineRefusal::Closed);
        };

        let caller = Arc::new(());
        let waits = Arc::downgrade(&caller);
        let unclaimed = Arc::clone(&self.unclaimed);
        let work = async move {
            let output = work.await;
            if waits.strong_count() == 0 {
                unclaimed.fetch_add(1, Ordering::Relaxed);
            }
            drop(turn);
            drop(place);
            output
        };
        let begun = self.handle.spawn(work.with_current_subscriber());
        match begun.await {
            Ok(output) => Ok(output),
            Err(error) if error.is_panic() => panic::resume_unwind(error.into_panic()),
            Err(_) => Err(EngineRefusal::Closed),
        }
    }

    // No work begins from here on: what waits is refused, what runs goes on.
    pub fn close(&self) {
        self.turns.close();
        self.closed.send_replace(true);
    }

    // Waits until the threads are closed.
    pub async fn closed(&self) {
        let mut closed = self.closed.subscribe();
        let _seen = closed.wait_for(|closed| *closed).await;
    }

    // How much of the work so far ended with no one left to take its output.
    pub fn unclaimed(&self) -> usize {
        self.unclaimed.load(Ordering::Relaxed)
    }

    pub fn running(&self) -> usize {
        self.workers - self.turns.available_permits()
    }

    // Once the threads are closed, waits for the last of the work to end, when every place is free.
    pub async fn finished(&self) {
        let places = self.workers + ENGINE_QUEUE;
        let _free = self.places.acquire_many(places as u32).await;
    }
}

// Work still running is dropped where it next waits, and its transaction with it.
impl Drop for EngineThreads {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
    use tokio::time::timeout;

    use super::*;
    use crate::errors::{ActionFault, Panic};

    // Work that tells when it begins and when it ends, and ends once it is let go.
    struct Work {
        told: UnboundedSender<String>,
        let_go: Arc<Semaphore>,
    }

    impl Work {
        fn new() -> (Self, UnboundedReceiver<String>) {
            let (told, events) = mpsc::unbounded_channel();
            let let_go = Arc::new(Semaphore::new(0));
            (Self { told, let_go }, events)
        }

        fn named(&self, name: &'static str) -> impl Future<Output = &'static str> + Send + 'static {
            let told = self.told.clone();
            let let_go = Arc::clone(&self.let_go);
            async move {
                told.send(format!("{name} began")).unwrap();
                let_go.acquire().await.unwrap().forget();
                told.send(format!("{name} ended")).unwrap();
                name
            }
        }
    }

    #[tokio::test]
    async fn work_waits_its_turn_is_refused_past_the_queue_and_gives_its_place_up_when_let_go_of() {
        let threads = EngineThreads::new(NonZeroUsize::MIN).unwrap();
        let (work, mut events) = Work::new();

        let mut first = Box::pin(threads.run(work.named("first")));
        assert!(timeout(Duration::ZERO, first.as_mut()).await.is_err());
        let mut waiting = Vec::new();
        for _ in 0..ENGINE_QUEUE {
            let mut next = Box::pin(threads.run(work.named("next")));
            assert!(timeout(Duration::ZERO, next.as_mut()).await.is_err());
            waiting.push(next);
        }
        let past = threads.run(work.named("past")).await;

        waiting.clear();
        let mut last = Box::pin(threads.run(work.named("last")));
        assert!(timeout(Duration::ZERO, last.as_mut()).await.is_err());
        work.let_go.add_permits(2);

        assert_eq!(past, Err(EngineRefusal::QueueFull));
        assert_eq!([first.await, last.await], [Ok("first"), Ok("last")]);
        drop(work);
        let mut told = Vec::new();
        while let Some(event) = events.recv().await {
            told.push(event);
        }
        assert_eq!(
            told,
            ["first began", "first ended", "last began", "last ended"]
        );
    }

    #[tokio::test]
    async fn closed_threads_refuse_what_waits_and_finish_what_runs_though_no_one_waits_for_it() {
        let threads = EngineThreads::new(NonZeroUsize::MIN).unwrap();
        let (work, mut events) = Work::new();

        let mut left = Box::pin(threads.run(work.named("left")));
        assert!(timeout(Duration::ZERO, left.as_mut()).await.is_err());
        assert_eq!(events.recv().await.as_deref(), Some("left began"));
        drop(left);
        let mut waiting = Box::pin(threads.run(work.named("waiting")));
        assert!(timeout(Duration::ZERO, waiting.as_mut()).await.is_err());

        threads.close();
        let refused = [waiting.await, threads.run(work.named("late")).await];
        assert!(timeout(Duration::ZERO, threads.finished()).await.is_err());
        assert_eq!(threads.running(), 1);

        work.let_go.add_permits(1);
        threads.finished().await;

        assert_eq!(
            refused,
            [Err(EngineRefusal::Closed), Err(EngineRefusal::Closed)]
        );
        assert_eq!(events.recv().await.as_deref(), Some("left ended"));
        assert_eq!(threads.running(), 0);
    }

    #[tokio::test]
    async fn a_panic_in_the_work_goes_on_in_whoever_asked_and_gives_its_turn_back() {
        let threads = EngineThreads::new(NonZeroUsize::MIN).unwrap();

        let asked = async { Ok(threads.run(async { panic!("a synthetic bug") }).await) };
        let panicked: Result<Result<(), EngineRefusal>, ActionFault> = Panic::catch(asked).await;
        let next = threads.run(async { "next" }).await;

        let panic = Panic::new(&"a synthetic bug");
        assert_eq!(panicked, Err(ActionFault::Panicked(panic)));
        assert_eq!(next, Ok("next"));
    }
}
