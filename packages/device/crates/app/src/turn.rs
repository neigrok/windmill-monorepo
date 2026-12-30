use device_kit::syncing::orders::Order;
use sync_core::id::ProductName;

use crate::report::Report;

// A product's store by the one line its calls come in. Of two lanes neither waits for the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Journal,
    Gym,
    Roadmap,
}

impl Lane {
    // The name of its product, which its file and its service go by.
    pub fn product(self) -> &'static str {
        match self {
            Lane::Journal => "journal",
            Lane::Gym => "gym",
            Lane::Roadmap => "roadmap",
        }
    }

    pub fn product_name(self) -> ProductName {
        match ProductName::new(self.product()) {
            Ok(name) => name,
            Err(_) => unreachable!("the product of a lane has a name"),
        }
    }

    // The lane of a store that this device holds, by its product.
    pub fn serving(product: &ProductName) -> Lane {
        let mut lanes = [Lane::Journal, Lane::Gym, Lane::Roadmap].into_iter();

        match lanes.find(|lane| lane.product() == product.as_str()) {
            Some(lane) => lane,
            None => unreachable!("a store of this device has a lane"),
        }
    }
}

// What the store of a lane orders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneOrder {
    lane: Lane,
    order: Order,
}

impl LaneOrder {
    pub fn new(lane: Lane, order: Order) -> LaneOrder {
        LaneOrder { lane, order }
    }

    pub fn lane(&self) -> Lane {
        self.lane
    }

    pub fn order(&self) -> &Order {
        &self.order
    }
}

// What came of a call, and what whoever made it does next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    // The stores that were written, or may have been: whatever is shown of one is to be read again.
    changed: Vec<Lane>,
    // The lanes whose store has something to do by itself, which a step of each does.
    more: Vec<Lane>,
    orders: Vec<LaneOrder>,
    reports: Vec<Report>,
}

impl Turn {
    // A call that wrote a store, or may have, whose next step sends it.
    pub fn written(lane: Lane) -> Turn {
        Turn::default().with_change(lane).with_more(lane)
    }

    pub fn changed(&self) -> &[Lane] {
        &self.changed
    }

    pub fn more(&self) -> &[Lane] {
        &self.more
    }

    pub fn orders(&self) -> &[LaneOrder] {
        &self.orders
    }

    pub fn reports(&self) -> &[Report] {
        &self.reports
    }

    pub fn with_change(mut self, changed: Lane) -> Turn {
        self.changed.push(changed);
        self
    }

    pub fn with_more(mut self, more: Lane) -> Turn {
        self.more.push(more);
        self
    }

    pub fn with_order(mut self, order: LaneOrder) -> Turn {
        self.orders.push(order);
        self
    }

    pub fn with_report(mut self, report: Report) -> Turn {
        self.reports.push(report);
        self
    }

    // The turn of a call that was two: what both of them met is told once, and every order is carried out.
    pub fn followed_by(mut self, next: Turn) -> Turn {
        let changed = next.changed.into_iter().filter(|next| !self.changed.contains(next));
        let changed: Vec<Lane> = changed.collect();
        self.changed.extend(changed);

        let more = next.more.into_iter().filter(|next| !self.more.contains(next));
        let more: Vec<Lane> = more.collect();
        self.more.extend(more);

        let reports = next.reports.into_iter().filter(|next| !self.reports.contains(next));
        let reports: Vec<Report> = reports.collect();
        self.reports.extend(reports);

        self.orders.extend(next.orders);
        self
    }
}

impl From<Result<Turn, Report>> for Turn {
    fn from(answered: Result<Turn, Report>) -> Self {
        match answered {
            Ok(turn) => turn,
            Err(report) => Turn::default().with_report(report),
        }
    }
}

// How an act ended for the person who did it.
#[derive(Clone, Debug, PartialEq)]
pub enum End<R, M = ()> {
    Done(M),
    Refused(R),
    NotWritten,
    // The phone could not tell whether it was written. The store, read again, shows it.
    NotKnown,
}

#[derive(Debug, PartialEq)]
pub struct Answer<R, M = ()> {
    end: End<R, M>,
    turn: Turn,
}

impl<R, M> Answer<R, M> {
    pub fn new(end: End<R, M>, turn: Turn) -> Answer<R, M> {
        Answer { end, turn }
    }

    pub fn end(&self) -> &End<R, M> {
        &self.end
    }

    pub fn turn(&self) -> &Turn {
        &self.turn
    }

    pub fn into_parts(self) -> (End<R, M>, Turn) {
        (self.end, self.turn)
    }

    // The same for whoever asks only whether it is done.
    pub fn without_made(self) -> Answer<R> {
        let end = match self.end {
            End::Done(_) => End::Done(()),
            End::Refused(refusal) => End::Refused(refusal),
            End::NotWritten => End::NotWritten,
            End::NotKnown => End::NotKnown,
        };

        Answer::new(end, self.turn)
    }

    pub fn followed_by(self, next: Turn) -> Answer<R, M> {
        Answer {
            turn: self.turn.followed_by(next),
            ..self
        }
    }
}
