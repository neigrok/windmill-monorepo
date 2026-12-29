use crate::profile::{Profile, Tool};

// What a turn's calls have used up. It guards a person's data against the model, never against the person.
#[derive(Debug, Default)]
pub struct Gate {
    // Every call let through to run, whatever came of it.
    runs: u64,
    writes: u64,
    // For each group of the profile, in its order, the calls that succeeded.
    successes: Vec<u64>,
}

impl Gate {
    pub const NOT_OFFERED: &'static str = "not-offered";
    pub const TOO_MANY: &'static str = "coach-turn-volume";
    pub const STOPPED: &'static str = "stopped";

    pub fn new(profile: &Profile) -> Gate {
        Gate {
            successes: vec![0; profile.groups().len()],
            ..Gate::default()
        }
    }

    pub fn runs(&self) -> u64 {
        self.runs
    }

    // The code of the first rule that a call of this ability would break now.
    pub fn refusal<'a>(&self, profile: &'a Profile, tool: &Tool) -> Option<&'a str> {
        let mut counted = profile.groups().iter().zip(&self.successes);
        let used_up =
            counted.find(|(group, count)| group.holds(tool.name()) && **count >= group.most());
        if let Some((group, _)) = used_up {
            return Some(group.code());
        }

        let limits = profile.limits();
        let has_no_run = self.runs >= limits.ability_calls();
        let has_no_write = tool.is_a_write() && self.writes >= limits.writes();
        (has_no_run || has_no_write).then_some(Gate::TOO_MANY)
    }

    // Counted before the ability runs, so one that fails or never answers is counted too.
    pub fn count_run(&mut self, tool: &Tool) {
        self.runs += 1;
        self.writes += u64::from(tool.is_a_write());
    }

    pub fn count_success(&mut self, profile: &Profile, tool: &str) {
        let counted = profile.groups().iter().zip(&mut self.successes);
        for (_, count) in counted.filter(|(group, _)| group.holds(tool)) {
            *count += 1;
        }
    }
}
