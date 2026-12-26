use std::error::Error;
use std::f64::consts::{FRAC_2_PI, FRAC_PI_2, FRAC_PI_4, PI};
use std::fmt;

// The web's arithmetic, of + - * /, square root, comparison, floor, trunc and abs alone, unfused. See NOTICE.

const PI_TAIL: f64 = 1.2246467991473532e-16;
const HALF_PI_TAIL: f64 = 6.123233995736766e-17;

// Below the first an angle needs no reduction, and at or past the second none is offered.
const UNREDUCED_BELOW: f64 = 0.7853984832763672;
pub const REDUCIBLE_BELOW: f64 = 1647100.0;
const SINGLE_QUADRANT_BELOW: f64 = 2.3561935424804688;

// A quarter turn in three pieces of 33 bits, each with the tail that completes it to 53.
const HALF_PI_1: f64 = 1.5707963267341256;
const HALF_PI_1_TAIL: f64 = 6.077100506506192e-11;
const HALF_PI_2: f64 = 6.077100506303966e-11;
const HALF_PI_2_TAIL: f64 = 2.0222662487959506e-21;
const HALF_PI_3: f64 = 2.0222662487111665e-21;
const HALF_PI_3_TAIL: f64 = 8.4784276603689e-32;

// The 21 leading bits of a quarter turn's first 31 multiples: an angle that shares them cancels against its multiple.
const HALF_PI_MULTIPLE_LEADING_BITS: [f64; 31] = [
    1.570796012878418,
    3.141592025756836,
    4.7123870849609375,
    6.283184051513672,
    7.853981018066406,
    9.424774169921875,
    10.995567321777344,
    12.566368103027344,
    14.137161254882812,
    15.707962036132812,
    17.27874755859375,
    18.84954833984375,
    20.42034912109375,
    21.991134643554688,
    23.561935424804688,
    25.132736206054688,
    26.703536987304688,
    28.274322509765625,
    29.845123291015625,
    31.415924072265625,
    32.9866943359375,
    34.5574951171875,
    36.1282958984375,
    37.6990966796875,
    39.2698974609375,
    40.8406982421875,
    42.4114990234375,
    43.982269287109375,
    45.553070068359375,
    47.123870849609375,
    48.694671630859375,
];

const TWO_POW_MINUS_27: f64 = 7.450580596923828e-9;
const TWO_POW_MINUS_29: f64 = 1.862645149230957e-9;
const TWO_POW_MINUS_60: f64 = 8.673617379884035e-19;
const TWO_POW_16: f64 = 65536.0;
const TWO_POW_20: f64 = 1048576.0;
const TWO_POW_49: f64 = 562949953421312.0;
const TWO_POW_61: f64 = 2305843009213693952.0;
const TWO_POW_66: f64 = 73786976294838206464.0;

const S1: f64 = -0.16666666666666632;
const S2: f64 = 0.00833333333332249;
const S3: f64 = -0.0001984126982985795;
const S4: f64 = 0.0000027557313707070068;
const S5: f64 = -2.5050760253406863e-8;
const S6: f64 = 1.58969099521155e-10;

const C1: f64 = 0.0416666666666666;
const C2: f64 = -0.001388888888887411;
const C3: f64 = 0.00002480158728947673;
const C4: f64 = -2.7557314351390663e-7;
const C5: f64 = 2.087572321298175e-9;
const C6: f64 = -1.1359647557788195e-11;

const P0: f64 = 0.16666666666666666;
const P1: f64 = -0.3255658186224009;
const P2: f64 = 0.20121253213486293;
const P3: f64 = -0.04005553450067941;
const P4: f64 = 0.0007915349942898145;
const P5: f64 = 0.00003479331075960212;
const Q1: f64 = -2.403394911734414;
const Q2: f64 = 2.0209457602335057;
const Q3: f64 = -0.6882839716054533;
const Q4: f64 = 0.07703815055590194;

const T0: f64 = 0.3333333333333293;
const T1: f64 = -0.19999999999876483;
const T2: f64 = 0.14285714272503466;
const T3: f64 = -0.11111110405462356;
const T4: f64 = 0.09090887133436507;
const T5: f64 = -0.0769187620504483;
const T6: f64 = 0.06661073137387531;
const T7: f64 = -0.058335701337905735;
const T8: f64 = 0.049768779946159324;
const T9: f64 = -0.036531572744216916;
const T10: f64 = 0.016285820115365782;

