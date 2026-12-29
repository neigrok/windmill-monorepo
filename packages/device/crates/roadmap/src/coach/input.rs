use product_roadmap::records::Link;
use sync_core::json::Json;

use crate::coach::refusal::{CoachRefusal, RefusalCode};

// What a call sends, read by name. A value of another shape is no call of the ability's.
#[derive(Clone, Copy)]
pub struct CallInput<'c>(&'c Json);

impl<'c> CallInput<'c> {
    pub fn new(input: &'c Json) -> CallInput<'c> {
        CallInput(input)
    }

    pub fn text(self, name: &str) -> Result<&'c str, CoachRefusal> {
        self.optional_text(name)?.ok_or(CallInput::malformed())
    }

    pub fn optional_text(self, name: &str) -> Result<Option<&'c str>, CoachRefusal> {
        let Some(value) = self.0.get(name) else {
            return Ok(None);
        };

        value.as_str().map(Some).ok_or(CallInput::malformed())
    }

    pub fn optional_texts(self, name: &str) -> Result<Option<Vec<&'c str>>, CoachRefusal> {
        let Some(value) = self.0.get(name) else {
            return Ok(None);
        };

        let texts = value.as_array().ok_or(CallInput::malformed())?.iter().map(Json::as_str);
        texts.collect::<Option<Vec<&str>>>().map(Some).ok_or(CallInput::malformed())
    }

    // Each id once, where it was named first.
    pub fn optional_ids(self, name: &str) -> Result<Option<Vec<&'c str>>, CoachRefusal> {
        let Some(ids) = self.optional_texts(name)? else {
            return Ok(None);
        };

        let mut named = Vec::new();
        for id in ids {
            if !named.contains(&id) {
                named.push(id);
            }
        }
        Ok(Some(named))
    }

    // The links as they were sent, one that says no label with an empty one.
    pub fn optional_links(self, name: &str) -> Result<Option<Vec<Link>>, CoachRefusal> {
        let Some(value) = self.0.get(name) else {
            return Ok(None);
        };

        let links = value.as_array().ok_or(CallInput::malformed())?.iter().map(|link| {
            let link = CallInput(link);
            let label = link.optional_text("label")?.unwrap_or_default();
            Ok(Link::new(link.text("url")?.to_owned(), label.to_owned()))
        });
        links.collect::<Result<Vec<Link>, CoachRefusal>>().map(Some)
    }

    // Each of a list of things by its fields.
    pub fn items(self, name: &str) -> Result<Vec<CallInput<'c>>, CoachRefusal> {
        let items = self.0.get(name).and_then(Json::as_array).ok_or(CallInput::malformed())?;

        Ok(items.iter().map(CallInput).collect())
    }

    pub fn malformed() -> CoachRefusal {
        CoachRefusal::new(RefusalCode::InvalidInput)
    }
}
