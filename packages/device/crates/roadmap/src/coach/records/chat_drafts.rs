use device_coach::asked::{ChatDraft, ChatRow};
use product_roadmap::ids::{StepId, TreeId};
use sync_core::json::Json;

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

    // What is kept of one of the chats.
    pub fn chat(&self, step: Option<&StepId>) -> ChatRow {
        self.chat_about(step.map(StepId::as_str))
    }

    // What stands in the field of one.
    pub fn draft(&self, step: Option<&StepId>) -> Option<ChatDraft> {
        self.chat(step).typed().cloned()
    }

    // The steps that something was typed about.
    pub fn steps(&self) -> Vec<StepId> {
        let typed = self.rows.iter().filter(|row| !ChatRow::from_row(row).is_empty());

        typed.filter_map(ChatDrafts::step).filter_map(|step| StepId::new(step).ok()).collect()
    }

    // The pictures they hold, by their ids.
    pub fn pictures(&self) -> Vec<String> {
        let chats = self.rows.iter().map(ChatRow::from_row);

        chats.flat_map(|chat| chat.pictures().map(str::to_owned).collect::<Vec<_>>()).collect()
    }

    // How many there are, those that wait among them.
    pub fn texts(&self) -> usize {
        self.rows.iter().map(|row| ChatRow::from_row(row).drafts().count()).sum()
    }

    // With this in the field of its chat, or with nothing there.
    pub fn with_draft(self, step: Option<&StepId>, draft: Option<&ChatDraft>) -> ChatDrafts {
        let chat = self.chat(step).with_typed(draft);

        self.with_chat(step.map(StepId::as_str), &chat)
    }

    // With what waits for the field of a chat in it, where that is free.
    pub fn brought_forward(self, step: Option<&StepId>) -> ChatDrafts {
        let chat = self.chat(step).brought_forward();

        self.with_chat(step.map(StepId::as_str), &chat)
    }

    // With what was typed about each of these steps in the chat about their roadmap.
    pub fn handed_on(self, steps: &[StepId]) -> ChatDrafts {
        steps.iter().fold(self, |drafts, step| {
            let left = drafts.chat(Some(step));
            let taking = drafts.chat(None).taking_over(left);

            let drafts = drafts.with_chat(Some(step.as_str()), &ChatRow::default());
            drafts.with_chat(None, &taking)
        })
    }

    // With the drafts that came to this row, each behind that of its own chat.
    pub fn joined(self, came: ChatDrafts) -> ChatDrafts {
        came.rows.into_iter().fold(self, |mut drafts, row| {
            let chat = ChatRow::from_row(&row);
            if chat.is_empty() {
                if !drafts.rows.contains(&row) {
                    drafts.rows.push(row);
                }
                return drafts;
            }

            let step = ChatDrafts::step(&row);
            let met = drafts.chat_about(step).joined(chat);
            drafts.with_chat(step, &met)
        })
    }

    // None where nothing is kept.
    pub fn row(&self) -> Option<Json> {
        (!self.rows.is_empty()).then(|| Json::Array(self.rows.clone().into()))
    }

    fn chat_about(&self, step: Option<&str>) -> ChatRow {
        let chats = self.rows.iter().filter(|row| ChatDrafts::step(row) == step);

        chats.map(ChatRow::from_row).find(|chat| !chat.is_empty()).unwrap_or_default()
    }

    fn with_chat(mut self, step: Option<&str>, chat: &ChatRow) -> ChatDrafts {
        self.rows.retain(|row| ChatDrafts::step(row) != step || ChatRow::from_row(row).is_empty());

        if let Some(row) = chat.fields() {
            let row = match step {
                Some(step) => row.str("step", step),
                None => row,
            };
            self.rows.push(row.object());
        }
        self
    }

    fn step(row: &Json) -> Option<&str> {
        row.get("step").and_then(Json::as_str)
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
    fn drafts_that_meet_wait_each_in_its_own_chat() {
        let drafts = |row: &str| ChatDrafts::new(&Json::parse(row.as_bytes()).unwrap());
        let stood = drafts(r#"[{"text":"Big task?"},{"step":"next","words":7}]"#);
        let came = drafts(
            r#"[{"text":"Small task?","picture":"photo-02"},{"step":"first","text":"Last task?"},{"step":"next","words":8}]"#,
        );

        let met = stood.joined(came);
        let expected = r#"[{"step":"next","words":7},{"text":"Big task?","waiting":[{"text":"Small task?","picture":"photo-02"}]},{"step":"first","text":"Last task?"},{"step":"next","words":8}]"#;
        assert!(met.row() == Some(Json::parse(expected.as_bytes()).unwrap()));
        assert_eq!(met.pictures(), ["photo-02"]);

        let opened = met.with_draft(None, None).brought_forward(None);
        assert!(opened.draft(None) == Some(draft("Small task?", Some("photo-02"))));
    }

    #[test]
    fn what_was_typed_about_steps_goes_on_in_the_chat_about_their_roadmap() {
        let row = r#"[{"step":"next","words":7},{"step":"first","text":"Small task?"},{"text":"Big task?"},{"step":"last","text":"Last task?"},{"step":"kept","text":"Kept task?"}]"#;
        let drafts = ChatDrafts::new(&Json::parse(row.as_bytes()).unwrap());
        let steps = drafts.steps();
        let ids: Vec<&str> = steps.iter().map(StepId::as_str).collect();
        assert_eq!(ids, ["first", "last", "kept"]);

        let handed = drafts.handed_on(&steps[..2]);
        let expected = r#"[{"step":"next","words":7},{"step":"kept","text":"Kept task?"},{"text":"Big task? Small task? Last task?"}]"#;
        assert!(handed.row() == Some(Json::parse(expected.as_bytes()).unwrap()));
    }
}
