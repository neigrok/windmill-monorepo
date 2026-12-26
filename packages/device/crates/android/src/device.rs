use device_app::device;

use crate::turn::TurnOut;

#[derive(uniffi::Object)]
pub struct Device(device::Device);

#[uniffi::export]
impl Device {
    #[uniffi::constructor]
    pub fn new() -> Device {
        Device(device::Device::new())
    }

    pub fn step(&self) -> TurnOut {
        TurnOut::from(self.0.step())
    }
}

impl Default for Device {
    fn default() -> Self {
        Self::new()
    }
}
