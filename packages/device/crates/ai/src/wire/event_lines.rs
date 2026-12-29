use std::fmt;
use std::mem;

use sync_core::json::Json;

// One event as its lines gave it. Its data may hold a person's words, so it is not printed.
#[derive(PartialEq)]
pub(crate) struct NamedEvent {
    pub id: u64,
    pub name: String,
    pub data: Json,
}

impl fmt::Debug for NamedEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "NamedEvent({})", self.id)
    }
}

// What came is no stream of events, or one of them is longer than any may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoEvents;

// A stream of events as its bytes come, cut anywhere: inside a line, and inside a letter.
#[derive(Default)]
pub(crate) struct EventLines {
    // The line that has not ended yet.
    line: Vec<u8>,
    // What the event under way has so far.
    name: String,
    id: Option<u64>,
    data: Option<String>,
}

impl EventLines {
    // The most that one event may hold, with the line that has not ended. The longest answer the service keeps is 528 KB.
    pub const LONGEST_EVENT: usize = 2_000_000;

    // The events that ended with these bytes, and last that there are no more where the stream broke its form.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Result<NamedEvent, NoEvents>> {
        let mut events = Vec::new();

        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            let data = self.data.as_ref().map_or(0, String::len);
            if self.name.len() + data + self.line.len() + piece.len() > EventLines::LONGEST_EVENT {
                events.push(Err(NoEvents));
                return events;
            }

            self.line.extend_from_slice(piece);
            if self.line.ends_with(b"\n") {
                let line = mem::take(&mut self.line);
                events.extend(self.take(&line).transpose());
                if events.last().is_some_and(Result::is_err) {
                    return events;
                }
            }
        }
        events
    }

    // An empty line ends an event. A comment keeps the connection awake and says nothing.
    fn take(&mut self, line: &[u8]) -> Result<Option<NamedEvent>, NoEvents> {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let line = str::from_utf8(line).map_err(|_| NoEvents)?;
        if line.is_empty() {
            return self.ended();
        }

        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.name = value.to_owned(),
            "id" => self.id = value.parse().ok(),
            "data" => match &mut self.data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.data = Some(value.to_owned()),
            },
            _ => {}
        }
        Ok(None)
    }

    // An event without data is none.
    fn ended(&mut self) -> Result<Option<NamedEvent>, NoEvents> {
        let name = mem::take(&mut self.name);
        let id = self.id.take();
        let Some(data) = self.data.take() else {
            return Ok(None);
        };

        let id = id.filter(|id| *id > 0).ok_or(NoEvents)?;
        let data = Json::parse(data.as_bytes()).map_err(|_| NoEvents)?;
        Ok(Some(NamedEvent { id, name, data }))
    }
}
