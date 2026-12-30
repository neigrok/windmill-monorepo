use product_gym::ids::ThreadId;

// Where a person types to Coach: in a conversation, or in the one that their question will begin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chat {
    New,
    In(ThreadId),
}

impl Chat {
    // The kind of row the registry declares for what was typed and not sent.
    pub const KIND: &'static str = "chatDrafts";

    pub fn row_key(&self) -> String {
        match self {
            Chat::New => format!("{}:new", Chat::KIND),
            Chat::In(thread) => format!("{}:{}", Chat::KIND, thread.as_str()),
        }
    }

    pub fn thread(&self) -> Option<&ThreadId> {
        match self {
            Chat::New => None,
            Chat::In(thread) => Some(thread),
        }
    }
}
