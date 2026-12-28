use std::collections::BTreeSet;

use device_kit::picture_row::PictureRow;
use product_roadmap::coach::CoachMessage;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::records::chat_drafts::ChatDrafts;

// A picture on a message. Its bytes stay on the phone that sent it, in a row of its own.
#[derive(Clone, PartialEq, Eq)]
pub struct CoachPicture {
    id: String,
    media_type: String,
    is_local_only: bool,
}

impl CoachPicture {
    pub fn new(id: String, media_type: String, is_local_only: bool) -> CoachPicture {
        CoachPicture {
            id,
            media_type,
            is_local_only,
        }
    }

    // Those a message names, without any this build cannot read.
    pub fn listed(message: &CoachMessage) -> Vec<CoachPicture> {
        let pictures = message.pictures();
        let pictures = pictures.and_then(|listed| Json::parse(listed.as_str().as_bytes()).ok());
        let pictures = pictures.as_ref().and_then(Json::as_array).unwrap_or_default().iter();

        let read = pictures.filter_map(|picture| {
            let text = |member: &str| picture.get(member).and_then(Json::as_str).map(str::to_owned);
            let is_local_only = picture.get("localOnly").and_then(Json::as_bool);
            Some(CoachPicture::new(
                text("id")?,
                text("mediaType")?,
                is_local_only.unwrap_or(false),
            ))
        });
        read.collect()
    }

    // The rows this phone keeps of the pictures these messages brought.
    pub fn kept_rows(messages: &[&CoachMessage]) -> Vec<String> {
        let pictures = messages.iter().flat_map(|message| CoachPicture::listed(message));

        let kept = pictures.filter(|picture| picture.is_local_only);
        kept.map(|picture| PictureRow::key(&picture.id)).collect()
    }

    // Every picture that these messages or these drafts still name.
    pub fn every_named(
        messages: &[CoachMessage],
        drafts: &[(String, ChatDrafts)],
    ) -> BTreeSet<String> {
        let sent = messages.iter().flat_map(CoachPicture::listed).map(|picture| picture.id);
        let drafted = drafts.iter().flat_map(|(_, drafts)| drafts.pictures());

        sent.chain(drafted).collect()
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn is_local_only(&self) -> bool {
        self.is_local_only
    }

    pub fn json(&self) -> Json {
        let picture = ObjectBuilder::new().str("id", &self.id).str("mediaType", &self.media_type);

        match self.is_local_only {
            true => picture.bool("localOnly", true).object(),
            false => picture.object(),
        }
    }
}