// A known arctangent, and the tail that completes it.
struct KnownArctangent {
    head: f64,
    tail: f64,
}

const ATAN_OF_HALF: KnownArctangent = KnownArctangent {
    head: 0.4636476090008061,
    tail: 2.2698777452961687e-17,
};
const ATAN_OF_ONE: KnownArctangent = KnownArctangent {
    head: FRAC_PI_4,
    tail: 3.061616997868383e-17,
};
const ATAN_OF_THREE_HALVES: KnownArctangent = KnownArctangent {
    head: 0.982793723247329,
    tail: 1.3903311031230998e-17,
};
const ATAN_OF_INFINITY: KnownArctangent = KnownArctangent {
    head: FRAC_PI_2,
    tail: HALF_PI_TAIL,
};

impl KnownArctangent {
    // The arctangent of a number near this one's, from what is left of it.
    fn beside(&self, rest: f64) -> f64 {
        self.head - ((rest * atan_series(rest) - self.tail) - rest)
    }
}

// An angle past what the arithmetic reduces: what asked for its sine cannot be drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AngleTooLarge {
    magnitude: f64,
}

impl fmt::Display for AngleTooLarge {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let magnitude = self.magnitude;
        write!(
            formatter,
            "an angle of {magnitude} is not below {REDUCIBLE_BELOW}"
        )
    }
}

impl Error for AngleTooLarge {}

// How many quarter turns an angle holds, past every whole turn.
enum Quadrant {
    First,
    Second,
    Third,
    Fourth,
}

// An angle of an eighth of a turn or more as its quadrant and what is left past it, in two parts.
struct Reduced {
    quadrant: Quadrant,
    head: f64,
    tail: f64,
}

impl Reduced {
    fn new(magnitude: f64) -> Result<Reduced, AngleTooLarge> {
        if magnitude >= REDUCIBLE_BELOW {
            return Err(AngleTooLarge { magnitude });
        }
        if magnitude < SINGLE_QUADRANT_BELOW {
            return Ok(Reduced::within_one_quadrant(magnitude));
        }

        let turns = (magnitude * FRAC_2_PI + 0.5).trunc();
        let quarters = turns as usize;
        let quadrant = match quarters % 4 {
            0 => Quadrant::First,
            1 => Quadrant::Second,
            2 => Quadrant::Third,
            _ => Quadrant::Fourth,
        };

        let binade = binade(magnitude);
        let cancels = HALF_PI_MULTIPLE_LEADING_BITS
            .get(quarters - 1)
            .is_none_or(|multiple| leading_bits(magnitude, binade) == *multiple);
        let first = magnitude - turns * HALF_PI_1;
        let first_tail = turns * HALF_PI_1_TAIL;
        let head = first - first_tail;
        if !cancels || head.abs() >= binade / TWO_POW_16 {
            let tail = (first - head) - first_tail;
            return Ok(Reduced {
                quadrant,
                head,
                tail,
            });
        }

        let second_step = turns * HALF_PI_2;
        let second = first - second_step;
        let second_tail = turns * HALF_PI_2_TAIL - ((first - second) - second_step);
        let head = second - second_tail;
        if head.abs() >= binade / TWO_POW_49 {
            let tail = (second - head) - second_tail;
            return Ok(Reduced {
                quadrant,
                head,
                tail,
            });
        }

        let third_step = turns * HALF_PI_3;
        let third = second - third_step;
        let third_tail = turns * HALF_PI_3_TAIL - ((second - third) - third_step);
        let head = third - third_tail;
        let tail = (third - head) - third_tail;
        Ok(Reduced {
            quadrant,
            head,
            tail,
        })
    }

    fn within_one_quadrant(magnitude: f64) -> Reduced {
        let coarse = magnitude - HALF_PI_1;
        let [quarter_turn, ..] = HALF_PI_MULTIPLE_LEADING_BITS;
        if leading_bits(magnitude, binade(magnitude)) != quarter_turn {
            let head = coarse - HALF_PI_1_TAIL;
            return Reduced {
                quadrant: Quadrant::Second,
                head,
                tail: (coarse - head) - HALF_PI_1_TAIL,
            };
        }

        let fine = coarse - HALF_PI_2;
        let head = fine - HALF_PI_2_TAIL;
        Reduced {
            quadrant: Quadrant::Second,
            head,
            tail: (fine - head) - HALF_PI_2_TAIL,
        }
    }

