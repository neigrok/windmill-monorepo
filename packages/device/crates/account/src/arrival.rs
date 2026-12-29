use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::ProductName;
use sync_replica::clock::ClockReading;

use crate::welcome::Welcome;

// What came to the phone of one product by now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Landed {
    records: u64,
    is_whole: bool,
}

impl Landed {
    pub fn new(records: u64, is_whole: bool) -> Landed {
        Landed { records, is_whole }
    }

    pub fn is_whole(&self) -> bool {
        self.is_whole
    }
}

// One product whose records are counted while they come: so many of so many.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arriving {
    product: ProductName,
    landed: Landed,
    total: u64,
}

impl Arriving {
    pub fn product(&self) -> &ProductName {
        &self.product
    }

    // Never more than the account holds, whatever was made here meanwhile.
    pub fn landed(&self) -> u64 {
        self.landed.records.min(self.total)
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn is_whole(&self) -> bool {
        self.landed.is_whole
    }
}

// How far it came. The first product is the one that opens, or has opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArrivalStep {
    Waits(ProductName),
    Opens(ProductName),
    // Every product that is counted is here.
    Whole(ProductName),
}

// An account comes back to a phone: what it holds, and which of its products opens first. The last written to opens as soon as it is whole. Where nothing can come, or nothing came for a while, it opens as it is.
#[derive(Clone, Debug)]
pub struct Arrival {
    totals: BTreeMap<ProductName, u64>,
    opening: ProductName,
    landed: BTreeMap<ProductName, Landed>,
    moved_at: Option<ClockReading>,
}

impl Arrival {
    const PATIENCE_MS: u64 = 10_000;

    // None where the services know of nothing. A product that no service counts opens only where none is counted: there is nothing to say of it while it comes.
    pub fn new(welcomes: &BTreeMap<ProductName, Welcome>) -> Option<Arrival> {
        let mut held = BTreeSet::new();
        let mut counted = BTreeMap::new();
        for welcome in welcomes.values() {
            match welcome {
                Welcome::Known { products, tallies } => {
                    held.extend(products);
                    counted.extend(tallies.iter().filter(|(_, tally)| tally.count() > 0));
                }
                Welcome::Unknown(_) => {}
            }
        }

        let last_written = counted.iter().max_by_key(|(_, tally)| tally.last_written_at());
        let last_written = last_written.map(|(product, _)| *product);
        let opening = last_written.or_else(|| held.first().copied())?.clone();
        let totals = counted.into_iter().map(|(product, tally)| (product.clone(), tally.count()));

        Some(Arrival {
            totals: totals.collect(),
            opening,
            landed: BTreeMap::new(),
            moved_at: None,
        })
    }

    pub fn counted(&self) -> Vec<&ProductName> {
        self.totals.keys().collect()
    }

    pub fn opening(&self) -> &ProductName {
        &self.opening
    }

    // Whatever came since is a reason to wait on.
    pub fn land(&mut self, landed: BTreeMap<ProductName, Landed>, now: ClockReading) {
        if self.moved_at.is_some() && landed == self.landed {
            return;
        }

        self.landed = landed;
        self.moved_at = Some(now);
    }

    pub fn step(&self, can_come: bool, now: &ClockReading) -> ArrivalStep {
        let opening = self.opening.clone();
        let is_whole =
            |product: &ProductName| self.landed.get(product).is_some_and(Landed::is_whole);
        if !self.totals.is_empty() && self.totals.keys().all(is_whole) {
            return ArrivalStep::Whole(opening);
        }

        let moved_at = self.moved_at.as_ref().unwrap_or(now);
        let has_waited = now.mono().saturating_sub(moved_at.mono()) >= Arrival::PATIENCE_MS;
        let is_counted = self.totals.contains_key(&opening);
        if !is_counted || is_whole(&opening) || !can_come || has_waited {
            return ArrivalStep::Opens(opening);
        }
        ArrivalStep::Waits(opening)
    }

