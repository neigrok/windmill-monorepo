use std::path::Path;

use device_app::device;
use device_kit::store::DataPlace;
use sync_replica::instance::presence::Presence;

use crate::turn::{FailureOut, TurnOut};

#[derive(uniffi::Object)]
pub struct Device(device::Device);

#[uniffi::export]
impl Device {
    // The folder a backup copies, the one no backup holds, and whether a person is there or the system woke the app alone.
    #[uniffi::constructor]
    pub fn new(
        backed_up: String,
        left_out: String,
        is_present: bool,
    ) -> Result<Device, FailureOut> {
        let place = DataPlace::new(Path::new(&backed_up), Path::new(&left_out));
        let opened = device::Device::new(&place, Presence::new(is_present));

        opened.map(Device).map_err(|report| FailureOut::from(&report))
    }

    pub fn step(&self) -> TurnOut {
        TurnOut::from(self.0.step())
    }
}
