use sync_core::json::{Json, ObjectBuilder};

use crate::picture::PictureBytes;

// What a person typed to a Coach in one chat and has not sent, with the picture beside it. It holds their words, so it is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatDraft {
    text: String,
    picture: Option<String>,
}

impl ChatDraft {
    pub fn new(text: String, picture: Option<String>) -> ChatDraft {
        ChatDraft { text, picture }
    }

    // None of a row that holds no text.
    pub fn from_row(row: &Json) -> Option<ChatDraft> {
        let text = row.get("text").and_then(Json::as_str)?;
        let picture = row.get("picture").and_then(Json::as_str);

        Some(ChatDraft::new(text.to_owned(), picture.map(str::to_owned)))
    }

    pub fn row(&self) -> Json {
        self.fields().object()
    }

    fn fields(&self) -> ObjectBuilder {
        let fields = ObjectBuilder::new().str("text", &self.text);

        match &self.picture {
            Some(picture) => fields.str("picture", picture),
            None => fields,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn picture(&self) -> Option<&str> {
        self.picture.as_deref()
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.picture.is_none()
    }

    // With what was typed after it. A chat holds one picture, and that is the first.
    pub fn followed_by(self, later: ChatDraft) -> ChatDraft {
        let text = match (self.text.trim().is_empty(), later.text.trim().is_empty()) {
            (true, _) => later.text,
            (false, true) => self.text,
            (false, false) => format!("{} {}", self.text, later.text),
        };

        ChatDraft {
            text,
            picture: self.picture.or(later.picture),
        }
    }
}

// What is typed in a chat and not sent, with the picture beside it as the person chose it.
#[derive(Clone, PartialEq, Eq)]
pub struct TypedQuestion {
    draft: ChatDraft,
    // None of a draft that names a picture where this phone has it no more.
    picture: Option<PictureBytes>,
}

impl TypedQuestion {
    pub fn new(draft: ChatDraft, picture: Option<PictureBytes>) -> TypedQuestion {
        TypedQuestion { draft, picture }
    }

    pub fn draft(&self) -> &ChatDraft {
        &self.draft
    }

    pub fn picture(&self) -> Option<&PictureBytes> {
        self.picture.as_ref()
    }
}

// The field a person types to a Coach in, as a chat of the product's keeps it.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatField<C> {
    chat: C,
    // None where nothing is typed.
    typed: Option<TypedQuestion>,
    // Whether something waits to stand there and may.
    is_due: bool,
}

impl<C> ChatField<C> {
    pub fn new(chat: C, typed: Option<TypedQuestion>, is_due: bool) -> ChatField<C> {
        ChatField {
            chat,
            typed,
            is_due,
        }
    }

    pub fn chat(&self) -> &C {
        &self.chat
    }

    pub fn typed(&self) -> Option<&TypedQuestion> {
        self.typed.as_ref()
    }

    pub fn is_due(&self) -> bool {
        self.is_due
    }
}

// What a phone keeps of one chat: what stands in its field, and what waits for the field to be free. That came from the phone's other seat, as somebody signed in: two texts are never made one, and a picture stays with its own.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ChatRow {
    typed: Option<ChatDraft>,
    waiting: Vec<ChatDraft>,
}

impl ChatRow {
    const WAITING: &'static str = "waiting";

    // What of a row can be read, which is nothing of one that holds no text.
    pub fn from_row(row: &Json) -> ChatRow {
        let waiting = row.get(ChatRow::WAITING).and_then(Json::as_array).unwrap_or_default();
        let written = |draft: &ChatDraft| !draft.is_empty();

        ChatRow {
            typed: ChatDraft::from_row(row).filter(written),
            waiting: waiting.iter().filter_map(ChatDraft::from_row).filter(written).collect(),
        }
    }

    // What stands in the field.
    pub fn typed(&self) -> Option<&ChatDraft> {
        self.typed.as_ref()
    }

    // All of it, what stands in the field first.
    pub fn drafts(&self) -> impl Iterator<Item = &ChatDraft> {
        self.typed.iter().chain(&self.waiting)
    }

    pub fn pictures(&self) -> impl Iterator<Item = &str> {
        self.drafts().filter_map(ChatDraft::picture)
    }

    pub fn is_empty(&self) -> bool {
        self.typed.is_none() && self.waiting.is_empty()
    }

