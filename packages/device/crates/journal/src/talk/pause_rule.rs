use std::fmt;

// How loud a frame is: the sum of its samples' squares by their number, rounded down. It is printed nowhere, as nothing of a recording is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Energy(u64);

impl Energy {
    pub const FRAME_SAMPLES: usize = 2_400;
    const SPEECH_MIN: u64 = 10_737;

    pub fn new(energy: u64) -> Energy {
        Energy(energy)
    }

    pub fn measured(samples: &[i16]) -> Energy {
        let squares = samples.iter().map(|sample| u64::from(sample.unsigned_abs()).pow(2));

        Energy(squares.sum::<u64>() / Energy::FRAME_SAMPLES as u64)
    }

    fn is_speech_over(self, floor: u64) -> bool {
        self.0 >= Energy::SPEECH_MIN && self.0 >= 10 * floor
    }

    // As a screen draws it: nothing 60 decibels under the loudest that a sample can be, and all of it 10 under.
    pub fn loudness(self) -> Loudness {
        let loudest = f64::from(i16::MAX).powi(2);
        let decibels = 10.0 * (self.0.max(1) as f64 / loudest).log10();
        let share = ((decibels + 60.0) / 50.0).clamp(0.0, 1.0);

        Loudness((share * 100.0).round() as u8)
    }
}

impl fmt::Debug for Energy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Energy")
    }
}

// How loud somebody is, in hundredths of all that a screen draws. It is printed nowhere either.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Loudness(u8);

impl Loudness {
    pub fn hundredths(self) -> u8 {
        self.0
    }
}

impl fmt::Debug for Loudness {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Loudness")
    }
}

// Where a person pauses, so that the service can settle what it heard. It counts in whole numbers, so every surface pauses at the same frame.
#[derive(Default)]
pub struct PauseRule {
    // Of the last ten whole blocks of frames, each the mean of its ten.
    blocks: Vec<u64>,
    filling: u64,
    filled: u64,
    speech_frames: u32,
    quiet_frames: u32,
}

impl PauseRule {
    const BLOCK_FRAMES: u64 = 10;
    const BLOCKS: usize = 10;
    const PAUSE_FRAMES: u32 = 7;
    const LEAST_SPEECH_FRAMES: u32 = 10;

    // Whether anybody speaks in frames that nobody was sent, judged as a call's first ones are.
    pub fn finds_speech(energies: &[Energy]) -> bool {
        let mut rule = PauseRule::default();

        energies.iter().any(|energy| rule.hears_speech(*energy))
    }

    // Whether what was said is to be settled after this frame: it is the seventh in a row without speech, and ten with it came before them.
    pub fn commits_after(&mut self, energy: Energy) -> bool {
        if self.hears_speech(energy) {
            self.speech_frames += 1;
            self.quiet_frames = 0;
        } else {
            self.quiet_frames += 1;
        }

        let is_pause = self.quiet_frames >= PauseRule::PAUSE_FRAMES
            && self.speech_frames >= PauseRule::LEAST_SPEECH_FRAMES;
        if is_pause {
            self.speech_frames = 0;
            self.quiet_frames = 0;
        }
        is_pause
    }

    // The floor is the quietest of the blocks that were whole before this frame, which itself fills the next.
    fn hears_speech(&mut self, energy: Energy) -> bool {
        let floor = self.blocks.iter().copied().min().unwrap_or_default();

        self.filling += energy.0;
        self.filled += 1;
        if self.filled == PauseRule::BLOCK_FRAMES {
            if self.blocks.len() == PauseRule::BLOCKS {
                self.blocks.remove(0);
            }
            self.blocks.push(self.filling / PauseRule::BLOCK_FRAMES);
            self.filling = 0;
            self.filled = 0;
        }

        energy.is_speech_over(floor)
    }
}

impl fmt::Debug for PauseRule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PauseRule")
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::{Json, ObjectBuilder};

    use super::*;

    // A list of the shared cases, whose item is a value, or a value and how often it comes in a row.
    fn listed(list: &Json) -> Vec<i64> {
        let integer = |json: &Json| json.as_number().unwrap().safe_integer().unwrap();
        let runs = list.as_array().unwrap().iter().map(|item| match item.as_array() {
            Some([value, count]) => vec![integer(value); integer(count) as usize],
            Some(run) => panic!("a run is a value and its count, not {} items", run.len()),
            None => vec![integer(item)],
        });

        runs.flatten().collect()
    }

    #[test]
    fn a_frame_is_measured_and_a_pause_found_as_the_shared_cases_say() {
        let cases = include_str!("../../../../../api-contract/journal/talk/pauses.json");
        let cases = Json::parse(cases.as_bytes()).unwrap();
        let cases = cases.as_array().unwrap();

        for case in cases {
            let name = case.get("name").unwrap().as_str().unwrap();
            let input = case.get("input").unwrap();

            let answer = match input.get("op").unwrap().as_str().unwrap() {
                "PauseRule.energy" => {
                    let samples = listed(input.get("samples").unwrap());
                    let samples: Vec<i16> =
                        samples.into_iter().map(|sample| sample.try_into().unwrap()).collect();
                    ObjectBuilder::new().count("energy", Energy::measured(&samples).0)
                }
                "PauseRule.commits" => {
                    let mut rule = PauseRule::default();
                    let energies = listed(input.get("energies").unwrap());
                    let frames = (1..).zip(energies);
                    let commits = frames
                        .filter(|(_, energy)| rule.commits_after(Energy::new(*energy as u64)))
                        .map(|(frame, _)| Json::Number(sync_core::number::Number::count(frame)));
                    ObjectBuilder::new().json("commits", Json::Array(commits.collect()))
                }
                other => panic!("{name}: no rule of a pause is called {other}"),
            };

            assert_eq!(&answer.object(), case.get("expect").unwrap(), "{name}");
        }

        assert_eq!(cases.len(), 28);
    }
}