    pub fn rows(&self) -> Vec<Arriving> {
        let rows = self.totals.iter().map(|(product, total)| Arriving {
            product: product.clone(),
            landed: self.landed.get(product).copied().unwrap_or_default(),
            total: *total,
        });
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use sync_replica::sender::server_answer::Tally;

    use super::*;
    use crate::welcome::Waiting;

    fn product(name: &str) -> ProductName {
        ProductName::new(name).unwrap()
    }

    // By each service: how many records it counts, and when the last was written. One that counts none says only that it holds some.
    fn welcomes(told: &[(&str, Option<(u64, u64)>)]) -> BTreeMap<ProductName, Welcome> {
        let told = told.iter().map(|(name, tally)| {
            let tallies = tally.map(|(count, at)| (product(name), Tally::new(count, Some(at))));
            let products = match tally {
                Some((0, _)) => BTreeSet::new(),
                Some(_) | None => BTreeSet::from([product(name)]),
            };
            let tallies = tallies.into_iter().collect();
            (product(name), Welcome::Known { products, tallies })
        });
        told.collect()
    }

    fn landed(journal: Landed, gym: Landed) -> BTreeMap<ProductName, Landed> {
        BTreeMap::from([(product("journal"), journal), (product("gym"), gym)])
    }

    fn at(seconds: u64) -> ClockReading {
        ClockReading::new(5000, seconds * 1000, "first boot")
    }

    #[test]
    fn the_last_written_opens_once_it_is_whole_and_all_are_whole_later() {
        let told = [
            ("gym", Some((38, 2000))),
            ("journal", Some((142, 1000))),
            ("roadmap", None),
        ];
        let mut arrival = Arrival::new(&welcomes(&told)).unwrap();
        assert_eq!(arrival.counted(), [&product("gym"), &product("journal")]);
        let step = |arrival: &Arrival, seconds: u64| arrival.step(true, &at(seconds));

        arrival.land(
            landed(Landed::new(64, false), Landed::new(31, false)),
            at(0),
        );
        assert_eq!(step(&arrival, 0), ArrivalStep::Waits(product("gym")));
        let rows = |arrival: &Arrival| -> Vec<(String, u64, u64, bool)> {
            let rows = arrival.rows().into_iter().map(|row| {
                let name = row.product().as_str().to_owned();
                (name, row.landed(), row.total(), row.is_whole())
            });
            rows.collect()
        };
        assert_eq!(
            rows(&arrival),
            [
                ("gym".to_owned(), 31, 38, false),
                ("journal".to_owned(), 64, 142, false)
            ]
        );

        // One more was made on this phone meanwhile.
        arrival.land(landed(Landed::new(64, false), Landed::new(39, true)), at(1));
        assert_eq!(step(&arrival, 1), ArrivalStep::Opens(product("gym")));
        assert_eq!(rows(&arrival)[0], ("gym".to_owned(), 38, 38, true));

        arrival.land(landed(Landed::new(142, true), Landed::new(39, true)), at(2));
        assert_eq!(step(&arrival, 2), ArrivalStep::Whole(product("gym")));
    }

    #[test]
    fn it_opens_without_a_connection_at_once_and_after_ten_seconds_in_which_nothing_came() {
        let told = [("gym", Some((0, 0))), ("journal", Some((142, 1000)))];
        let mut arrival = Arrival::new(&welcomes(&told)).unwrap();
        let journal = || product("journal");
        assert_eq!(arrival.counted(), [&journal()]);

        let some = || BTreeMap::from([(journal(), Landed::new(64, false))]);
        arrival.land(some(), at(100));
        assert_eq!(arrival.step(false, &at(100)), ArrivalStep::Opens(journal()));
        assert_eq!(arrival.step(true, &at(109)), ArrivalStep::Waits(journal()));

        // The same again is no news.
        arrival.land(some(), at(109));
        assert_eq!(arrival.step(true, &at(110)), ArrivalStep::Opens(journal()));

        let more = BTreeMap::from([(journal(), Landed::new(65, false))]);
        arrival.land(more, at(110));
        assert_eq!(arrival.step(true, &at(119)), ArrivalStep::Waits(journal()));
    }

    #[test]
    fn what_nobody_counts_opens_at_once_and_nothing_brings_nothing_back() {
        let roadmaps = [
            ("gym", Some((0, 0))),
            ("journal", Some((0, 0))),
            ("roadmap", None),
        ];
        let arrival = Arrival::new(&welcomes(&roadmaps)).unwrap();
        assert_eq!(arrival.rows(), []);
        assert_eq!(
            arrival.step(true, &at(0)),
            ArrivalStep::Opens(product("roadmap"))
        );

        let nothing = welcomes(&[("gym", Some((0, 0))), ("journal", Some((0, 0)))]);
        assert!(Arrival::new(&nothing).is_none());
        let unheard = BTreeMap::from([(product("gym"), Welcome::Unknown(Waiting::Service))]);
        assert!(Arrival::new(&unheard).is_none());
    }
}
