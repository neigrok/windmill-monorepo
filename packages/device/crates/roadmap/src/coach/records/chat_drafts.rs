use product_roadmap::ids::{StepId, TreeId};
use sync_core::json::{Json, ObjectBuilder};

// Where a person asks: about a roadmap or all of them, and from a step or from none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chat {
    tree: Option<TreeId>,
    step: Option<StepId>,
}

impl Chat {
    pub fn new(tree: Option<TreeId>, step: Option<StepId>) -> Chat {
        Chat { tree, step }
    }

    pub fn tree(&self) -> Option<TreeId> {
        self.tree
    }

    pub fn step(&self) -> Option<&StepId> {
        self.step.as_ref()
    }

    // The row that keeps what was typed in it, which those about one roadmap share.
    pub fn row_key(&self) -> String {
        let about = self.tree.map_or("all".to_owned(), TreeId::text);

        format!("{}:{about}", ChatDrafts::KIND)
    }
}

// What a person typed to Coach in one chat and has not sent, with the picture beside it. It holds their words, so it is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatDraft {
    text: String,
    picture: Option<String>,
}

impl ChatDraft {
    pub fn new(text: String, picture: Option<String>) -> ChatDraft {
        ChatDraft { text, picture }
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

    // With what was typed after it in the same chat. A chat holds one picture, and that is the first.
    pub fn followed_by(self, later: Option<&ChatDraft>) -> ChatDraft {
        let Some(later) = later else {
            return self;
        };

        let text = match (self.text.trim().is_empty(), later.text.trim().is_empty()) {
            (true, _) => later.text.clone(),
            (false, true) => self.text,
            (false, false) => format!("{} {}", self.text, later.text),
        };
        ChatDraft {
            text,
            picture: self.picture.or_else(|| later.picture.clone()),
        }
    }
}

// The drafts of the chats about one roadmap and its steps, at most one of each. One this build cannot read stays in its row as it is.
#[derive(Clone, Default, PartialEq)]
pub struct ChatDrafts {
    rows: Vec<Json>,
}

impl ChatDrafts {
    // The kind of row the registry declares it under.
    pub const KIND: &'static str = "chatDrafts";

    pub fn new(row: &Json) -> ChatDrafts {
        ChatDrafts {
            rows: row.as_array().unwrap_or_default().to_vec(),
        }
    }

    pub fn draft(&self, step: Option<&StepId>) -> Option<ChatDraft> {
        let mut rows = self.rows.iter().filter(|row| ChatDrafts::is_about(row, step));

        rows.find_map(ChatDrafts::read)
    }

    // The pictures they hold, by their ids.
    pub fn pictures(&self) -> Vec<String> {
        let drafts = self.rows.iter().filter_map(ChatDrafts::read);

        drafts.filter_map(|draft| draft.picture).collect()
    }

    // With this in the place of what its chat held, or with nothing there.
    pub fn with_draft(mut self, step: Option<&StepId>, draft: Option<&ChatDraft>) -> ChatDrafts {
        self.rows.retain(|row| !ChatDrafts::is_about(row, step) || ChatDrafts::read(row).is_none());

        if let Some(draft) = draft.filter(|draft| !draft.is_empty()) {
            let row = ObjectBuilder::new().str("text", &draft.text);
            let row = match step {
                Some(step) => row.str("step", step.as_str()),
                None => row,
            };
            let row = match &draft.picture {
                Some(picture) => row.str("picture", picture),
                None => row,
            };
            self.rows.push(row.object());
        }
        self
    }

    // None where nothing is kept.
    pub fn row(&self) -> Option<Json> {
        (!self.rows.is_empty()).then(|| Json::Array(self.rows.clone().into()))
    }

    fn is_about(row: &Json, step: Option<&StepId>) -> bool {
        row.get("step").and_then(Json::as_str) == step.map(StepId::as_str)
    }

    fn read(row: &Json) -> Option<ChatDraft> {
        let text = row.get("text").and_then(Json::as_str)?;
        let picture = row.get("picture").and_then(Json::as_str);

        Some(ChatDraft::new(text.to_owned(), picture.map(str::to_owned)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(text: &str, picture: Option<&str>) -> ChatDraft {
        ChatDraft::new(text.to_owned(), picture.map(str::to_owned))
    }

    #[test]
    fn a_chat_keeps_its_own_draft_and_a_row_nobody_can_read_stays() {
        let row = r#"[{"text":"Original words"},{"step":"first","text":"Small task","picture":"photo-01"},{"step":"next","words":7}]"#;
        let drafts = ChatDrafts::new(&Json::parse(row.as_bytes()).unwrap());
        let first = StepId::new("first").unwrap();
        let next = StepId::new("next").unwrap();

        assert!(drafts.draft(None) == Some(draft("Original words", None)));
        assert!(drafts.draft(Some(&first)) == Some(draft("Small task", Some("photo-01"))));
        assert!(drafts.draft(Some(&next)).is_none());
        assert_eq!(drafts.pictures(), ["photo-01"]);

        let changed = drafts.with_draft(Some(&first), None);
        let changed = changed.with_draft(Some(&next), Some(&draft("New words", None)));
        let changed = changed.with_draft(None, Some(&draft(" ", None)));
        let expected = r#"[{"step":"next","words":7},{"step":"next","text":"New words"}]"#;
        assert!(changed.row() == Some(Json::parse(expected.as_bytes()).unwrap()));
        assert!(changed.draft(Some(&next)) == Some(draft("New words", None)));
        assert!(ChatDrafts::default().row().is_none());
    }

    #[test]
    fn words_that_come_back_stand_before_those_typed_since() {
        let asked = draft("Big task?", Some("photo-01"));
        let blank = draft(" ", None);

        assert!(asked.clone().followed_by(None) == asked);
        assert!(asked.clone().followed_by(Some(&blank)) == asked);
        let later = draft("Small task", Some("photo-02"));
        let joined = draft("Big task? Small task", Some("photo-01"));
        assert!(asked.followed_by(Some(&later)) == joined);
        assert!(blank.followed_by(Some(&later)) == later);
    }
}
