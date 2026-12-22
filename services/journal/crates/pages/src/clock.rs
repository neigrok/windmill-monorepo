use crate::errors::{ClockExhausted, ValueError};

// An instant the server's wall clock reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochMillis(u64);

impl EpochMillis {
    pub fn new(millis: u64) -> EpochMillis {
        EpochMillis(millis)
    }

    pub fn millis(self) -> u64 {
        self.0
    }
}

// What a content clock holds and a content stamp begins with, ordered by milliseconds, then counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClockPair {
    millis: u64,
    counter: u32,
}

impl ClockPair {
    pub const ZERO: ClockPair = ClockPair {
        millis: 0,
        counter: 0,
    };
    // The last whole number every client's JavaScript holds exactly.
    pub const MAX_MILLIS: u64 = (1 << 53) - 1;

    pub fn new(millis: i64, counter: i64) -> Result<ClockPair, ValueError> {
        let millis = match u64::try_from(millis) {
            Ok(safe) if safe <= ClockPair::MAX_MILLIS => safe,
            Ok(_) | Err(_) => return Err(ValueError::StampMillis { millis }),
        };
        let counter = u32::try_from(counter).map_err(|_| ValueError::StampCounter { counter })?;

        Ok(ClockPair { millis, counter })
    }

    pub fn millis(self) -> u64 {
        self.millis
    }

    pub fn counter(self) -> u32 {
        self.counter
    }

    // The first pair after this one that is not before now; a full counter carries into the milliseconds.
    pub fn next(self, now: EpochMillis) -> Result<ClockPair, ClockExhausted> {
        if now.millis() > ClockPair::MAX_MILLIS {
            return Err(ClockExhausted::new(self, now));
        }
        if now.millis() > self.millis {
            return Ok(ClockPair {
                millis: now.millis(),
                counter: 0,
            });
        }

        match self.counter.checked_add(1) {
            Some(counter) => Ok(ClockPair { counter, ..self }),
            None if self.millis < ClockPair::MAX_MILLIS => Ok(ClockPair {
                millis: self.millis + 1,
                counter: 0,
            }),
            None => Err(ClockExhausted::new(self, now)),
        }
    }
}

// When a page's document was written, by its writer's own clock: the later one stands, whenever it arrives.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentStamp {
    pair: ClockPair,
    actor: String,
}

impl DocumentStamp {
    pub const MAX_ACTOR_BYTES: usize = 64;
    pub const UNSET: DocumentStamp = DocumentStamp {
        pair: ClockPair::ZERO,
        actor: String::new(),
    };

    pub fn new(pair: ClockPair, actor: &str) -> Result<DocumentStamp, ValueError> {
        let is_printable = actor.bytes().all(|byte| matches!(byte, b' '..=b'~'));
        if actor.len() > DocumentStamp::MAX_ACTOR_BYTES || !is_printable {
            return Err(ValueError::Actor {
                actor: actor.to_owned(),
            });
        }
        if actor.is_empty() && pair != ClockPair::ZERO {
            return Err(ValueError::ActorAbsent {
                millis: pair.millis(),
                counter: pair.counter(),
            });
        }

        Ok(DocumentStamp {
            pair,
            actor: actor.to_owned(),
        })
    }

    pub fn minted(clock: ContentClock) -> DocumentStamp {
        DocumentStamp {
            pair: clock.pair(),
            actor: ContentClock::ACTOR.to_owned(),
        }
    }

    pub fn pair(&self) -> ClockPair {
        self.pair
    }

    pub fn actor(&self) -> &str {
        &self.actor
    }
}

// The server's own clock for the content stamps it mints, apart from the clock its engine stamps rows by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentClock(ClockPair);

impl ContentClock {
    pub const ACTOR: &str = "srv";

    pub fn new(pair: ClockPair) -> ContentClock {
        ContentClock(pair)
    }

    pub fn pair(self) -> ClockPair {
        self.0
    }

