use device_kit::day::EpochMillis;

// That the backend answered `anonymous_ai_unavailable`: on which day of UTC, and which version of the app it answered. A person who is signed out then waits for no door that is known to be shut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShutDoor {
    day: i64,
    version: Box<str>,
}

impl ShutDoor {
    const DAY_MS: i64 = 86_400_000;

    pub fn new(answered_at: EpochMillis, version: &str) -> ShutDoor {
        ShutDoor {
            day: answered_at.millis().div_euclid(ShutDoor::DAY_MS),
            version: version.into(),
        }
    }

    // Any other day opens it, an earlier one too: a clock that was set wrong and then right costs one question and never a day of waiting.
    pub fn is_shut(&self, now: EpochMillis, version: &str) -> bool {
        *self == ShutDoor::new(now, version)
    }

    pub(crate) fn parse(text: &str) -> Option<ShutDoor> {
        let (day, version) = text.split_once('/')?;

        Some(ShutDoor {
            day: day.parse().ok()?,
            version: version.into(),
        })
    }

    pub(crate) fn text(&self) -> String {
        format!("{}/{}", self.day, self.version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The moments at which a phone would ask a door that answers the same each time.
    fn asked_at(moments: &[i64]) -> Vec<i64> {
        let mut shut: Option<ShutDoor> = None;
        let mut asked = Vec::new();
        for moment in moments {
            let now = EpochMillis::new(*moment);
            if !shut.as_ref().is_some_and(|door| door.is_shut(now, "1.0.0")) {
                shut = Some(ShutDoor::new(now, "1.0.0"));
                asked.push(*moment);
            }
        }
        asked
    }

    #[test]
    fn a_shut_door_is_asked_again_on_the_next_day_of_utc_or_by_the_next_version() {
        let last_of_the_day = 86_399_999;
        assert_eq!(
            asked_at(&[0, 1, last_of_the_day, 86_400_000]),
            [0, 86_400_000]
        );

        let door = ShutDoor::new(EpochMillis::new(0), "1.0.0");
        let now = EpochMillis::new(1);
        assert_eq!(
            ["0.9.0", "1.0.0", "1.0.1"].map(|version| door.is_shut(now, version)),
            [false, true, false]
        );
    }

    #[test]
    fn a_clock_set_back_costs_one_question_more() {
        let day = ShutDoor::DAY_MS;

        assert_eq!(
            asked_at(&[100 * day, 3 * day, 3 * day + 1, 3 * day + 2]),
            [100 * day, 3 * day]
        );
        assert_eq!(asked_at(&[1, -1, -2]), [1, -1]);
    }

    #[test]
    fn a_clock_set_forward_costs_one_question_more() {
        let day = ShutDoor::DAY_MS;

        assert_eq!(
            asked_at(&[3 * day, 100 * day, 100 * day + 1, 100 * day + 2]),
            [3 * day, 100 * day]
        );
    }
}
