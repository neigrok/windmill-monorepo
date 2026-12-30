use std::collections::BTreeSet;

use device_coach::asked::SentPicture;
use device_coach::picture::PictureRow;
use product_roadmap::coach::CoachMessage;
use sync_core::json::Json;

// The pictures that some messages name, without any this build cannot read.
pub struct MessagePictures(Vec<SentPicture>);

impl MessagePictures {
    pub fn new(messages: &[&CoachMessage]) -> MessagePictures {
        let listed = messages.iter().filter_map(|message| message.pictures());
        let listed = listed.filter_map(|listed| Json::parse(listed.as_str().as_bytes()).ok());

        MessagePictures(listed.flat_map(|listed| SentPicture::listed(&listed)).collect())
    }

    pub fn listed(&self) -> &[SentPicture] {
        &self.0
    }

    pub fn ids(&self) -> BTreeSet<String> {
        self.0.iter().map(|picture| picture.id().to_owned()).collect()
    }

    // The rows this phone keeps of them.
    pub fn kept_rows(&self) -> Vec<String> {
        let kept = self.0.iter().filter(|picture| picture.is_local_only());

        kept.map(|picture| PictureRow::key(picture.id())).collect()
    }
}
