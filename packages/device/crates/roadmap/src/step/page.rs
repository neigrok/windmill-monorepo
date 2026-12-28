use std::sync::Arc;

use product_roadmap::records::Link;

use crate::board::BoardRow;
use crate::step::draft::StepDraft;
use crate::step::workspace::Workspace;

// One step with all that its page shows, as the roadmap stood at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepPage {
    row: Arc<BoardRow>,
    links: Vec<Link>,
    requires: Vec<Arc<BoardRow>>,
    opens: Vec<Arc<BoardRow>>,
    relocks: usize,
    workspace: Workspace,
    draft: StepDraft,
}

impl StepPage {
    pub fn new(row: Arc<BoardRow>) -> StepPage {
        StepPage {
            row,
            links: Vec::new(),
            requires: Vec::new(),
            opens: Vec::new(),
            relocks: 0,
            workspace: Workspace::default(),
            draft: StepDraft::default(),
        }
    }

    pub fn with_links(self, links: Vec<Link>) -> StepPage {
        StepPage { links, ..self }
    }

    // The steps it follows and those that follow it, each in authored order. It waits for those that are not done, and they come first: the ones that can be done now, and then the ones that wait themselves.
    pub fn with_neighbours(
        self,
        mut requires: Vec<Arc<BoardRow>>,
        opens: Vec<Arc<BoardRow>>,
    ) -> StepPage {
        requires.sort_by_key(|row| row.reach());

        StepPage {
            requires,
            opens,
            ..self
        }
    }

    pub fn with_relocks(self, relocks: usize) -> StepPage {
        StepPage { relocks, ..self }
    }

    pub fn with_workspace(self, workspace: Workspace) -> StepPage {
        StepPage { workspace, ..self }
    }

    pub fn with_draft(self, draft: StepDraft) -> StepPage {
        StepPage { draft, ..self }
    }

    pub fn row(&self) -> &BoardRow {
        &self.row
    }

    // The links that the step itself carries, whoever sees it.
    pub fn links(&self) -> &[Link] {
        &self.links
    }

    pub fn requires(&self) -> &[Arc<BoardRow>] {
        &self.requires
    }

    pub fn opens(&self) -> &[Arc<BoardRow>] {
        &self.opens
    }

    // How many steps its Reset locks again.
    pub fn relocks(&self) -> usize {
        self.relocks
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub fn draft(&self) -> &StepDraft {
        &self.draft
    }
}
