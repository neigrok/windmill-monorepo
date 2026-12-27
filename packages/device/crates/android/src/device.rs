use std::path::Path;

use device_app::device;
use device_kit::store::DataPlace;
use sync_replica::instance::presence::Presence;

use crate::turn::TurnOut;

// What only the phone knows as its app starts.
#[derive(uniffi::Record)]
#[uniffi(name = "DeviceStart")]
pub struct DeviceStartIn {
    // The folder a backup copies, and the one no backup holds.
    pub backed_up: String,
    pub left_out: String,
    // Whether a person is there, or the system woke the app alone.
    pub is_present: bool,
    // The phone's count of its own starts.
    pub boot: String,
    pub zone_tables: String,
}

// The day where the phone is, or none where its tables do not say.
#[derive(uniffi::Record)]
#[uniffi(name = "Today")]
pub struct TodayOut {
    pub day: Option<String>,
    pub turn: TurnOut,
}

#[derive(uniffi::Object)]
pub struct Device(pub(crate) device::Device);

#[uniffi::export]
impl Device {
    #[uniffi::constructor]
    pub fn new(start: DeviceStartIn) -> Device {
        let place = DataPlace::new(Path::new(&start.backed_up), Path::new(&start.left_out));
        let presence = Presence::new(start.is_present);
        let start = device::DeviceStart::new(presence, &start.boot, Path::new(&start.zone_tables));

        Device(device::Device::new(&place, &start))
    }

    pub fn today(&self, zone: String) -> TodayOut {
        let (day, turn) = self.0.today(&zone);

        TodayOut {
            day: day.map(|day| day.text()),
            turn: TurnOut::from(&turn),
        }
    }

    pub fn step(&self) -> TurnOut {
        TurnOut::from(&self.0.step())
    }
}
