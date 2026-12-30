use std::path::Path;
use std::sync::Arc;

use device_app::device;
use device_kit::store::DataPlace;
use device_kit::syncing::orders::AskId;
use sync_replica::instance::presence::Presence;

use crate::sync::{HeardIn, LaneIo, MomentIo, ReceivedIo, ReceivedOut};
use crate::turn::{FailureOut, TurnOut};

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
    pub app_version: String,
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
        let zone_tables = Path::new(&start.zone_tables);
        let start =
            device::DeviceStart::new(presence, &start.boot, &start.app_version, zone_tables);

        Device(device::Device::new(&place, &start))
    }

    pub fn today(&self, zone: String) -> TodayOut {
        let (day, turn) = self.0.today(&zone);

        TodayOut {
            day: day.map(|day| day.text()),
            turn: TurnOut::from(&turn),
        }
    }

    // The clocks, read just before a request is sent and just after its answer is in.
    pub fn moment(&self) -> Result<MomentIo, FailureOut> {
        FailureOut::or_read("device.moment", || MomentIo::from(self.0.moment()))
    }

    // Reads an answer, between the two readings of the clocks around it. It is called outside the lane, since a long one takes a while.
    pub fn receive(
        &self,
        lane: LaneIo,
        ask: u64,
        status: u16,
        body: Vec<u8>,
        sent_at: MomentIo,
        came_at: MomentIo,
    ) -> ReceivedOut {
        let ask = AskId::new(ask);
        let sent_at = sent_at.into();
        let came_at = came_at.into();
        let (heard, turn) = self.0.receive(lane.into(), ask, status, body, sent_at, came_at);

        ReceivedOut {
            received: Arc::new(ReceivedIo(heard)),
            turn: TurnOut::from(&turn),
        }
    }

    // What came from outside, said to the lane it is for.
    pub fn hear(&self, lane: LaneIo, heard: HeardIn) -> TurnOut {
        TurnOut::from(&self.0.hear(lane.into(), heard.into()))
    }

    // One step of a lane that a turn named in `more`.
    pub fn step(&self, lane: LaneIo) -> TurnOut {
        TurnOut::from(&self.0.step(lane.into()))
    }

    // Ends the answers of Coach in a lane that a device left running and nobody will finish.
    pub fn end_abandoned_turns(&self, lane: LaneIo) -> TurnOut {
        TurnOut::from(&self.0.end_abandoned_turns(lane.into()))
    }
}
