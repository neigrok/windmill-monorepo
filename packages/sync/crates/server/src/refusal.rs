use sync_core::codes::RefusalCode;
use sync_core::json::Json;

// An intent's answer when a rule stops it: a code of the closed list, and its detail if any.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    code: RefusalCode,
    detail: Option<Json>,
}

impl Refusal {
    pub fn new(code: RefusalCode) -> Self {
        Self { code, detail: None }
    }

    pub fn with_detail(self, detail: Json) -> Self {
        Self {
            detail: Some(detail),
            ..self
        }
    }

    pub fn code(&self) -> &RefusalCode {
        &self.code
    }

    pub fn detail(&self) -> Option<&Json> {
        self.detail.as_ref()
    }
}
