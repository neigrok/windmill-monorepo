use device_graph::arithmetic::{asin, atan, atan2, cos, hypot, sin};
use serde::Deserialize;

use crate::fixture::Fixture;

#[derive(Debug, Deserialize, PartialEq)]
struct Rows {
    name: String,
    sin: Vec<[f64; 2]>,
    cos: Vec<[f64; 2]>,
    asin: Vec<[f64; 2]>,
    atan: Vec<[f64; 2]>,
    atan2: Vec<[f64; 3]>,
    hypot: Vec<[f64; 3]>,
}

#[test]
fn every_function_gives_the_web_s_bits() {
    let expected: Rows = Fixture::read("arithmetic");
    let answered = Rows {
        name: expected.name.clone(),
        sin: expected.sin.iter().map(|[x, _]| [*x, sin(*x).unwrap()]).collect(),
        cos: expected.cos.iter().map(|[x, _]| [*x, cos(*x).unwrap()]).collect(),
        asin: expected.asin.iter().map(|[x, _]| [*x, asin(*x)]).collect(),
        atan: expected.atan.iter().map(|[x, _]| [*x, atan(*x)]).collect(),
        atan2: expected.atan2.iter().map(|[y, x, _]| [*y, *x, atan2(*y, *x)]).collect(),
        hypot: expected.hypot.iter().map(|[x, y, _]| [*x, *y, hypot(*x, *y)]).collect(),
    };

    assert_eq!(answered, expected);
}
