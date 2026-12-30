use product_journal::clock::EpochMillis;

// What a claim is for. A backlog's pages are cut one by one before any of them is judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    // Cut where that is owed, then judged.
    Derive,
    // Cut by the segmenter, which is paid for, and handed back.
    CutAlone,
    // Placed again by the embedder and handed back: nothing is paid for.
    PlaceAlone,
}

impl Work {
    pub fn name(self) -> &'static str {
        match self {
            Work::Derive => "derive",
            Work::CutAlone => "cut_alone",
            Work::PlaceAlone => "place_alone",
        }
    }
}

// The calls for an owed page that got no answer in a row: how many since its last save, and since when it waits for one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnansweredCalls {
    count: u32,
    since: Option<EpochMillis>,
}

impl UnansweredCalls {
    pub fn new(count: u32, since: Option<EpochMillis>) -> UnansweredCalls {
        UnansweredCalls { count, since }
    }

    pub fn count(self) -> u32 {
        self.count
    }

    pub fn since(self) -> Option<EpochMillis> {
        self.since
    }

    pub fn with_one_more(self, now: EpochMillis) -> UnansweredCalls {
        UnansweredCalls {
            count: self.count + 1,
            ..self.with_none_taken(now)
        }
    }

    // One that the AI service did not take is none of the page's, but the page waits for its answer all the same.
    pub fn with_none_taken(self, now: EpochMillis) -> UnansweredCalls {
        UnansweredCalls {
            since: self.since.or(Some(now)),
            ..self
        }
    }

    // The page is asked about anew, and still waits.
    pub fn uncounted(self) -> UnansweredCalls {
        UnansweredCalls { count: 0, ..self }
    }
}

// When the last judgements were begun, the oldest first, as many as a day allows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentJudgements<const A_DAY: usize>(Vec<EpochMillis>);

impl<const A_DAY: usize> RecentJudgements<A_DAY> {
    pub fn new(times: Vec<EpochMillis>) -> RecentJudgements<A_DAY> {
        RecentJudgements(times)
    }

    pub fn times(&self) -> &[EpochMillis] {
        &self.0
    }

    // When there is room for one more: once the oldest of a full day is a day old.
    pub fn has_room_at(&self) -> EpochMillis {
        match self.0.len().checked_sub(A_DAY) {
            Some(oldest) => self.0[oldest].plus_millis(EpochMillis::DAY_MILLIS),
            None => EpochMillis::new(0),
        }
    }

    // How many of them are less than a day old.
    pub fn count_in_last_day(&self, now: EpochMillis) -> usize {
        let day_ends = self.0.iter().map(|time| time.plus_millis(EpochMillis::DAY_MILLIS));

        day_ends.filter(|day_end| now < *day_end).count()
    }

    pub fn with_begun(self, now: EpochMillis) -> RecentJudgements<A_DAY> {
        let mut times = self.0;
        times.push(now);
        let spare = times.len().saturating_sub(A_DAY);
        times.drain(..spare);

        RecentJudgements(times)
    }

    // Without the last one, which was never made. What it pushed out was more than a day old.
    pub fn without_last(self) -> RecentJudgements<A_DAY> {
        let mut times = self.0;
        times.pop();

        RecentJudgements(times)
    }
}
