use crate::errors::CaseError;
use crate::gym::{note_text, training_reads, units};
use crate::journal::{quotes, values};
use crate::roadmap::{addresses, link_urls, reads, slugs};
use crate::verdict::Verdict;

// A file of shared cases some of which a product answers, held as it stands in the contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VectorFile {
    GymTrainingReads,
    GymUnits,
    GymNoteText,
    JournalValues,
    JournalEchoQuotes,
    RoadmapAccount,
    RoadmapDiagnostics,
    RoadmapFolders,
    RoadmapGraph,
    RoadmapGuides,
    RoadmapLanding,
    RoadmapLegend,
    RoadmapPointers,
    RoadmapProgress,
    RoadmapSearch,
    RoadmapSlugs,
    RoadmapAddresses,
    RoadmapLinkUrls,
}

impl VectorFile {
    pub fn all() -> [VectorFile; 18] {
        [
            VectorFile::GymTrainingReads,
            VectorFile::GymUnits,
            VectorFile::GymNoteText,
            VectorFile::JournalValues,
            VectorFile::JournalEchoQuotes,
            VectorFile::RoadmapAccount,
            VectorFile::RoadmapDiagnostics,
            VectorFile::RoadmapFolders,
            VectorFile::RoadmapGraph,
            VectorFile::RoadmapGuides,
            VectorFile::RoadmapLanding,
            VectorFile::RoadmapLegend,
            VectorFile::RoadmapPointers,
            VectorFile::RoadmapProgress,
            VectorFile::RoadmapSearch,
            VectorFile::RoadmapSlugs,
            VectorFile::RoadmapAddresses,
            VectorFile::RoadmapLinkUrls,
        ]
    }

    // Its place under packages/api-contract.
    pub fn path(self) -> &'static str {
        match self {
            VectorFile::GymTrainingReads => "gym/domain/training-reads.json",
            VectorFile::GymUnits => "gym/domain/units.json",
            VectorFile::GymNoteText => "gym-note-text.json",
            VectorFile::JournalValues => "journal/domain/values.json",
            VectorFile::JournalEchoQuotes => "journal/domain/echo-quotes.json",
            VectorFile::RoadmapAccount => "roadmap/domain/account.json",
            VectorFile::RoadmapDiagnostics => "roadmap/domain/diagnostics.json",
            VectorFile::RoadmapFolders => "roadmap/domain/folders.json",
            VectorFile::RoadmapGraph => "roadmap/domain/graph.json",
            VectorFile::RoadmapGuides => "roadmap/domain/guides.json",
            VectorFile::RoadmapLanding => "roadmap/domain/landing.json",
            VectorFile::RoadmapLegend => "roadmap/domain/legend.json",
            VectorFile::RoadmapPointers => "roadmap/domain/pointers.json",
            VectorFile::RoadmapProgress => "roadmap/domain/progress.json",
            VectorFile::RoadmapSearch => "roadmap/domain/search.json",
            VectorFile::RoadmapSlugs => "sync/corpus/derive/slug.json",
            VectorFile::RoadmapAddresses => "roadmap-addresses.json",
            VectorFile::RoadmapLinkUrls => "roadmap-link-urls.json",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            VectorFile::GymTrainingReads => {
                include_str!("../../../../api-contract/gym/domain/training-reads.json")
            }
            VectorFile::GymUnits => include_str!("../../../../api-contract/gym/domain/units.json"),
            VectorFile::GymNoteText => include_str!("../../../../api-contract/gym-note-text.json"),
            VectorFile::JournalValues => {
                include_str!("../../../../api-contract/journal/domain/values.json")
            }
            VectorFile::JournalEchoQuotes => {
                include_str!("../../../../api-contract/journal/domain/echo-quotes.json")
            }
            VectorFile::RoadmapAccount => {
                include_str!("../../../../api-contract/roadmap/domain/account.json")
            }
            VectorFile::RoadmapDiagnostics => {
                include_str!("../../../../api-contract/roadmap/domain/diagnostics.json")
            }
            VectorFile::RoadmapFolders => {
                include_str!("../../../../api-contract/roadmap/domain/folders.json")
            }
            VectorFile::RoadmapGraph => {
                include_str!("../../../../api-contract/roadmap/domain/graph.json")
            }
            VectorFile::RoadmapGuides => {
                include_str!("../../../../api-contract/roadmap/domain/guides.json")
            }
            VectorFile::RoadmapLanding => {
                include_str!("../../../../api-contract/roadmap/domain/landing.json")
            }
            VectorFile::RoadmapLegend => {
                include_str!("../../../../api-contract/roadmap/domain/legend.json")
            }
            VectorFile::RoadmapPointers => {
                include_str!("../../../../api-contract/roadmap/domain/pointers.json")
            }
            VectorFile::RoadmapProgress => {
                include_str!("../../../../api-contract/roadmap/domain/progress.json")
            }
            VectorFile::RoadmapSearch => {
                include_str!("../../../../api-contract/roadmap/domain/search.json")
            }
            VectorFile::RoadmapSlugs => {
                include_str!("../../../../api-contract/sync/corpus/derive/slug.json")
            }
            VectorFile::RoadmapAddresses => {
                include_str!("../../../../api-contract/roadmap-addresses.json")
            }
            VectorFile::RoadmapLinkUrls => {
                include_str!("../../../../api-contract/roadmap-link-urls.json")
            }
        }
    }

    // Every claimed case put to its product.
    pub fn answer_cases(self) -> Result<Verdict, CaseError> {
        match self {
            VectorFile::GymTrainingReads => training_reads::answer_cases(self.text()),
            VectorFile::GymUnits => units::answer_cases(self.text()),
            VectorFile::GymNoteText => note_text::answer_cases(self.text()),
            VectorFile::JournalValues => values::answer_cases(self.text()),
            VectorFile::JournalEchoQuotes => quotes::answer_cases(self.text()),
            VectorFile::RoadmapAccount
            | VectorFile::RoadmapDiagnostics
            | VectorFile::RoadmapFolders
            | VectorFile::RoadmapGraph
            | VectorFile::RoadmapGuides
            | VectorFile::RoadmapLanding
            | VectorFile::RoadmapLegend
            | VectorFile::RoadmapPointers
            | VectorFile::RoadmapProgress
            | VectorFile::RoadmapSearch => reads::answer_cases(self.text()),
            VectorFile::RoadmapSlugs => slugs::answer_cases(self.text()),
            VectorFile::RoadmapAddresses => addresses::answer_cases(self.text()),
            VectorFile::RoadmapLinkUrls => link_urls::answer_cases(self.text()),
        }
    }
}
