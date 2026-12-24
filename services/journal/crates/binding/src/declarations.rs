use sync_server::ports::product::ProductType;

// The registry's types, as journal names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum JournalType {
    Page,
    Invitations,
}

impl ProductType for JournalType {
    const ALL: &'static [JournalType] = &[JournalType::Page, JournalType::Invitations];

    fn name(self) -> &'static str {
        match self {
            JournalType::Page => "page",
            JournalType::Invitations => "journalState",
        }
    }

    fn fields(self) -> &'static [&'static str] {
        match self {
            JournalType::Page => &["body", "mood", "energy", "source"],
            JournalType::Invitations => &["placeholder", "privacyLine", "firstPage", "scales"],
        }
    }
}
