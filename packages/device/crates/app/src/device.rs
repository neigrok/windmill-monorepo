use crate::entry::Entry;
use crate::report::CallName;
use crate::turn::Turn;

// A phone's app below its screens. It holds no store yet, so no step of it stands undone.
#[derive(Debug)]
pub struct Device {
    entry: Entry,
}

impl Device {
    pub fn new() -> Device {
        Device {
            entry: Entry::new(),
        }
    }

    pub fn step(&self) -> Turn {
        Turn::from(self.entry.run(CallName::new("device.step"), Turn::default))
    }
}

impl Default for Device {
    fn default() -> Self {
        Self::new()
    }
}
