mod client;
mod message;
mod render;
mod updates;

pub use analytics_domain::AlertId;
pub use client::{BotToken, Edit, Failure, SetupFailure, Sound, Telegram};
pub use message::Message;
pub use updates::{Acknowledgement, Ignored, Offset, Updates};

// The chat and the owner are deployment secrets (§8), so neither can be printed.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct ChatId(pub i64);

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct UserId(pub i64);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MessageId(pub i64);
