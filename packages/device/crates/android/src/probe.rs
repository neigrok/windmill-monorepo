use std::process;
use std::sync::Arc;

use device_app::entry::Entry;
use device_app::report::{CallName, Report};
use device_app::turn::Turn;
use device_graph::layout::engine::LayoutName;
use device_graph::picture::Picture;
use device_graph::roadmap::Roadmap;
use device_graph::steps::{Stamp, Step, StepId};
use product_vectors::errors::CaseError;
use product_vectors::file::VectorFile;
use product_vectors::verdict::Verdict;

use crate::graph::GraphSeatsOut;
use crate::turn::TurnOut;

// What shows this bridge at work: the products' shared cases, the calls a screen will make, and the ways to fail.
#[derive(uniffi::Object)]
pub struct Probe(Entry);

#[uniffi::export]
impl Probe {
    #[uniffi::constructor]
    pub fn new() -> Probe {
        Probe(Entry::new())
    }

    pub fn answer_vectors(&self) -> Vec<FileVerdictOut> {
        VectorFile::all()
            .into_iter()
            .map(|file| {
                let answered = self.0.run(CallName::new("probe.answer_vectors"), || {
                    file.answer_cases()
                });
                FileVerdictOut::new(file, answered)
            })
            .collect()
    }

    // A list as a screen gets one: whole and frozen here, read there in windows.
    pub fn list(&self, rows: u32) -> Arc<ProbeList> {
        Arc::new(ProbeList::new(rows))
    }

    // Where the steps of a layout's case are seated, as a screen is handed them. None of what is no roadmap.
    pub fn seat(&self, steps: Vec<CaseStep>) -> Option<GraphSeatsOut> {
        let roadmap = Roadmap::new(steps.iter().map(CaseStep::step).collect()).ok()?;
        let picture = Picture::new(roadmap, LayoutName::Bubble).ok()?;

        Some(GraphSeatsOut::from(&picture))
    }

    pub fn echo(&self, bytes: Vec<u8>) -> Vec<u8> {
        bytes
    }

    // A call that panics with words no report may repeat.
    #[expect(clippy::panic, reason = "the failure is what this call is for")]
    pub fn fail(&self) -> TurnOut {
        let answered: Result<Turn, Report> = self.0.run(CallName::new("probe.fail"), || {
            panic!("a page of John Doe's journal")
        });
        TurnOut::from(&Turn::from(answered))
    }

    // Ends the process from below, as a mistake in native code would.
    pub fn crash(&self) {
        process::abort();
    }
}

impl Default for Probe {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(uniffi::Object)]
pub struct ProbeList(Vec<ProbeRow>);

#[uniffi::export]
impl ProbeList {
    pub fn count(&self) -> u32 {
        self.0.len() as u32
    }

    pub fn window(&self, first: u32, count: u32) -> Vec<ProbeRow> {
        self.0.iter().skip(first as usize).take(count as usize).cloned().collect()
    }
}

impl ProbeList {
    fn new(rows: u32) -> ProbeList {
        ProbeList(
            (1..=rows)
                .map(|number| ProbeRow {
                    id: format!("big-task-{number}"),
                    title: format!("Big task {number}, as long as a step's title often is"),
                    detail: Some(format!("{number} of {rows} steps")),
                    complete: number % 2 == 0,
                })
                .collect(),
        )
    }
}

#[derive(Clone, uniffi::Record)]
pub struct ProbeRow {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
    pub complete: bool,
}

// A step as the layout's cases write one, but for its stamp, which is in its three parts.
#[derive(uniffi::Record)]
pub struct CaseStep {
    pub id: String,
    pub label: String,
    pub ord: String,
    pub born_ms: u64,
    pub born_counter: u64,
    pub born_actor: String,
    pub color: String,
    pub follows: Vec<String>,
}

impl CaseStep {
    fn step(&self) -> Step {
        Step::new(
            StepId::new(&self.id),
            &self.label,
            &self.ord,
            Stamp::new(self.born_ms, self.born_counter, &self.born_actor),
            &self.color,
            self.follows.iter().map(|id| StepId::new(id)).collect(),
        )
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "FileVerdict")]
pub struct FileVerdictOut {
    pub path: String,
    pub claimed: u32,
    pub failures: Vec<String>,
}

impl FileVerdictOut {
    fn new(
        file: VectorFile,
        answered: Result<Result<Verdict, CaseError>, Report>,
    ) -> FileVerdictOut {
        let path = file.path().to_owned();
        match answered {
            Ok(Ok(verdict)) => FileVerdictOut {
                path,
                claimed: verdict.claimed(),
                failures: verdict.failures().to_vec(),
            },
            Ok(Err(unread)) => FileVerdictOut {
                path,
                claimed: 0,
                failures: vec![unread.to_string()],
            },
            Err(report) => FileVerdictOut {
                path,
                claimed: 0,
                failures: vec![format!("{report:?}")],
            },
        }
    }
}
