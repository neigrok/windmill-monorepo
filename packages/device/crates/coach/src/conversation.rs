use device_ai::words::{WordedJson, Words};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::product::OpenedTurn;
use crate::profile::Profile;

// All that the service is told in a turn. It lives in memory alone and ends with the process, and nothing here can write it down.
#[derive(Debug)]
pub struct Conversation {
    messages: Vec<WordedJson>,
}

impl Conversation {
    // The history, each part of the context, the pictures and the question, in that order.
    pub fn new(profile: &Profile, opened: &OpenedTurn) -> Conversation {
        let words = profile.first_content();
        let text = |text: &str| ObjectBuilder::new().str("text", text).object();
        let history = Some(opened.history().as_str()).filter(|history| !history.is_empty());
        let contexts = opened.context().iter().filter(|context| !context.as_str().is_empty());
        let pictures = opened.question().pictures().iter().map(|picture| {
            let image = ObjectBuilder::new().str("picture", picture.id().as_str()).object();
            ObjectBuilder::new().json("image", image).object()
        });

        let mut parts: Vec<Json> =
            history.map(|history| text(&words.history(history))).into_iter().collect();
        parts.extend(contexts.map(|context| text(&words.context(context.as_str()))));
        parts.extend(pictures);
        parts.push(text(&words.question(opened.question().words().as_str())));

        let first = ObjectBuilder::new()
            .str("role", "user")
            .json("parts", Json::Array(parts.into()))
            .object();
        Conversation {
            messages: vec![WordedJson::new(first)],
        }
    }

    // The model's message goes back to it as it came, with the part that only its provider reads.
    pub fn add_round(&mut self, answer: WordedJson, results: Vec<WordedJson>) {
        let results = results.into_iter().map(WordedJson::into_json).collect();
        let results =
            ObjectBuilder::new().str("role", "tool").json("results", Json::Array(results)).object();

        self.messages.push(answer);
        self.messages.push(WordedJson::new(results));
    }

    pub fn request(&self, profile: &Profile) -> Words {
        let messages = self.messages.iter().map(|message| message.json().clone()).collect();
        let request = profile.request(messages);
        Words::new(Canonical::new(&request).into_string())
    }
}
