use std::path::Path;

use jiff::Timestamp;
use jiff::tz::{TimeZone, TimeZoneDatabase};

use crate::day::{EpochMillis, LocalDay};
use crate::errors::{DayError, ZoneError};

// The zone tables of the machine: one file that holds them all, as a phone has it, or a folder with a file for each.
#[derive(Debug)]
pub struct ZoneTables(TimeZoneDatabase);

impl ZoneTables {
    pub fn open(place: &Path) -> Result<ZoneTables, ZoneError> {
        let opened = match place.is_dir() {
            true => TimeZoneDatabase::from_dir(place),
            false => TimeZoneDatabase::from_concatenated_path(place),
        };

        opened.map(ZoneTables).map_err(|_| ZoneError::TablesUnread)
    }

    pub fn zone(&self, name: &str) -> Result<Zone, ZoneError> {
        self.0.get(name).map(Zone).map_err(|_| ZoneError::Unknown)
    }
}

// Where the person is, by their phone: what decides which day an instant falls on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone(TimeZone);

impl Zone {
    pub fn day(&self, at: EpochMillis) -> Result<LocalDay, DayError> {
        LocalDay::shown(at, self.offset_seconds(at))
    }

    // How far the zone's clocks are ahead of UTC at an instant. One past either end of the tables has the end's.
    pub fn offset_seconds(&self, at: EpochMillis) -> i32 {
        let told = Timestamp::from_millisecond(at.millis()).unwrap_or(match at.millis() < 0 {
            true => Timestamp::MIN,
            false => Timestamp::MAX,
        });

        self.0.to_offset(told).seconds()
    }

    // The first instant of a day. One that the tables do not reach has their last.
    pub fn start(&self, day: LocalDay) -> EpochMillis {
        let midnight = self.0.to_timestamp(day.date().at(0, 0, 0, 0));

        EpochMillis::new(midnight.unwrap_or(Timestamp::MAX).as_millisecond())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_turns_at_the_zone_s_own_midnight_in_summer_and_in_winter() {
        let tables = ZoneTables::open(Path::new("/usr/share/zoneinfo")).unwrap();
        let berlin = tables.zone("Europe/Berlin").unwrap();
        let day = |millis: i64| berlin.day(EpochMillis::new(millis)).unwrap().text();

        let summer_midnight = 1_782_856_800_000;
        assert_eq!(day(summer_midnight - 1), "2026-06-30");
        assert_eq!(day(summer_midnight), "2026-07-01");

        let winter_midnight = 1_767_222_000_000;
        assert_eq!(day(winter_midnight - 1), "2025-12-31");
        assert_eq!(day(winter_midnight), "2026-01-01");
    }

    #[test]
    fn a_day_starts_at_its_first_instant_even_where_the_clocks_skip_midnight() {
        let tables = ZoneTables::open(Path::new("/usr/share/zoneinfo")).unwrap();
        let start = |zone: &str, day: &str| {
            let zone = tables.zone(zone).unwrap();
            let start = zone.start(LocalDay::new(day).unwrap());

            let before = EpochMillis::new(start.millis() - 1);
            assert_eq!(zone.day(start).unwrap().text(), day);
            assert!(zone.day(before).unwrap().text().as_str() < day);
            start.millis()
        };

        assert_eq!(start("Europe/Berlin", "2026-07-01"), 1_782_856_800_000);
        // Cairo's clocks went from midnight to one o'clock.
        assert_eq!(start("Africa/Cairo", "2026-04-24"), 1_776_981_600_000);
    }

    #[test]
    fn an_instant_past_the_tables_still_falls_on_a_day_of_the_calendar_or_on_none() {
        let tables = ZoneTables::open(Path::new("/usr/share/zoneinfo")).unwrap();
        let utc = tables.zone("Etc/UTC").unwrap();

        let last_moment = EpochMillis::new(253_402_300_799_999);
        assert_eq!(utc.day(last_moment).unwrap().text(), "9999-12-31");

        let next_moment = EpochMillis::new(253_402_300_800_000);
        assert_eq!(utc.day(next_moment), Err(DayError::BeyondCalendar));
        assert_eq!(
            utc.day(EpochMillis::new(i64::MIN)),
            Err(DayError::BeyondCalendar)
        );
    }

    #[test]
    fn tables_that_are_not_there_and_a_zone_they_lack_are_told_apart() {
        let missing = ZoneTables::open(Path::new("/nowhere/tzdata"));
        assert_eq!(missing.unwrap_err(), ZoneError::TablesUnread);

        let tables = ZoneTables::open(Path::new("/usr/share/zoneinfo")).unwrap();
        assert_eq!(tables.zone("Nowhere/Town"), Err(ZoneError::Unknown));
    }
}
