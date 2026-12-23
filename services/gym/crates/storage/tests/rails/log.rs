use sync_core::json::Json;

// One person's log: so many finished workouts of an hour, a day apart, of three sets each, and one more left open.
#[derive(Clone, Copy)]
pub struct Log {
    owner: &'static str,
    workouts: u64,
    is_open: bool,
}

impl Log {
    pub const SEEDS: &'static str =
        r#"{"back-squat": {"name": "Back Squat", "equipment": "barbell"}}"#;

    const FIRST_START: u64 = 1_700_000_000_000;
    const DAY: u64 = 86_400_000;
    const HOUR: u64 = 3_600_000;

    pub fn new(owner: &'static str, workouts: u64, is_open: bool) -> Self {
        Self {
            owner,
            workouts,
            is_open,
        }
    }

    pub fn start(at: u64) -> u64 {
        Self::FIRST_START + at * Self::DAY
    }

    // When the open workout started, or the next one would.
    pub fn next_start(&self) -> u64 {
        Self::start(self.workouts)
    }

    // An alive row as the server wrote it at `at`, its registers as `"name": value` pairs and any server part after them.
    pub fn row(
        record: &str,
        id: &str,
        at: u64,
        registers: &[(&str, &str)],
        server: &str,
    ) -> String {
        let stamp = format!("{at}:0:srv");
        let registers: Vec<String> = registers
            .iter()
            .map(|(name, value)| format!(r#""{name}": [{value}, "{stamp}"]"#))
            .collect();
        format!(
            r#"{{"t": "{record}", "id": "{id}", "life": ["alive", "{stamp}"], "born": "{stamp}", "seq": 1,
                "rc": {at}, "ru": {at}, "f": {{{}}}{server}}}"#,
            registers.join(", ")
        )
    }

    fn rows(&self) -> Vec<String> {
        let owner = self.owner;
        let mut rows = Vec::new();
        for at in 0..self.workouts + u64::from(self.is_open) {
            let started_at = Self::start(at);
            let workout = format!("{owner}-workout-{at:05}");
            let start = started_at.to_string();
            let finish = (started_at + Self::HOUR).to_string();

            let mut registers = vec![("startedAt", start.as_str())];
            if at < self.workouts {
                registers.extend([("finishedAt", finish.as_str()), ("closedBy", r#""finish""#)]);
            }
            rows.push(Self::row("session", &workout, started_at, &registers, ""));

            for number in 1..=3 {
                let registers = [
                    ("sessionId", format!(r#""{workout}""#)),
                    ("exerciseId", r#""back-squat""#.to_owned()),
                    ("weightKg", "80".to_owned()),
                    ("reps", "5".to_owned()),
                    ("note", r#""""#.to_owned()),
                    ("completedAt", (started_at + number * 60_000).to_string()),
                ];
                rows.push(Self::row(
                    "set",
                    &format!("{owner}-set-{at:05}-{number}"),
                    started_at,
                    &registers.each_ref().map(|(name, value)| (*name, value.as_str())),
                    &format!(r#", "v": {{"setNumber": {number}}}"#),
                ));
            }
        }
        rows
    }

    pub fn state(logs: &[Log]) -> Json {
        Self::state_beside(logs, &[])
    }

    // The accounts of these logs, the first holding more rows than its log.
    pub fn state_beside(logs: &[Log], beside: &[String]) -> Json {
        let mut accounts = Vec::new();
        let mut scopes = Vec::new();
        let mut rows = Vec::new();
        for (place, log) in logs.iter().enumerate() {
            let owner = log.owner;
            let mut held = log.rows();
            if place == 0 {
                held.extend_from_slice(beside);
            }
            accounts.push(format!(r#""{owner}": {{"name": "{owner}"}}"#));
            scopes.push(format!(
                r#""acct:{owner}/gym": {{"kind": "product", "owner": "{owner}", "state": "alive", "seq": 1,
                    "counters": {{}}, "digest": "{}"}}"#,
                "0".repeat(64)
            ));
            rows.push(format!(r#""acct:{owner}/gym": [{}]"#, held.join(", ")));
        }

        let state = format!(
            r#"{{"epoch": "ep-1", "clock": {{"ms": 0, "counter": 0}}, "accounts": {{{}}}, "scopes": {{{}}},
                "rows": {{{}}}, "product": {{"seeds": {}}}}}"#,
            accounts.join(", "),
            scopes.join(", "),
            rows.join(", "),
            Self::SEEDS
        );
        Json::parse(state.as_bytes()).unwrap()
    }
}
