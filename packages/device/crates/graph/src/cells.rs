use std::collections::HashMap;
use std::ops::RangeInclusive;

use crate::geometry::Rect;

// What covers more cells than this is kept aside, and every question meets it.
const MAX_CELLS: i64 = 64;

// A cell by one number, as the web keys it: two cells further than 32,768 from the origin can share a bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CellKey(i64);

impl CellKey {
    fn new(column: i64, row: i64) -> CellKey {
        CellKey((column + 0x8000) * 0x10000 + (row + 0x8000))
    }
}

// The square cells a rectangle covers.
struct Span {
    columns: RangeInclusive<i64>,
    rows: RangeInclusive<i64>,
}

impl Span {
    fn new(bounds: &Rect, side: f64) -> Span {
        // A cast to a whole number ends at the type's limits, so no rectangle is too large to count.
        let cell = |coordinate: f64| i64::from((coordinate / side).floor() as i32);
        Span {
            columns: cell(bounds.left())..=cell(bounds.right()),
            rows: cell(bounds.top())..=cell(bounds.bottom()),
        }
    }

    fn count(&self) -> i64 {
        let columns = self.columns.end() - self.columns.start() + 1;
        let rows = self.rows.end() - self.rows.start() + 1;
        columns.saturating_mul(rows)
    }

    fn keys(self) -> impl Iterator<Item = CellKey> {
        let Span { columns, rows } = self;
        columns.flat_map(move |column| rows.clone().map(move |row| CellKey::new(column, row)))
    }
}

pub(crate) trait Bounded {
    fn bounds(&self) -> Rect;
}

// Things on a plane, bucketed by the cells they cover, so that a question about an area meets only what is near it.
#[derive(Debug)]
pub(crate) struct Cells<T> {
    side: f64,
    buckets: HashMap<CellKey, Vec<T>>,
    wide: Vec<T>,
    count: i64,
}

impl<T: Bounded + Copy + PartialEq> Cells<T> {
    pub(crate) fn new(side: f64) -> Cells<T> {
        Cells {
            side,
            buckets: HashMap::new(),
            wide: Vec::new(),
            count: 0,
        }
    }

    pub(crate) fn insert(&mut self, thing: T) {
        self.count += 1;
        let span = Span::new(&thing.bounds(), self.side);
        if span.count() > MAX_CELLS {
            self.wide.push(thing);
            return;
        }

        for key in span.keys() {
            self.buckets.entry(key).or_default().push(thing);
        }
    }

    pub(crate) fn remove(&mut self, thing: &T) {
        self.count -= 1;
        let span = Span::new(&thing.bounds(), self.side);
        if span.count() > MAX_CELLS {
            self.wide.retain(|held| held != thing);
            return;
        }

        for key in span.keys() {
            let bucket = self.buckets.entry(key).or_default();
            if let Some(held) = bucket.iter().position(|held| held == thing) {
                bucket.swap_remove(held);
            }
        }
    }

    // What lies in the cells an area covers, or all there is where that is less. A thing can come up more than once.
    pub(crate) fn near(&self, area: Rect) -> impl Iterator<Item = &T> {
        let span = Span::new(&area, self.side);
        let (cells, all) = if span.count() > self.count {
            (None, Some(self.buckets.values()))
        } else {
            (Some(span.keys()), None)
        };

        let in_cells = cells.into_iter().flatten().filter_map(|key| self.buckets.get(&key));
        let apart = all.into_iter().flatten().flatten().chain(&self.wide);
        in_cells.flatten().chain(apart.filter(move |thing| area.touches(&thing.bounds())))
    }

    // What the web counts for the same question: the cells and what is in them, or all there is where that is less.
    pub(crate) fn cost(&self, area: &Rect) -> i64 {
        let span = Span::new(area, self.side);
        let cells = span.count();
        if cells > self.count {
            return self.count;
        }

        let entries = span.keys().filter_map(|key| self.buckets.get(&key)).map(Vec::len);
        cells + (entries.sum::<usize>() + self.wide.len()) as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Point;

    #[derive(Clone, Copy, PartialEq)]
    struct Tile(Rect);

    impl Bounded for Tile {
        fn bounds(&self) -> Rect {
            self.0
        }
    }

    // The rectangle over a number of whole cells, whose side is 10.
    fn over(column: f64, row: f64, columns: f64, rows: f64) -> Rect {
        let corner = Point::new(column * 10.0 + 1.0, row * 10.0 + 1.0);
        let opposite = Point::new((column + columns) * 10.0 - 1.0, (row + rows) * 10.0 - 1.0);
        Rect::new(corner, opposite)
    }

    // The layout's budget pays these counts, so where it ends depends on every one of them.
    #[test]
    fn a_question_costs_its_cells_and_what_they_hold_or_all_there_is_where_that_is_less() {
        let mut cells = Cells::new(10.0);
        cells.insert(Tile(over(0.0, 0.0, 8.0, 8.0)));
        cells.insert(Tile(over(40.0, 40.0, 13.0, 5.0)));
        cells.insert(Tile(over(0.0, 0.0, 1.0, 1.0)));
        cells.insert(Tile(over(-1.0, -1.0, 1.0, 1.0)));

        let in_two_and_a_wide_one = cells.cost(&over(0.0, 0.0, 1.0, 1.0));
        let in_an_empty_cell = cells.cost(&over(20.0, 20.0, 1.0, 1.0));
        let over_as_many_cells_as_things = cells.cost(&over(-1.0, -1.0, 2.0, 2.0));
        let over_more_cells_than_things = cells.cost(&over(20.0, 20.0, 5.0, 1.0));
        assert_eq!(in_two_and_a_wide_one, 1 + 2 + 1);
        assert_eq!(in_an_empty_cell, 1 + 1);
        assert_eq!(over_as_many_cells_as_things, 4 + 3 + 1);
        assert_eq!(over_more_cells_than_things, 4);

        cells.insert(Tile(over(19.0, 20.0 + 65536.0, 1.0, 1.0)));
        let in_a_cell_that_shares_its_bucket = cells.cost(&over(20.0, 20.0, 1.0, 1.0));
        assert_eq!(in_a_cell_that_shares_its_bucket, 1 + 1 + 1);
    }
}
