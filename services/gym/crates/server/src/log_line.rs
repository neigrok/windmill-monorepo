use actions::errors::NoLogTurn;
use actions::reads::LogTurns;
use service_shell::line::{Line, Place};

// The one line to a whole log, whoever reads it: a tool, a link, and the making of a snapshot.
pub struct LogLine {
    line: Line,
}

impl LogLine {
    pub fn new(at_once: usize) -> Self {
        Self {
            line: Line::new(at_once),
        }
    }
}

impl LogTurns for LogLine {
    type Turn = Place;

    async fn take(&self) -> Result<Place, NoLogTurn> {
        self.line.take_place().await.map_err(|_| NoLogTurn::new(Line::PATIENCE))
    }
}
