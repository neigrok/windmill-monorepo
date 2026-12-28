use crate::history::chart::{Chart, ChartWindow, Reading, Stretch};
use crate::history::past::{DayWeight, History};

// What a person weighed, day by day.
#[derive(Clone, Debug, PartialEq)]
pub struct Bodyweight<'h> {
    weights: &'h [DayWeight],
    chart: Option<Chart>,
}

impl<'h> Bodyweight<'h> {
    // More days than these without a weigh-in is a gap.
    const USUAL_DAYS: i64 = 7;

    pub fn new(history: &'h History, window: ChartWindow) -> Bodyweight<'h> {
        let weights = history.weights();
        let since = history.weighed_since(window).or(weights.first().map(DayWeight::day));

        let chart = since.and_then(|since| {
            let within = weights.iter().filter(|weight| weight.day() >= since);
            let readings = within.map(|weight| Reading {
                day: weight.day(),
                at: history.zone().start(weight.day()),
                kg: weight.weight().kg(),
            });
            let readings: Vec<Reading> = readings.collect();
            let zone = history.zone();
            let stretch = Stretch::new(zone.start(since), zone.start(history.today()));

            (!readings.is_empty())
                .then(|| Chart::new(&readings, stretch, Bodyweight::USUAL_DAYS, zone))
        });
        Bodyweight { weights, chart }
    }

    // None before the first weigh-in.
    pub fn latest(&self) -> Option<&'h DayWeight> {
        self.weights.last()
    }

    // Those before the latest, newest first.
    pub fn earlier(&self) -> impl Iterator<Item = &'h DayWeight> {
        self.weights.iter().rev().skip(1)
    }

    // None where no weigh-in falls into the window.
    pub fn chart(&self) -> Option<&Chart> {
        self.chart.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::samples::SampleLog;

    #[test]
    fn the_weigh_ins_of_ninety_days_are_drawn_or_all_of_them() {
        let log = SampleLog::new()
            .with_weigh_in("2027-04-10", 80.0, "2027-04-10T08:00:00Z")
            .with_weigh_in("2027-01-11", 82.0, "2027-01-11T08:00:00Z")
            .with_weigh_in("2027-01-10", 83.0, "2027-01-10T08:00:00Z");
        let history = log.history("2027-04-10T12:00:00Z");
        let drawn = |window: ChartWindow| -> Vec<(String, f64)> {
            let bodyweight = Bodyweight::new(&history, window);
            let dots = bodyweight.chart().map(Chart::dots).unwrap_or_default().iter();
            dots.map(|dot| (dot.day.text(), dot.place)).collect()
        };

        let recent = [("2027-01-11", 0.0), ("2027-04-10", 1.0)];
        let recent = recent.map(|(day, place)| (day.to_owned(), place));
        assert_eq!(drawn(ChartWindow::Recent), recent);
        let all: Vec<String> = drawn(ChartWindow::All).into_iter().map(|(day, _)| day).collect();
        assert_eq!(all, ["2027-01-10", "2027-01-11", "2027-04-10"]);

        let bodyweight = Bodyweight::new(&history, ChartWindow::Recent);
        let latest = bodyweight.latest().map(|weight| weight.weight().kg());
        let earlier: Vec<f64> = bodyweight.earlier().map(|weight| weight.weight().kg()).collect();
        assert_eq!((latest, earlier), (Some(80.0), vec![82.0, 83.0]));

        let later = log.history("2028-04-10T12:00:00Z");
        let later = Bodyweight::new(&later, ChartWindow::Recent);
        assert_eq!((later.chart(), later.latest().is_some()), (None, true));
    }
}