    // Whether the field is free and something waits for it. It comes as the field is opened, and never into one that is open, where the next letter would take its place.
    pub fn is_due(&self) -> bool {
        self.typed.is_none() && !self.waiting.is_empty()
    }

    // With this in the field, or with nothing there. What waits goes on waiting.
    pub fn with_typed(self, typed: Option<&ChatDraft>) -> ChatRow {
        ChatRow {
            typed: typed.filter(|draft| !draft.is_empty()).cloned(),
            ..self
        }
    }

    // With the first that waits in the field, where that is free.
    pub fn brought_forward(mut self) -> ChatRow {
        if self.is_due() {
            self.typed = Some(self.waiting.remove(0));
        }
        self
    }

    // What came waits behind what stood here, but for what is here already. Where nothing did it stands as it stood.
    pub fn joined(mut self, came: ChatRow) -> ChatRow {
        if self.is_empty() {
            return came;
        }

        for draft in came.typed.into_iter().chain(came.waiting) {
            if !self.drafts().any(|held| *held == draft) {
                self.waiting.push(draft);
            }
        }
        self
    }

    // With what was typed in a chat that is no more. It goes on after what stands in this field, but where each holds a picture it waits with its own.
    pub fn taking_over(self, left: ChatRow) -> ChatRow {
        let (typed, held_back) = match (self.typed, left.typed) {
            (Some(typed), Some(left)) if typed.picture.is_some() && left.picture.is_some() => {
                (Some(typed), Some(left))
            }
            (Some(typed), Some(left)) => (Some(typed.followed_by(left)), None),
            (typed, left) => (typed.or(left), None),
        };

        ChatRow {
            typed,
            waiting: self.waiting.into_iter().chain(held_back).chain(left.waiting).collect(),
        }
    }

    // The members of its row. None where nothing is kept.
    pub fn fields(&self) -> Option<ObjectBuilder> {
        if self.is_empty() {
            return None;
        }

        let fields = match &self.typed {
            Some(typed) => typed.fields(),
            None => ObjectBuilder::new().str("text", ""),
        };
        if self.waiting.is_empty() {
            return Some(fields);
        }

        let waiting: Vec<Json> = self.waiting.iter().map(ChatDraft::row).collect();
        Some(fields.json(ChatRow::WAITING, Json::Array(waiting.into())))
    }
}

// A picture on a message. Its bytes stay on the phone that sent it, in a row of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentPicture {
    id: String,
    media_type: String,
    is_local_only: bool,
}

impl SentPicture {
    pub fn new(id: String, media_type: String, is_local_only: bool) -> SentPicture {
        SentPicture {
            id,
            media_type,
            is_local_only,
        }
    }

    // Those a message names, without any this build cannot read.
    pub fn listed(pictures: &Json) -> Vec<SentPicture> {
        let pictures = pictures.as_array().unwrap_or_default().iter();

        let read = pictures.filter_map(|picture| {
            let text = |member: &str| picture.get(member).and_then(Json::as_str).map(str::to_owned);
            let is_local_only = picture.get("localOnly").and_then(Json::as_bool);
            Some(SentPicture::new(
                text("id")?,
                text("mediaType")?,
                is_local_only.unwrap_or(false),
            ))
        });
        read.collect()
    }

