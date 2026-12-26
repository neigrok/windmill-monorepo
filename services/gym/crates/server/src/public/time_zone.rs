use jiff::Timestamp;
use jiff::tz::TimeZone;
use product_gym::time::{EpochMillis, Zone};

use crate::errors::SentError;

// The zone whose calendar a reader's months are, by its name in the IANA database.
pub struct ReaderZone(TimeZone);

impl ReaderZone {
    pub const UTC: ReaderZone = ReaderZone(TimeZone::UTC);

    pub fn new(name: &str) -> Result<ReaderZone, SentError> {
        TimeZone::get(name).map(ReaderZone).map_err(|_| SentError::TimeZone)
    }
}

impl Zone for ReaderZone {
    // Every instant a log holds is one a timestamp does.
    fn offset_seconds(&self, at: EpochMillis) -> i32 {
        let at = Timestamp::from_millisecond(at.millis().cast_signed()).unwrap_or(Timestamp::MAX);
        self.0.to_offset(at).seconds()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_s_offset_is_the_one_its_clocks_show_at_the_instant() {
        let offset = |name: &str, at: u64| {
            let zone = ReaderZone::new(name).map_err(|refused| refused.to_string())?;
            Ok(zone.offset_seconds(EpochMillis::new(at)))
        };
        let january = 1_767_225_600_000;
        let july = 1_782_864_000_000;

        assert_eq!(
            [
                offset("Europe/Paris", january),
                offset("Europe/Paris", july),
                offset("Asia/Kolkata", july),
                offset("Atlantis/Capital", july),
            ],
            [
                Ok(3_600),
                Ok(7_200),
                Ok(19_800),
                Err("timeZone is no zone of the IANA database, such as Europe/Paris".to_owned()),
            ]
        );
    }
}