    fn sine(&self) -> f64 {
        let z = self.head * self.head;
        if self.head.abs() < TWO_POW_MINUS_27 {
            return self.head;
        }

        let v = z * self.head;
        let r = sin_series(z);
        self.head - ((z * (0.5 * self.tail - v * r) - self.tail) - v * S1)
    }

    fn cosine(&self) -> f64 {
        cos_near_zero(self.head, self.tail)
    }
}

// The power of two at or below a positive number.
fn binade(magnitude: f64) -> f64 {
    let mut binade = 1.0;
    while binade > magnitude {
        binade /= 2.0;
    }
    while binade * 2.0 <= magnitude {
        binade *= 2.0;
    }

    binade
}

// A positive number cut down to its 21 leading bits.
fn leading_bits(magnitude: f64, binade: f64) -> f64 {
    ((magnitude / binade) * TWO_POW_20).floor() / TWO_POW_20 * binade
}

fn sin_series(z: f64) -> f64 {
    S2 + z * (S3 + z * (S4 + z * (S5 + z * S6)))
}

// The cosine of an angle under an eighth of a turn, given in two parts.
fn cos_near_zero(x: f64, tail: f64) -> f64 {
    let magnitude = x.abs();
    if magnitude < TWO_POW_MINUS_27 {
        return 1.0;
    }

    let z = x * x;
    let r = z * (C1 + z * (C2 + z * (C3 + z * (C4 + z * (C5 + z * C6)))));
    if magnitude < 0.2999999523162842 {
        return 1.0 - (0.5 * z - (z * r - x * tail));
    }

    let quarter = if magnitude >= 0.7812504768371582 {
        0.28125
    } else {
        leading_bits(magnitude, binade(magnitude)) / 4.0
    };
    (1.0 - quarter) - ((0.5 * z - quarter) - (z * r - x * tail))
}

pub fn sin(x: f64) -> Result<f64, AngleTooLarge> {
    let magnitude = x.abs();
    if !magnitude.is_finite() {
        return Ok(f64::NAN);
    }
    if magnitude < TWO_POW_MINUS_27 {
        return Ok(x);
    }
    if magnitude < UNREDUCED_BELOW {
        let z = x * x;
        let v = z * x;
        return Ok(x + v * (S1 + z * sin_series(z)));
    }

    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let reduced = Reduced::new(magnitude)?;
    Ok(match reduced.quadrant {
        Quadrant::First => sign * reduced.sine(),
        Quadrant::Second => sign * reduced.cosine(),
        Quadrant::Third => -sign * reduced.sine(),
        Quadrant::Fourth => -sign * reduced.cosine(),
    })
}

pub fn cos(x: f64) -> Result<f64, AngleTooLarge> {
    let magnitude = x.abs();
    if !magnitude.is_finite() {
        return Ok(f64::NAN);
    }
    if magnitude < UNREDUCED_BELOW {
        return Ok(cos_near_zero(x, 0.0));
    }

    let reduced = Reduced::new(magnitude)?;
    Ok(match reduced.quadrant {
        Quadrant::First => reduced.cosine(),
        Quadrant::Second => -reduced.sine(),
        Quadrant::Third => -reduced.cosine(),
        Quadrant::Fourth => reduced.sine(),
    })
}

// The ratio both expansions of the arcsine share.
fn asin_ratio(t: f64) -> f64 {
    let p = t * (P0 + t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5)))));
    let q = 1.0 + t * (Q1 + t * (Q2 + t * (Q3 + t * Q4)));
    p / q
}

