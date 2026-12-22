use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use binding::calls::built::{BuiltCall, CallAnswer};
use binding::calls::planned::{PlannedCall, PlannedRefusal};
use domain::ids::{AccountId, RequestId};

use crate::errors::CallFailure;

// The engine's staged server-origin calls, under the request they were sent with, their work holding its place.
pub trait ServerCalls: Send + Sync {
    fn call<C: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
        place: Arc<CallPlace>,
    ) -> impl Future<Output = Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure>> + Send;
}

// The engine's server-origin calls whose admits one plan fixed; a first admit that declined fails `Declined`.
pub trait PlannedCalls: Send + Sync {
    fn call<C: PlannedCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> impl Future<Output = Result<CallAnswer<String, PlannedRefusal>, CallFailure>> + Send;
}

// How many long engine calls of one kind run at once: a quarter of the engine's workers and never less than one.
pub struct CallCeiling {
    most: usize,
    running: AtomicUsize,
}

impl CallCeiling {
    pub fn new(workers: usize) -> CallCeiling {
        CallCeiling {
            most: (workers / 4).max(1),
            running: AtomicUsize::new(0),
        }
    }

    pub fn most(&self) -> usize {
        self.most
    }

    // A place for one call while fewer than `most` run, shared with its work and freed by the last holder.
    pub fn take(self: &Arc<Self>) -> Option<Arc<CallPlace>> {
        let taken = self.running.try_update(Ordering::SeqCst, Ordering::SeqCst, |running| {
            (running < self.most).then_some(running + 1)
        });

        taken.ok().map(|_| {
            Arc::new(CallPlace {
                ceiling: Arc::clone(self),
            })
        })
    }
}

// One running call's place under its ceiling.
pub struct CallPlace {
    ceiling: Arc<CallCeiling>,
}

impl Drop for CallPlace {
    fn drop(&mut self) {
        self.ceiling.running.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ceiling_holds_a_quarter_of_the_workers_and_one_at_least_and_frees_a_place_once_its_work_lets_go()
     {
        let eight = Arc::new(CallCeiling::new(8));
        let three = Arc::new(CallCeiling::new(3));

        let first = eight.take();
        let second = eight.take();
        let third = eight.take();

        let work = second.as_ref().map(Arc::clone);
        drop(second);
        let while_the_work_runs = eight.take();
        drop(work);
        let once_the_work_ends = eight.take();

        let taken_of_three = [three.take(), three.take()].map(|place| place.is_some());

        assert_eq!([eight.most(), three.most()], [2, 1]);
        assert_eq!(
            [first, third, while_the_work_runs, once_the_work_ends].map(|place| place.is_some()),
            [true, false, false, true]
        );
        assert_eq!(taken_of_three, [true, false]);
    }
}