    pub fn json(&self) -> Json {
        let picture = ObjectBuilder::new().str("id", &self.id).str("mediaType", &self.media_type);

        match self.is_local_only {
            true => picture.bool("localOnly", true).object(),
            false => picture.object(),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn media_type(&self) -> &str {
        &self.media_type
    }

    pub fn is_local_only(&self) -> bool {
        self.is_local_only
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_that_comes_back_stands_before_what_was_typed_since() {
        let draft = |text: &str, picture: Option<&str>| {
            ChatDraft::new(text.to_owned(), picture.map(str::to_owned))
        };
        let joined = |asked: ChatDraft, typed: ChatDraft| {
            let joined = asked.followed_by(typed);
            (
                joined.text().to_owned(),
                joined.picture().map(str::to_owned),
            )
        };

        assert_eq!(
            joined(draft("Big task?", None), draft("Small task", Some("two"))),
            ("Big task? Small task".to_owned(), Some("two".to_owned()))
        );
        assert_eq!(
            joined(draft("Big task?", Some("one")), draft(" ", Some("two"))),
            ("Big task?".to_owned(), Some("one".to_owned()))
        );
        assert_eq!(
            joined(draft("", Some("one")), draft("Small task", None)),
            ("Small task".to_owned(), Some("one".to_owned()))
        );
    }

    #[test]
    fn what_was_typed_on_the_other_seat_waits_whole_until_the_field_is_opened_free() {
        let draft = |text: &str, picture: Option<&str>| {
            ChatDraft::new(text.to_owned(), picture.map(str::to_owned))
        };
        let row = |text: &str| ChatRow::from_row(&Json::parse(text.as_bytes()).unwrap());
        let shown = |row: &ChatRow| {
            let drafts = row.drafts();
            let drafts = drafts
                .map(|draft| format!("{} {}", draft.text(), draft.picture().unwrap_or_default()));
            drafts.collect::<Vec<String>>()
        };

        let stood = row(r#"{"text":"Big task?","picture":"photo-one"}"#);
        let came = row(
            r#"{"text":"Small task?","picture":"photo-two","waiting":[{"text":"Last task?"}]}"#,
        );
        let met = stood.joined(came.clone()).joined(came);
        assert_eq!(
            shown(&met),
            [
                "Big task? photo-one",
                "Small task? photo-two",
                "Last task? "
            ]
        );
        assert!(met.typed() == Some(&draft("Big task?", Some("photo-one"))));
        assert!(!met.is_due());

        // The next letter in the field takes nothing of what waits.
        let sent = met.with_typed(None);
        assert!(sent.is_due());
        let typed_on = sent.clone().with_typed(Some(&draft("New task?", None)));
        assert_eq!(
            shown(&typed_on),
            ["New task? ", "Small task? photo-two", "Last task? "]
        );
        assert!(ChatRow::from_row(&typed_on.fields().unwrap().object()) == typed_on);

        let kept = ChatRow::from_row(&sent.fields().unwrap().object());
        let opened = kept.brought_forward();
        assert!(opened.typed() == Some(&draft("Small task?", Some("photo-two"))));
        let opened = opened.with_typed(None).brought_forward().with_typed(None);
        assert!(opened.is_empty() && opened.fields().is_none());
    }

    #[test]
    fn a_draft_and_a_picture_are_read_back_from_what_is_kept_of_them() {
        let drafts = [
            ChatDraft::new("Big task?".to_owned(), Some("picture-1".to_owned())),
            ChatDraft::new("Small task".to_owned(), None),
        ];
        for draft in drafts {
            assert!(ChatDraft::from_row(&draft.row()) == Some(draft));
        }

        let pictures = [true, false].map(|is_local_only| {
            SentPicture::new(
                "picture-1".to_owned(),
                "image/png".to_owned(),
                is_local_only,
            )
        });
        let nameless = ObjectBuilder::new().str("id", "picture-2").object();
        let kept = [pictures[0].json(), nameless, pictures[1].json()];
        assert_eq!(SentPicture::listed(&Json::Array(kept.into())), pictures);
    }

    #[test]
    fn a_field_goes_on_with_the_words_of_another_and_holds_one_picture() {
        let row = |text: &str| ChatRow::from_row(&Json::parse(text.as_bytes()).unwrap());
        let taken = |stood: &str, left: &str| {
            let fields = row(stood).taking_over(row(left)).fields().unwrap();
            fields.object()
        };
        let parsed = |text: &str| Json::parse(text.as_bytes()).unwrap();

        let words = r#"{"text":"Big task?","waiting":[{"text":"Last task?"}]}"#;
        let pictured =
            r#"{"text":"Small task?","picture":"photo-two","waiting":[{"text":"Next task?"}]}"#;
        let expected = r#"{"text":"Big task? Small task?","picture":"photo-two","waiting":[{"text":"Last task?"},{"text":"Next task?"}]}"#;
        assert!(taken(words, pictured) == parsed(expected));
        assert!(taken("{}", pictured) == parsed(pictured));

        let stood = r#"{"text":"Big task?","picture":"photo-one"}"#;
        let expected = r#"{"text":"Big task?","picture":"photo-one","waiting":[{"text":"Small task?","picture":"photo-two"},{"text":"Next task?"}]}"#;
        assert!(taken(stood, pictured) == parsed(expected));
    }
}
