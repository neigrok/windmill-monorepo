use sync_core::id::GestureId;

use crate::clock::ClockReading;
use crate::errors::FrameFault;
use crate::instance::value::Instance;

// What a host gives a call beside its arguments: the instance of its tab, the clocks read once for the call, the gesture ids it minted for it, and random bytes. A request or a query takes from it what it reads, and what none of them took is a fault of the call: nothing a host hands over is passed by unread.
#[derive(Debug)]
pub struct Given {
    instance: Option<Instance>,
    moment: Option<ClockReading>,
    gesture_ids: Option<Vec<GestureId>>,
    draws: Option<Vec<u8>>,
}

impl Given {
    pub fn new(
        instance: Option<Instance>,
        moment: Option<ClockReading>,
        gesture_ids: Option<Vec<GestureId>>,
        draws: Option<Vec<u8>>,
    ) -> Self {
        Self {
            instance,
            moment,
            gesture_ids,
            draws,
        }
    }

    // The instance, for a call that reads it. One handed none has not said whose tab asks.
    pub fn take_instance(&mut self) -> Result<Instance, FrameFault> {
        let missing = FrameFault::shape("args.instance", "the instance its host holds");
        self.instance.take().ok_or(missing)
    }

    // The clocks' reading, for a call that reads it. One handed none has not said when it was made.
    pub fn take_moment(&mut self) -> Result<ClockReading, FrameFault> {
        let missing = FrameFault::shape("args.moment", "the clocks' reading its host took");
        self.moment.take().ok_or(missing)
    }

    // The gesture ids its host minted, for a call that may name a gesture: none of them yet, where the host waits to be asked.
    pub fn take_gesture_ids(&mut self) -> Result<Vec<GestureId>, FrameFault> {
        let missing = FrameFault::shape(
            "args.gestureIds",
            "the gesture ids its host minted for it, which may be none",
        );
        self.gesture_ids.take().ok_or(missing)
    }

    // The random bytes its host drew, for a call that may mint a record's id: none of them yet, where the host waits to be asked.
    pub fn take_draws(&mut self) -> Result<Vec<u8>, FrameFault> {
        let missing = FrameFault::shape(
            "args.draws",
            "the random bytes its host drew for it, which may be none",
        );
        self.draws.take().ok_or(missing)
    }

    // Whether the call read all it was given: the first member nobody took is at fault, at its own place.
    pub fn finish(self) -> Result<(), FrameFault> {
        if self.instance.is_some() {
            return Err(FrameFault::shape(
                "args.instance",
                "no instance: its call reads none",
            ));
        }
        if self.moment.is_some() {
            return Err(FrameFault::shape(
                "args.moment",
                "no moment: its call reads none",
            ));
        }
        if self.gesture_ids.is_some() {
            return Err(FrameFault::shape(
                "args.gestureIds",
                "no gesture ids: its call names no gesture",
            ));
        }
        if self.draws.is_some() {
            return Err(FrameFault::shape(
                "args.draws",
                "no random bytes: its call mints no id",
            ));
        }

        Ok(())
    }
}
