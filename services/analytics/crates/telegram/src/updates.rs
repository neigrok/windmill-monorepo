use serde::Deserialize;
use serde_json::Value;

use crate::{AlertId, ChatId, MessageId, UserId};

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct Offset(pub i64);

// The next offset follows the batch even below the stored one: after a quiet week Telegram restarts its ids at random.
impl Offset {
    pub(crate) fn after(self, batch: &[Update]) -> Self {
        batch
            .iter()
            .map(|update| update.update_id.saturating_add(1))
            .max()
            .map_or(self, Self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Updates {
    pub acknowledgements: Vec<Acknowledgement>,
    pub ignored: Vec<Ignored>,
    pub next: Offset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Acknowledgement {
    pub alert: AlertId,
    pub message: MessageId,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Ignored {
    NotCallback,
    OtherChat,
    OtherUser,
    BadData,
}

impl Ignored {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotCallback => "not_callback",
            Self::OtherChat => "other_chat",
            Self::OtherUser => "other_user",
            Self::BadData => "bad_data",
        }
    }
}

// A callback is parsed on its own, so a malformed one is ignored as bad data instead of failing the batch.
#[derive(Deserialize)]
pub(crate) struct Update {
    update_id: i64,
    callback_query: Option<Value>,
}

pub(crate) struct Callback {
    pub(crate) query: String,
    pub(crate) acknowledgement: Acknowledgement,
}

#[derive(Deserialize)]
struct CallbackQuery {
    id: String,
    from: Sender,
    message: Option<CallbackMessage>,
    data: Option<String>,
}

#[derive(Deserialize)]
struct Sender {
    id: i64,
}

#[derive(Deserialize)]
struct CallbackMessage {
    message_id: i64,
    chat: Chat,
}

#[derive(Deserialize)]
struct Chat {
    id: i64,
}

impl Update {
    pub(crate) fn judge(self, chat: ChatId, owner: UserId) -> Result<Callback, Ignored> {
        let value = self.callback_query.ok_or(Ignored::NotCallback)?;
        let query: CallbackQuery = serde_json::from_value(value).map_err(|_| Ignored::BadData)?;
        let message = query
            .message
            .filter(|message| message.chat.id == chat.0)
            .ok_or(Ignored::OtherChat)?;
        if query.from.id != owner.0 {
            return Err(Ignored::OtherUser);
        }
        let alert = query
            .data
            .filter(|data| !data.is_empty() && data.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|data| data.parse().ok())
            .ok_or(Ignored::BadData)?;
        Ok(Callback {
            query: query.id,
            acknowledgement: Acknowledgement {
                alert: AlertId(alert),
                message: MessageId(message.message_id),
            },
        })
    }
}
