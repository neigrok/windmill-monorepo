use std::fmt::Display;

use serde_json::{Value, json};

use crate::{AlertId, ChatId};

// Text enters only through the methods below, each escaping it, so no caller can put raw HTML on the wire. `length` is
// what Telegram measures against its limit: the text once its entities are parsed, in UTF-16 code units.
#[derive(Clone, Default)]
pub struct Message {
    html: String,
    visible: bool,
    length: usize,
    acknowledge: Option<AlertId>,
}

impl Message {
    // Telegram refuses a message whose text, once its entities are parsed, is longer than this.
    pub const LIMIT: usize = 4_096;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn length(&self) -> usize {
        self.length
    }

    // This message, a blank line, then `next`'s text; the button stays this message's.
    pub fn then(self, next: Message) -> Self {
        let mut joined = self.line().line();
        joined.html.push_str(&next.html);
        joined.visible |= next.visible;
        joined.length += next.length;
        joined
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
        self.length += 1;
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
        self.length += text.encode_utf16().count();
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
