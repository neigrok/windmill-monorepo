use sync_core::json::{Json, ObjectBuilder};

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
        let row = ObjectBuilder::new().str("text", &self.text);

        match &self.picture {
            Some(picture) => row.str("picture", picture).object(),
            None => row.object(),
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
}
