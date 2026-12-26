use crate::clock::ClockReading;
use crate::errors::FrameFault;
use crate::instance::value::Instance;

// What a host gives a call beside its arguments: the instance of its tab, and the clocks read once for the call. A request or a query takes from it what it reads, and what none of them took is a fault of the call: nothing a host hands over is passed by unread.
#[derive(Debug)]
pub struct Given {
    instance: Option<Instance>,
    moment: Option<ClockReading>,
}

impl Given {
    pub fn new(instance: Option<Instance>, moment: Option<ClockReading>) -> Self {
        Self { instance, moment }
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

        Ok(())
    }
}
