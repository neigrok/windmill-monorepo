#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    ms: u64,
    counter: u32,
    actor: String,
}

impl Stamp {
    pub fn new(ms: u64, counter: u32, actor: &str) -> Stamp {
        Stamp {
            ms,
            counter,
            actor: actor.to_owned(),
        }
    }

    pub fn ms(&self) -> u64 {
        self.ms
    }

    pub fn counter(&self) -> u32 {
        self.counter
    }

    pub fn actor(&self) -> &str {
        &self.actor
    }

    pub fn epoch_millis(&self) -> EpochMillis {
        EpochMillis::new(self.ms)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RecordStamp {
    Unstamped,
    Minted(Stamp),
}

impl RecordStamp {
    pub fn minted(&self) -> Option<&Stamp> {
        match self {
            RecordStamp::Unstamped => None,
            RecordStamp::Minted(stamp) => Some(stamp),
        }
    }

    // The stamp as the engine writes it, `ms:counter:actor`; an unstamped record's is the zero stamp, `0:0:`.
    pub fn text(&self) -> String {
        match self {
            RecordStamp::Unstamped => "0:0:".to_owned(),
            RecordStamp::Minted(stamp) => {
                format!("{}:{}:{}", stamp.ms(), stamp.counter(), stamp.actor())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochMillis(u64);

impl EpochMillis {
    pub fn new(millis: u64) -> EpochMillis {
        EpochMillis(millis)
    }

    pub fn millis(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DatedStamp {
    stamp: Stamp,
    at: Option<EpochMillis>,
}

impl DatedStamp {
    pub(crate) fn new(stamp: Stamp, at: Option<EpochMillis>) -> DatedStamp {
        DatedStamp { stamp, at }
    }

    pub(crate) fn at(&self) -> Option<EpochMillis> {
        self.at
    }

    pub(crate) fn latest(
        first: Option<DatedStamp>,
        second: Option<DatedStamp>,
    ) -> Option<DatedStamp> {
        match (first, second) {
            (Some(first), Some(second)) if first.stamp < second.stamp => Some(second),
            (Some(first), _) => Some(first),
            (None, second) => second,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_order_by_milliseconds_then_counter_then_actor_bytes_after_an_unstamped_record() {
        let mut stamps = vec![
            Stamp::new(2000, 0, "john"),
            Stamp::new(1000, 1, "john"),
            Stamp::new(1000, 0, "john"),
            Stamp::new(1000, 0, "John"),
        ];
        let mut record_stamps = vec![
            RecordStamp::Minted(Stamp::new(2000, 0, "john")),
            RecordStamp::Unstamped,
        ];

        stamps.sort();
        record_stamps.sort();

        assert_eq!(
            stamps,
            [
                Stamp::new(1000, 0, "John"),
                Stamp::new(1000, 0, "john"),
                Stamp::new(1000, 1, "john"),
                Stamp::new(2000, 0, "john"),
            ]
        );
        assert_eq!(
            record_stamps,
            [
                RecordStamp::Unstamped,
                RecordStamp::Minted(Stamp::new(2000, 0, "john")),
            ]
        );
    }
}
