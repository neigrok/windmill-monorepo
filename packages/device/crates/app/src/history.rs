use device_gym::acts::GymAct;
use device_gym::errors::Refused;
use device_gym::history::past::History;
use device_gym::history::weigh_ins::WeighInSave;
use device_gym::picture::GymPicture;
use device_kit::acts::Held;
use device_kit::day::LocalDay;

use crate::device::Device;
use crate::report::CallName;
use crate::turn::{Answer, End, Turn};

impl Device {
    // The log of the gym as it was read, by the calendar of the zone the phone is in. None where the log could not be read, which was told as the gym was, where that has not read it yet, or where nobody can say what day it is.
    pub fn history(&self, gym: &Held<GymPicture>, zone: &str) -> (Option<History>, Turn) {
        let Some(logbook) = gym.shown().logbook() else {
            return (None, Turn::default());
        };

        let call = CallName::new("gym.history");
        let (history, turn) = self.in_zone(call, zone, |zone| {
            History::new(logbook, gym.shown().program().catalogue(), zone)
        });
        let Some(history) = history else {
            return (None, turn);
        };

        // A log that nobody can say this of is shown all the same.
        let (unsent, told) =
            self.gym.read(call, |gym| Ok(gym.unsent_workouts(&self.app_version)?.ok()));
        let history = match unsent {
            Some(unsent) => history.with_unsent(&unsent),
            None => history,
        };
        (Some(history), turn.followed_by(told))
    }

    // What the person weighed on a day that has come where they are. It takes the place of the day's weigh-in, if there is one.
    pub fn save_weigh_in(
        &self,
        gym: &Held<GymPicture>,
        zone: &str,
        day: LocalDay,
        kg: f64,
    ) -> Answer<Refused> {
        let (today, turn) = self.today(zone);
        let Some(today) = today else {
            return Answer::new(End::NotWritten, turn);
        };

        self.gym.act(
            CallName::new("gym.save_weigh_in"),
            self.gym_plan(gym),
            || WeighInSave::new(day, kg, today).map(GymAct::SaveWeighIn),
        )
    }

    pub fn delete_weigh_in(&self, gym: &Held<GymPicture>, day: LocalDay) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.delete_weigh_in"),
            self.gym_plan(gym),
            || Ok(GymAct::DeleteWeighIn(day)),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_gym::history::log_page::{LogPage, LogRow};
    use device_kit::store::DataPlace;
    use sync_replica::instance::presence::Presence;

    use super::*;
    use crate::device::DeviceStart;
    use crate::turn::Lane;

    struct Phone {
        root: PathBuf,
        device: Device,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_history_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();

            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", tables);
            let device = Device::new(&DataPlace::new(&root, &root), &start);
            Phone { root, device }
        }

        fn gym(&self) -> Held<GymPicture> {
            let (gym, turn) = self.device.gym_picture();
            assert_eq!(turn, Turn::default());
            gym.unwrap()
        }

        fn weigh_in(&self, day: LocalDay, kg: f64) -> Answer<Refused> {
            self.device.save_weigh_in(&self.gym(), "Europe/Berlin", day, kg)
        }

        // The weights of the log, newest first, each with whether it has a time.
        fn weights(&self) -> Vec<(f64, bool)> {
            let (history, turn) = self.device.history(&self.gym(), "Europe/Berlin");
            assert_eq!(turn, Turn::default());
            let history = history.unwrap();

            let page = LogPage::new(&history, 1);
            let rows = page.days().iter().flat_map(|day| day.rows());
            let weights = rows.filter_map(|row| match row {
                LogRow::Weight(weight) => Some((weight.weight().kg(), weight.time().is_some())),
                LogRow::Workout { .. } | LogRow::Moment(_) => None,
            });
            weights.collect()
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_day_holds_one_weigh_in_until_it_is_deleted_and_none_that_has_not_come() {
        let phone = Phone::new("weighed");
        let written = Answer::new(End::Done(()), Turn::written(Lane::Gym));
        let refused = |refused: Refused| Answer::new(End::Refused(refused), Turn::default());
        let today = phone.device.today("Europe/Berlin").0.unwrap();
        let yesterday = today.plus_days(-1).unwrap();

        assert_eq!(phone.weigh_in(today, 82.4), written);
        assert_eq!(phone.weigh_in(yesterday, 82.904), written);
        assert_eq!(phone.weigh_in(today, 82.0), written);
        assert_eq!(phone.weights(), [(82.0, true), (82.9, false)]);

        let tomorrow = today.plus_days(1).unwrap();
        assert_eq!(
            phone.weigh_in(tomorrow, 82.0),
            refused(Refused::WeighInAhead)
        );
        assert_eq!(phone.weigh_in(today, 19.0), refused(Refused::BodyWeight));

        let delete = |day: LocalDay| phone.device.delete_weigh_in(&phone.gym(), day);
        assert_eq!(delete(today), written);
        assert_eq!(delete(today), Answer::new(End::Done(()), Turn::default()));
        assert_eq!(phone.weights(), [(82.9, false)]);

        assert_eq!(phone.weigh_in(today, 81.5), written);
        assert_eq!(phone.weights(), [(81.5, true), (82.9, false)]);
    }

    #[test]
    fn where_nobody_can_say_what_day_it_is_there_is_no_log_and_no_weigh_in() {
        let phone = Phone::new("nowhere");
        let day = LocalDay::new("2027-01-15").unwrap();

        let (history, turn) = phone.device.history(&phone.gym(), "Nowhere/Town");
        assert!(history.is_none());
        assert_eq!(turn.reports().len(), 1);

        let answer = phone.device.save_weigh_in(&phone.gym(), "Nowhere/Town", day, 80.0);
        assert_eq!(answer.end(), &End::NotWritten);
        assert_eq!(answer.turn().reports().len(), 1);
    }
}
