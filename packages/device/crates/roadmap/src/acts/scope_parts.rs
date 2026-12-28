use device_kit::draft::{Draft, RecordWrite};
use sync_core::id::RecordId;

use crate::drawn::{DrawnRecord, RoadmapScope};

// Records of one scope, in as many parts as the server takes them in.
pub struct ScopeParts {
    scope: RoadmapScope,
    parts: Vec<(RoadmapScope, Draft)>,
    draft: Draft,
    records: usize,
    bytes: usize,
}

impl ScopeParts {
    // What the server takes in one go.
    const PART_RECORDS: usize = 500;
    const PART_BYTES: usize = 1024 * 1024;

    // The first part goes on with a draft of so many records.
    pub fn new(scope: RoadmapScope, begun: Draft, records: usize) -> ScopeParts {
        ScopeParts {
            scope,
            parts: Vec::new(),
            draft: begun,
            records,
            bytes: 0,
        }
    }

    // Records that are written together or not at all, with the links that are made with them. A link made again ends what is still queued of it.
    pub fn with(mut self, writes: Vec<RecordWrite>, links: Vec<RecordId>) -> ScopeParts {
        let made = links.iter().cloned();
        let made = made.map(|link| RecordWrite::put(DrawnRecord::EDGE, link, true));
        let writes: Vec<RecordWrite> = writes.into_iter().chain(made).collect();

        let bytes: usize = writes.iter().map(RecordWrite::measured_bytes).sum();
        let is_full = self.records + writes.len() > ScopeParts::PART_RECORDS
            || self.bytes + bytes > ScopeParts::PART_BYTES;
        if is_full && self.records > 0 {
            self.parts.push((self.scope, self.draft));
            self.draft = Draft::new();
            self.records = 0;
            self.bytes = 0;
        }

        self.records += writes.len();
        self.bytes += bytes;
        let retired = links.iter();
        self.draft = retired.fold(self.draft, |draft, link| {
            draft.retiring(DrawnRecord::EDGE, link)
        });
        self.draft = writes.into_iter().fold(self.draft, Draft::with);
        self
    }

    // Never none: the last one may say nothing.
    pub fn into_parts(mut self) -> Vec<(RoadmapScope, Draft)> {
        self.parts.push((self.scope, self.draft));

        self.parts
    }
}
