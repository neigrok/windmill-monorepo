use std::fmt::Display;

use serde_json::{Value, json};

use crate::{AlertId, ChatId};

// Text enters only through the methods below, each escaping it, so no caller can put raw HTML on the wire.
#[derive(Clone, Default)]
pub struct Message {
    html: String,
    visible: bool,
    acknowledge: Option<AlertId>,
}

impl Message {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(self, value: impl Display) -> Self {
        self.push("", value, "")
    }

    pub fn bold(self, value: impl Display) -> Self {
        self.push("<b>", value, "</b>")
    }

    pub fn italic(self, value: impl Display) -> Self {
        self.push("<i>", value, "</i>")
    }

    pub fn code(self, value: impl Display) -> Self {
        self.push("<code>", value, "</code>")
    }

    pub fn line(mut self) -> Self {
        self.html.push('\n');
        self
    }

    pub fn acknowledge(mut self, alert: AlertId) -> Self {
        self.acknowledge = Some(alert);
        self
    }

    pub(crate) fn body(&self, chat: ChatId) -> Option<Value> {
        if !self.visible {
            return None;
        }
        let mut body = json!({"chat_id": chat.0, "text": self.html, "parse_mode": "HTML"});
        if let Some(alert) = self.acknowledge {
            body["reply_markup"] = json!({
                "inline_keyboard": [[{"text": "Acknowledge", "callback_data": alert.0.to_string()}]]
            });
        }
        Some(body)
    }

    fn push(mut self, open: &str, value: impl Display, close: &str) -> Self {
        let text = value.to_string();
        self.visible |= text.chars().any(|character| !character.is_whitespace());
        self.html.push_str(open);
        for character in text.chars() {
            match character {
                '&' => self.html.push_str("&amp;"),
                '<' => self.html.push_str("&lt;"),
                '>' => self.html.push_str("&gt;"),
                '"' => self.html.push_str("&quot;"),
                other => self.html.push(other),
            }
        }
        self.html.push_str(close);
        self
    }
}
