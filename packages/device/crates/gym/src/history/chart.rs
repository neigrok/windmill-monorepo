use device_kit::day::{EpochMillis, LocalDay};
use device_kit::zone::Zone;

// How far back a chart goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartWindow {
    Recent,
    All,
}

// A number that was reached at an instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub day: LocalDay,
    pub at: EpochMillis,
    pub kg: f64,
}

// The stretch of time a chart shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    from: EpochMillis,
    until: EpochMillis,
}

impl Stretch {
    pub fn new(from: EpochMillis, until: EpochMillis) -> Stretch {
        Stretch { from, until }
    }

    // How far into it an instant is, from 0 to 1.
    pub fn place(&self, at: EpochMillis) -> f64 {
        let whole = self.until.millis().saturating_sub(self.from.millis()).max(1);
        let gone = at.millis().saturating_sub(self.from.millis());

        (gone as f64 / whole as f64).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    pub day: LocalDay,
    pub place: f64,
    pub kg: f64,
}

// The first day of a month, where its name stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonthMark {
    pub first: LocalDay,
    pub place: f64,
}

impl MonthMark {
    // Every month that begins within the stretch.
    pub fn all(stretch: Stretch, zone: &Zone) -> Vec<MonthMark> {
        let (Ok(from), Ok(until)) = (zone.day(stretch.from), zone.day(stretch.until)) else {
            return Vec::new();
        };

        let next = |first: &LocalDay| first.last_of_month().plus_days(1).ok();
        let firsts = std::iter::successors(Some(from.first_of_month()), next);
        let begun = firsts.skip_while(|first| *first < from).take_while(|first| *first <= until);
        let marks = begun.map(|first| MonthMark {
            first,
            place: stretch.place(zone.start(first)),
        });
        marks.collect()
    }
}

// The days of two dots with a long time and nothing between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub after: LocalDay,
    pub before: LocalDay,
}

// Dated numbers across a stretch of time, each by its place in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    dots: Vec<Dot>,
    months: Vec<MonthMark>,
    gaps: Vec<Gap>,
    axis: Axis,
}

impl Chart {
    // The readings are oldest first. More days than `usual_days` between two of them is a gap.
    pub fn new(readings: &[Reading], stretch: Stretch, usual_days: i64, zone: &Zone) -> Chart {
        let dots = readings.iter().map(|reading| Dot {
            day: reading.day,
            place: stretch.place(reading.at),
            kg: reading.kg,
        });
        let gaps = readings.iter().zip(readings.iter().skip(1));
        let gaps = gaps.filter(|(after, before)| after.day.days_until(before.day) > usual_days);
        let kilograms: Vec<f64> = readings.iter().map(|reading| reading.kg).collect();

        Chart {
            dots: dots.collect(),
            months: MonthMark::all(stretch, zone),
            gaps: gaps
                .map(|(after, before)| Gap {
                    after: after.day,
                    before: before.day,
                })
                .collect(),
            axis: Axis::new(&kilograms),
        }
    }

    pub fn dots(&self) -> &[Dot] {
        &self.dots
    }

    pub fn months(&self) -> &[MonthMark] {
        &self.months
    }

    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    pub fn axis(&self) -> Axis {
        self.axis
    }
}

// The three lines a chart is read by, all on one step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    low: f64,
    high: f64,
}

impl Axis {
    // The step is the largest of 1, 2, 5, 10, 20, 50 and on that goes five times into the range, and a kilogram under a narrow one. An even number of steps lies between the ends, so the middle stands on one too.
    pub fn new(kilograms: &[f64]) -> Axis {
        let lowest = kilograms.iter().copied().reduce(f64::min);
        let highest = kilograms.iter().copied().reduce(f64::max);
        let (Some(lowest), Some(highest)) = (lowest, highest) else {
            return Axis {
                low: 0.0,
                high: 2.0,
            };
        };

        let fifth = ((highest - lowest) / 5.0).max(1.0);
        let decade = 10_f64.powi(fifth.log10().floor() as i32);
        let step = [5.0, 2.0].map(|times| times * decade).into_iter().find(|step| *step <= fifth);
        let step = step.unwrap_or(decade);

        let mut bottom = (lowest / step).floor();
        let mut top = (highest / step).ceil();
        if bottom == top {
            bottom -= 1.0;
            top += 1.0;
        }
        if (top - bottom) % 2.0 == 1.0 {
            top += 1.0;
        }

        Axis {
            low: bottom * step,
            high: top * step,
        }
    }

    pub fn low(self) -> f64 {
        self.low
    }

    pub fn middle(self) -> f64 {
        (self.low + self.high) / 2.0
    }

    pub fn high(self) -> f64 {
        self.high
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::samples::SampleLog;

    #[test]
    fn the_lines_of_a_chart_stand_on_round_numbers_around_all_it_shows() {
        let lines = |kilograms: &[f64]| {
            let axis = Axis::new(kilograms);
            [axis.low(), axis.middle(), axis.high()]
        };

        assert_eq!(lines(&[81.2, 82.9]), [81.0, 82.0, 83.0]);
        assert_eq!(lines(&[82.0]), [81.0, 82.0, 83.0]);
        assert_eq!(lines(&[97.5, 116.7]), [96.0, 108.0, 120.0]);
        assert_eq!(lines(&[40.0, 140.0]), [40.0, 100.0, 160.0]);
        assert_eq!(lines(&[-20.0, 7.0]), [-20.0, -5.0, 10.0]);
    }

    #[test]
    fn a_chart_places_its_dots_and_months_by_time() {
        let zone = SampleLog::zone();
        let reading = |day: &str, kg: f64| {
            let day = LocalDay::new(day).unwrap();
            Reading {
                day,
                at: zone.start(day),
                kg,
            }
        };
        let readings = [
            reading("2027-01-01", 80.0),
            reading("2027-01-08", 81.0),
            reading("2027-01-16", 82.0),
        ];

        let end = zone.start(LocalDay::new("2027-02-10").unwrap());
        let chart = Chart::new(&readings, Stretch::new(readings[0].at, end), 7, &zone);
        let places: Vec<f64> = chart.dots().iter().map(|dot| dot.place).collect();
        assert_eq!(places, [0.0, 0.175, 0.375]);

        let months = chart.months().iter().map(|month| (month.first.text(), month.place));
        let expected = [("2027-01-01", 0.0), ("2027-02-01", 0.775)];
        let expected = expected.map(|(first, place)| (first.to_owned(), place));
        assert_eq!(months.collect::<Vec<_>>(), expected);

        let gaps = chart.gaps().iter().map(|gap| [gap.after.text(), gap.before.text()]);
        assert_eq!(gaps.collect::<Vec<_>>(), [["2027-01-08", "2027-01-16"]]);
    }
}