    // Ticks past the stamp it observes, so what it mints next is later than that stamp and all it minted before.
    pub fn tick(
        self,
        observed: &DocumentStamp,
        now: EpochMillis,
    ) -> Result<ContentClock, ClockExhausted> {
        self.0.max(observed.pair()).next(now).map(ContentClock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stamp_orders_by_milliseconds_then_counter_then_actor() {
        let mut stamps = [
            DocumentStamp::new(ClockPair::new(200, 0).unwrap(), "actor-a").unwrap(),
            DocumentStamp::new(ClockPair::new(100, 10).unwrap(), "actor-a").unwrap(),
            DocumentStamp::new(ClockPair::new(100, 9).unwrap(), "actor:b").unwrap(),
            DocumentStamp::new(ClockPair::new(100, 9).unwrap(), "actor-a").unwrap(),
            DocumentStamp::new(ClockPair::ZERO, "actor-a").unwrap(),
            DocumentStamp::UNSET,
        ];
        stamps.sort();

        let texts = stamps.map(|stamp| {
            let pair = stamp.pair();
            format!("{}:{}:{}", pair.millis(), pair.counter(), stamp.actor())
        });
        assert_eq!(
            texts,
            [
                "0:0:",
                "0:0:actor-a",
                "100:9:actor-a",
                "100:9:actor:b",
                "100:10:actor-a",
                "200:0:actor-a"
            ]
        );
    }

    #[test]
    fn a_refused_stamp_names_the_bound_that_refused_it() {
        assert_eq!(
            ClockPair::new(9_007_199_254_740_992, 0).unwrap_err().to_string(),
            "a content stamp's milliseconds are 0 to 9007199254740991, and 9007199254740992 is not"
        );
        assert_eq!(
            ClockPair::new(0, 4_294_967_296).unwrap_err().to_string(),
            "a content stamp's counter is 0 to 4294967295, and 4294967296 is not"
        );

        assert_eq!(
            DocumentStamp::new(ClockPair::ZERO, "actor\n").unwrap_err().to_string(),
            "a content stamp's actor is up to 64 bytes of printable ASCII, and \"actor\\n\" is not"
        );
        assert_eq!(
            DocumentStamp::new(ClockPair::new(0, 1).unwrap(), "").unwrap_err().to_string(),
            "only the unset content stamp names no actor, and 0:1 is set"
        );
    }

    #[test]
    fn a_clock_ticks_past_the_latest_of_itself_the_observed_stamp_and_now() {
        let clock = ContentClock::new(ClockPair::new(200, 5).unwrap());
        let earlier = DocumentStamp::new(ClockPair::new(100, 9).unwrap(), "actor-a").unwrap();
        let later = DocumentStamp::new(ClockPair::new(200, 8).unwrap(), "actor-a").unwrap();
        let full =
            DocumentStamp::new(ClockPair::new(300, 4_294_967_295).unwrap(), "actor-a").unwrap();

        let ticked = [
            clock.tick(&earlier, EpochMillis::new(200)),
            clock.tick(&later, EpochMillis::new(200)),
            clock.tick(&full, EpochMillis::new(200)),
            clock.tick(&later, EpochMillis::new(400)),
        ];

        let pairs = ticked.map(|clock| {
            let pair = clock.unwrap().pair();
            (pair.millis(), pair.counter())
        });
        assert_eq!(pairs, [(200, 6), (200, 9), (301, 0), (400, 0)]);
    }

    #[test]
    fn a_clock_at_its_end_mints_nothing_rather_than_an_earlier_stamp() {
        let clock = ContentClock::new(ClockPair::ZERO);
        let last_pair = ClockPair::new(9_007_199_254_740_991, 4_294_967_295).unwrap();
        let last_stamp = DocumentStamp::new(last_pair, "actor-a").unwrap();

        assert_eq!(
            clock.tick(&last_stamp, EpochMillis::new(100)).unwrap_err().to_string(),
            "no content stamp follows 9007199254740991:4294967295 at 100, \
             since its milliseconds end at 9007199254740991"
        );
        assert_eq!(
            clock
                .tick(
                    &DocumentStamp::UNSET,
                    EpochMillis::new(9_007_199_254_740_992)
                )
                .unwrap_err()
                .to_string(),
            "no content stamp follows 0:0 at 9007199254740992, \
             since its milliseconds end at 9007199254740991"
        );
    }
}
