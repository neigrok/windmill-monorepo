use product_roadmap::errors::{LinksError, TextError};
use product_roadmap::records::Link;
use product_roadmap::values::{
    KindDescription, KindLabel, Links, StepDescription, StepLabel, SubtaskLabel,
};

use crate::coach::refusal::RefusalCode;

// The texts one call sends, each held to what its record may keep, and what is wrong with those that pass it.
#[derive(Default)]
pub struct SentTexts(Vec<TextError>);

impl SentTexts {
    pub fn with_label(self, label: Option<&str>) -> SentTexts {
        self.with(label.and_then(|label| StepLabel::new(label).err()))
    }

    pub fn with_description(self, description: Option<&str>) -> SentTexts {
        self.with(description.and_then(|text| StepDescription::new(text).err()))
    }

    pub fn with_kind_label(self, label: Option<&str>) -> SentTexts {
        self.with(label.and_then(|label| KindLabel::new(label).err()))
    }

    pub fn with_kind_description(self, description: Option<&str>) -> SentTexts {
        self.with(description.and_then(|text| KindDescription::new(text).err()))
    }

    pub fn with_subtasks(self, labels: &[&str]) -> SentTexts {
        let labels = labels.iter();

        labels.fold(self, |sent, label| {
            sent.with(SubtaskLabel::new(label).err())
        })
    }

    // Each address and each label by itself, so that one too long hides nothing worse in another. An address of nothing is for the rule of addresses to refuse.
    pub fn with_links(self, links: &[Link]) -> SentTexts {
        links.iter().fold(self, |sent, link| {
            let address = Link::new(link.url().to_owned(), String::new());
            let label = Link::new(String::new(), link.label().to_owned());

            sent.with(SentTexts::link_error(address)).with(SentTexts::link_error(label))
        })
    }

    // One the store cannot keep comes before one that is only too long, whichever was sent first.
    pub fn refusal(&self) -> Option<RefusalCode> {
        let is_malformed = |error: &TextError| match error {
            TextError::Nul | TextError::Blank => true,
            TextError::TooLong { .. } => false,
        };
        if self.0.iter().any(is_malformed) {
            return Some(RefusalCode::InvalidInput);
        }

        (!self.0.is_empty()).then_some(RefusalCode::OverLimit)
    }

    fn with(mut self, error: Option<TextError>) -> SentTexts {
        self.0.extend(error);
        self
    }

    fn link_error(part: Link) -> Option<TextError> {
        match Links::new(vec![part]).err()? {
            LinksError::Url { error, .. } | LinksError::Label { error, .. } => Some(error),
            LinksError::TooMany { .. }
            | LinksError::NotShown { .. }
            | LinksError::Repeated { .. } => None,
        }
    }
}