pub fn asin(x: f64) -> f64 {
    let magnitude = x.abs();
    if magnitude.is_nan() || magnitude > 1.0 {
        return f64::NAN;
    }
    if magnitude == 1.0 {
        return x * FRAC_PI_2 + x * HALF_PI_TAIL;
    }
    if magnitude < TWO_POW_MINUS_27 {
        return x;
    }
    if magnitude < 0.5 {
        return x + x * asin_ratio(x * x);
    }

    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let t = (1.0 - magnitude) * 0.5;
    let s = t.sqrt();
    if magnitude >= 0.9749999046325684 {
        return sign * (FRAC_PI_2 - (2.0 * (s + s * asin_ratio(t)) - HALF_PI_TAIL));
    }

    let w = leading_bits(s, binade(s));
    let c = (t - w * w) / (s + w);
    let p = 2.0 * s * asin_ratio(t) - (HALF_PI_TAIL - 2.0 * c);
    let q = FRAC_PI_4 - 2.0 * w;
    sign * (FRAC_PI_4 - (p - q))
}

// The series the arctangent sums over a number already brought near zero.
fn atan_series(x: f64) -> f64 {
    let z = x * x;
    let w = z * z;
    let odd = z * (T0 + w * (T2 + w * (T4 + w * (T6 + w * (T8 + w * T10)))));
    let even = w * (T1 + w * (T3 + w * (T5 + w * (T7 + w * T9))));
    odd + even
}

pub fn atan(x: f64) -> f64 {
    let magnitude = x.abs();
    if magnitude.is_nan() {
        return f64::NAN;
    }

    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    if magnitude >= TWO_POW_66 {
        return sign * (ATAN_OF_INFINITY.head + ATAN_OF_INFINITY.tail);
    }
    if magnitude < TWO_POW_MINUS_29 {
        return x;
    }
    if magnitude < 0.4375 {
        return x - x * atan_series(x);
    }
    if magnitude < 0.6875 {
        return sign * ATAN_OF_HALF.beside((2.0 * magnitude - 1.0) / (2.0 + magnitude));
    }
    if magnitude < 1.1875 {
        return sign * ATAN_OF_ONE.beside((magnitude - 1.0) / (magnitude + 1.0));
    }
    if magnitude < 2.4375 {
        return sign * ATAN_OF_THREE_HALVES.beside((magnitude - 1.5) / (1.0 + 1.5 * magnitude));
    }

    sign * ATAN_OF_INFINITY.beside(-1.0 / magnitude)
}

// The angle of the point (x, y), above a half turn back and up to a half turn on. A zero's sign counts.
pub fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x == 1.0 {
        return atan(y);
    }

    let left = x.is_sign_negative();
    let down = y.is_sign_negative();
    let sign = if down { -1.0 } else { 1.0 };
    if y == 0.0 {
        return if left { sign * PI } else { y };
    }
    if x == 0.0 {
        return sign * FRAC_PI_2;
    }

    let width = x.abs();
    let height = y.abs();
    match (width.is_infinite(), height.is_infinite()) {
        (true, true) if left => return sign * (3.0 * FRAC_PI_4),
        (true, true) => return sign * FRAC_PI_4,
        (true, false) if left => return sign * PI,
        (true, false) => return sign * 0.0,
        (false, true) => return sign * FRAC_PI_2,
        (false, false) => {}
    }

    let leading = leading_bits(width, binade(width));
    if height >= leading * TWO_POW_61 {
        return sign * (FRAC_PI_2 + 0.5 * PI_TAIL);
    }

    let acute = if left && height < leading * TWO_POW_MINUS_60 {
        0.0
    } else {
        atan((y / x).abs())
    };
    if !left {
        return sign * acute;
    }
    if down {
        return (acute - PI_TAIL) - PI;
    }

    PI - (acute - PI_TAIL)
}

// The length of (x, y), scaled by its longer side so that the squares neither overflow nor vanish.
pub fn hypot(x: f64, y: f64) -> f64 {
    let width = x.abs();
    let height = y.abs();
    if width.is_infinite() || height.is_infinite() {
        return f64::INFINITY;
    }
    if width.is_nan() || height.is_nan() {
        return f64::NAN;
    }

    let longer = if width > height { width } else { height };
    if longer == 0.0 {
        return 0.0;
    }

    let across = width / longer;
    let up = height / longer;
    (across * across + up * up).sqrt() * longer
}

// The larger number as JavaScript has it: 0 is above -0, and a NaN gives NaN. `f64::max` promises neither.
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a > b || (a == b && a.is_sign_positive()) {
        return a;
    }

    b
}

pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a < b || (a == b && a.is_sign_negative()) {
        return a;
    }

    b
}

#[cfg(test)]
mod tests {
    use super::*;

    // The bits of each number, so that a zero of the wrong sign shows and a NaN equals itself.
    fn bits(numbers: &[f64]) -> Vec<u64> {
        numbers.iter().map(|number| number.to_bits()).collect()
    }

    #[test]
    fn zeros_keep_their_sign_and_what_is_no_number_stays_none() {
        let nan = f64::NAN;
        let infinity = f64::INFINITY;

        let sines = [0.0, -0.0, infinity, nan, 1e-9, PI, -PI].map(|x| sin(x).unwrap());
        assert_eq!(
            bits(&sines),
            bits(&[
                0.0,
                -0.0,
                nan,
                nan,
                1e-9,
                1.2246467991473532e-16,
                -1.2246467991473532e-16
            ])
        );
        let cosines = [0.0, -0.0, -infinity, nan, FRAC_PI_2, PI].map(|x| cos(x).unwrap());
        assert_eq!(
            bits(&cosines),
            bits(&[1.0, 1.0, nan, nan, 6.123233995736766e-17, -1.0])
        );

        let arcsines = [0.0, -0.0, 1.0, -1.0, 1.0000000000000002, nan].map(asin);
        assert_eq!(
            bits(&arcsines),
            bits(&[0.0, -0.0, FRAC_PI_2, -FRAC_PI_2, nan, nan])
        );
        let arctangents = [0.0, -0.0, infinity, -infinity, nan].map(atan);
        assert_eq!(
            bits(&arctangents),
            bits(&[0.0, -0.0, FRAC_PI_2, -FRAC_PI_2, nan])
        );

        let lengths =
            [(-0.0, 0.0), (1e200, 1e200), (infinity, nan), (nan, 1.0)].map(|(x, y)| hypot(x, y));
        assert_eq!(
            bits(&lengths),
            bits(&[0.0, 1.414213562373095e200, infinity, nan])
        );
        let larger = [(0.0, -0.0), (-0.0, 0.0), (nan, 1.0), (1.0, nan)].map(|(a, b)| max(a, b));
        assert_eq!(bits(&larger), bits(&[0.0, 0.0, nan, nan]));
        let smaller = [(0.0, -0.0), (-0.0, 0.0), (nan, 1.0), (1.0, nan)].map(|(a, b)| min(a, b));
        assert_eq!(bits(&smaller), bits(&[-0.0, -0.0, nan, nan]));
    }

    #[test]
    fn a_point_on_an_axis_or_out_of_sight_has_its_bearing() {
        let far = f64::INFINITY;
        let bearings = [
            (0.0, 1.0),
            (-0.0, 1.0),
            (0.0, -1.0),
            (-0.0, -1.0),
            (0.0, -0.0),
            (-0.0, -0.0),
            (-0.0, 2.0),
            (1.0, 0.0),
            (-1.0, -0.0),
            (far, far),
            (-far, -far),
            (1.0, far),
            (-1.0, far),
            (1.0, -far),
            (far, 1.0),
            (1e300, 1e-300),
            (1e-300, -1e300),
            (f64::NAN, 1.0),
        ]
        .map(|(y, x)| atan2(y, x));

        assert_eq!(
            bits(&bearings),
            bits(&[
                0.0,
                -0.0,
                PI,
                -PI,
                PI,
                -PI,
                -0.0,
                FRAC_PI_2,
                -FRAC_PI_2,
                FRAC_PI_4,
                -2.356194490192345,
                0.0,
                -0.0,
                PI,
                FRAC_PI_2,
                FRAC_PI_2,
                PI,
                f64::NAN,
            ])
        );
    }

    #[test]
    fn an_angle_past_the_bound_is_refused_and_the_last_one_before_it_is_not() {
        let last = 1647099.9999999998;

        assert_eq!(sin(last), Ok(0.6216400377390442));
        assert_eq!(cos(-last), Ok(0.7833030470257343));
        assert_eq!(
            sin(1647100.0).unwrap_err().to_string(),
            "an angle of 1647100 is not below 1647100"
        );
        assert_eq!(
            cos(-2000000.0).unwrap_err().to_string(),
            "an angle of 2000000 is not below 1647100"
        );
    }
}
