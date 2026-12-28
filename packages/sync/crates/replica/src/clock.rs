use sync_core::json::{Json, ObjectBuilder};
use sync_core::limits::{CLOCK_JUMP, HOLD, OFFSET_SAMPLES};
use sync_core::number::Number;

// The device's clocks at one instant: wall ms, monotonic ms and the boot they were read in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockReading {
    wall: u64,
    mono: u64,
    boot: Box<str>,
}

impl ClockReading {
    pub fn new(wall: u64, mono: u64, boot: &str) -> Self {
        Self {
            wall,
            mono,
            boot: boot.into(),
        }
    }

    pub fn wall(&self) -> u64 {
        self.wall
    }

    pub fn mono(&self) -> u64 {
        self.mono
    }

    pub fn boot(&self) -> &str {
        &self.boot
    }

    // When a hold that begins at this reading ends, by the wall clock, which its timer reads.
    pub fn hold_ends(&self) -> u64 {
        let hold = u64::try_from(HOLD.as_millis()).unwrap_or(u64::MAX);
        self.wall.saturating_add(hold).min(Number::MAX_SAFE_COUNT)
    }

    // A stored reading, a member it does not name ignored: an older build reads what a newer one wrote.
    pub fn parse(reading: &Json) -> Option<Self> {
        let wall = reading.get("wall")?.as_number()?.safe_count()?;
        let mono = reading.get("mono")?.as_number()?.safe_count()?;
        let boot = reading.get("boot")?.as_str()?;

        Some(Self::new(wall, mono, boot))
    }

    // Whether the wall clock jumped before a later reading: another boot, or the two clocks apart by more than the bound.
    pub fn jumped(&self, after: &Self) -> bool {
        if self.boot != after.boot {
            return true;
        }

        let wall_moved = i128::from(after.wall) - i128::from(self.wall);
        let mono_moved = i128::from(after.mono) - i128::from(self.mono);
        (wall_moved - mono_moved).unsigned_abs() > CLOCK_JUMP.as_millis()
    }

    pub fn to_json(&self) -> Json {
        let reading = ObjectBuilder::new()
            .count("wall", self.wall)
            .count("mono", self.mono)
            .str("boot", &self.boot);
        reading.object()
    }
}

// One response's estimate of the server's clock against the device's, and the round trip it was taken over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OffsetSample {
    offset: i64,
    rtt: u64,
}

impl OffsetSample {
    pub fn new(offset: i64, rtt: u64) -> Self {
        Self { offset, rtt }
    }

    pub fn parse(sample: &Json) -> Option<Self> {
        let offset = sample.get("offset")?.as_number()?.safe_integer()?;
        let rtt = sample.get("rtt")?.as_number()?.safe_count()?;

        Some(Self::new(offset, rtt))
    }

    pub fn to_json(&self) -> Json {
        let offset = Json::Number(Number::integer(self.offset));
        ObjectBuilder::new().json("offset", offset).count("rtt", self.rtt).object()
    }
}

// What a replica keeps of the server's clock: the last samples, the offset they give and the last receive reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerOffset {
    samples: Vec<OffsetSample>,
    server_offset_ms: i64,
    clock_reading: Option<ClockReading>,
}

impl ServerOffset {
    pub fn new(
        samples: Vec<OffsetSample>,
        server_offset_ms: i64,
        clock_reading: Option<ClockReading>,
    ) -> Self {
        Self {
            samples,
            server_offset_ms,
            clock_reading,
        }
    }

    pub fn samples(&self) -> &[OffsetSample] {
        &self.samples
    }

    pub fn server_offset_ms(&self) -> i64 {
        self.server_offset_ms
    }

    pub fn clock_reading(&self) -> Option<&ClockReading> {
        self.clock_reading.as_ref()
    }

    // Whether the offset tells the server's time at a later reading: something sampled it, and the device's clock has not jumped since.
    pub fn holds_at(&self, now: &ClockReading) -> bool {
        let sampled_at = self.clock_reading.as_ref();
        !self.samples.is_empty() && sampled_at.is_some_and(|sampled| !sampled.jumped(now))
    }

    // The offset after one response: readings that straddle a jump give no sample, and no sample outlives one.
    pub fn sampled(self, server_time: u64, send: &ClockReading, recv: &ClockReading) -> Self {
        if send.jumped(recv) {
            return self;
        }

        let midpoint = (send.wall + recv.wall) / 2;
        let offset = i128::from(server_time) - i128::from(midpoint);
        let sample = OffsetSample::new(offset as i64, recv.mono.saturating_sub(send.mono));

        let straddled = self.clock_reading.as_ref().is_some_and(|stored| stored.jumped(recv));
        let mut samples = if straddled { Vec::new() } else { self.samples };
        samples.push(sample);
        let kept = samples.split_off(samples.len().saturating_sub(OFFSET_SAMPLES));

        // The lowest round trip wins, and the latest among equals: the first minimum met from the end.
        let chosen = kept.iter().rev().min_by_key(|kept_sample| kept_sample.rtt);
        let server_offset_ms = chosen.map_or(self.server_offset_ms, |chosen| chosen.offset);

        Self {
            samples: kept,
            server_offset_ms,
            clock_reading: Some(recv.clone()),
        }
    }
}
