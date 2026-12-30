use domain::errors::AskError;
use domain::values::PageAsk;
use url::form_urlencoded;

// A whole list's query: how many entries to skip and how many to answer; the last of a name repeated counts.
pub struct PageIn {
    offset: Option<String>,
    limit: Option<String>,
}

impl PageIn {
    pub fn new(query: Option<&str>) -> PageIn {
        let mut asked = PageIn {
            offset: None,
            limit: None,
        };
        for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            match name.as_ref() {
                "offset" => asked.offset = Some(value.into_owned()),
                "limit" => asked.limit = Some(value.into_owned()),
                _ => {}
            }
        }

        asked
    }

    // `entries` names what the list holds, as a refused offset tells it.
    pub fn asked(&self, entries: &'static str) -> Result<PageAsk, AskError> {
        PageAsk::new(self.offset.as_deref(), self.limit.as_deref(), entries)
    }
}
