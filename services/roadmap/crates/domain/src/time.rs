#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    ms: u64,
    counter: u32,
    actor: String,
}

impl Stamp {
    pub const UNSET: Stamp = Stamp {
        ms: 0,
        counter: 0,
        actor: String::new(),
    };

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

    pub fn is_set(&self) -> bool {
        *self != Stamp::UNSET
    }

    pub fn epoch_millis(&self) -> EpochMillis {
        EpochMillis::new(self.ms)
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

#[derive(Clone, Debug)]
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
    fn stamps_order_by_milliseconds_then_counter_then_actor_bytes() {
        let mut stamps = vec![
            Stamp::new(2000, 0, "john"),
            Stamp::new(1000, 1, "john"),
            Stamp::new(1000, 0, "john"),
            Stamp::new(1000, 0, "John"),
            Stamp::UNSET,
        ];

        stamps.sort();

        assert_eq!(
            stamps,
            [
                Stamp::UNSET,
                Stamp::new(1000, 0, "John"),
                Stamp::new(1000, 0, "john"),
                Stamp::new(1000, 1, "john"),
                Stamp::new(2000, 0, "john"),
            ]
        );
        assert_eq!(
            stamps.iter().map(Stamp::is_set).collect::<Vec<_>>(),
            [false, true, true, true, true]
        );
    }
}
