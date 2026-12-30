use device_kit::draft::RecordWrite;
use product_roadmap::errors::TextError;
use product_roadmap::ids::KindId;
use product_roadmap::records::Kind;
use product_roadmap::values::{KindDescription, KindLabel};
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::drawn::DrawnRecord;
use crate::errors::Refusal;

// What is said of a kind, held to its bounds before the store is asked. What is not named stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KindWords {
    label: Option<KindLabel>,
    description: Option<KindDescription>,
}

impl KindWords {
    pub fn with_label(self, label: &str) -> Result<KindWords, TextError> {
        Ok(KindWords {
            label: Some(KindLabel::new(label)?),
            ..self
        })
    }

    pub fn with_description(self, description: &str) -> Result<KindWords, TextError> {
        Ok(KindWords {
            description: Some(KindDescription::new(description)?),
            ..self
        })
    }

    pub fn label(&self) -> &str {
        self.label.as_ref().map_or("", KindLabel::as_str)
    }

    pub fn description(&self) -> &str {
        self.description.as_ref().map_or("", KindDescription::as_str)
    }
}

// One kind of a roadmap as an act finds it: drawn, or deleted by somebody else, of which the phone keeps only that it was, or never heard of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldKind {
    id: KindId,
    drawn: Option<Kind>,
    is_spent: bool,
}

impl HeldKind {
    pub fn new(id: KindId, drawn: Option<Kind>, is_spent: bool) -> HeldKind {
        HeldKind {
            id,
            drawn,
            is_spent,
        }
    }

    pub fn drawn(&self) -> Option<&Kind> {
        self.drawn.as_ref()
    }

    // A change carries the kind's life, so one that was deleted comes back with it. None where nothing changes.
    pub fn changed(&self, words: &KindWords) -> Result<Option<RecordWrite>, Refusal> {
        if self.drawn.is_none() && !self.is_spent {
            return Err(Refusal::GoneKind(self.id.clone()));
        }

        let label = words.label.as_ref().map(KindLabel::as_str);
        let label = label.filter(|label| *label != self.drawn.as_ref().map_or("", Kind::label));
        let stands = self.drawn.as_ref().map_or("", Kind::description);
        let description = words.description.as_ref().map(KindDescription::as_str);
        let description = description.filter(|description| *description != stands);
        if label.is_none() && description.is_none() {
            return Ok(None);
        }

        let mut write = RecordWrite::revive(DrawnRecord::KIND, RecordId::named(self.id.as_str()));
        if let Some(label) = label {
            write = write.with_value("label", Json::String(label.into()));
        }
        if let Some(description) = description {
            write = write.with_value("description", Json::String(description.into()));
        }
        Ok(Some(write))
    }
}
