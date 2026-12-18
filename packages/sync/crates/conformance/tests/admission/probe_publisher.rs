use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use sync_memory::publisher::MemoryPublisher;
use sync_server::ports::publisher::{Frame, Publisher};

// Every frame the engine published, in order; the next publication can be held, as a slow socket would hold it.
pub(crate) struct ProbePublisher {
    published: MemoryPublisher,
    hold: Mutex<Option<Arc<HeldPublication>>>,
}

// A publication held where the test meets it: it arrives, then waits there until the test releases it.
pub(crate) struct HeldPublication {
    stage: Mutex<Stage>,
    moved: Condvar,
}

enum Stage {
    Armed,
    Arrived,
    Released,
}

impl ProbePublisher {
    pub(crate) fn new() -> Self {
        Self {
            published: MemoryPublisher::new(),
            hold: Mutex::new(None),
        }
    }

    pub(crate) fn frames(&self) -> Vec<Frame> {
        self.published.frames()
    }

    pub(crate) fn hold_next(&self) -> Arc<HeldPublication> {
        let publication = Arc::new(HeldPublication::new());
        *self.hold.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&publication));

        publication
    }
}

impl Publisher for ProbePublisher {
    fn publish(&self, frames: &[Frame]) {
        let hold = self.hold.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(publication) = hold {
            publication.hold();
        }

        self.published.publish(frames);
    }
}

impl HeldPublication {
    pub(crate) fn new() -> Self {
        Self {
            stage: Mutex::new(Stage::Armed),
            moved: Condvar::new(),
        }
    }

    // The publisher's side: it says it has arrived, then waits for the release.
    pub(crate) fn hold(&self) {
        let mut stage = self.stage.lock().unwrap_or_else(PoisonError::into_inner);
        *stage = Stage::Arrived;
        self.moved.notify_all();

        let _released = self
            .moved
            .wait_while(stage, |stage| match stage {
                Stage::Armed | Stage::Arrived => true,
                Stage::Released => false,
            })
            .unwrap_or_else(PoisonError::into_inner);
    }

    // The test's side: the publication arrives within `bound`, or the case fails and says so.
    pub(crate) fn wait_arrival(&self, bound: Duration) {
        let stage = self.stage.lock().unwrap_or_else(PoisonError::into_inner);
        let (stage, waited) = self
            .moved
            .wait_timeout_while(stage, bound, |stage| match stage {
                Stage::Armed => true,
                Stage::Arrived | Stage::Released => false,
            })
            .unwrap_or_else(PoisonError::into_inner);
        drop(stage);

        assert!(
            !waited.timed_out(),
            "no publication arrived within {bound:?}"
        );
    }

    pub(crate) fn release(&self) {
        *self.stage.lock().unwrap_or_else(PoisonError::into_inner) = Stage::Released;
        self.moved.notify_all();
    }
}
