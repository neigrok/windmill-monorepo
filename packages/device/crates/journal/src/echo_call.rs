use device_kit::service_call::{CallMethod, ServiceCall};
use product_journal::day::Day;

// One call to the service that finds echoes. Whose credential it goes with is not in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoCall {
    // The echoes on every page up to a day.
    ReadAll { through: Day },
    // Those on one page.
    ReadPage(Day),
    // A person followed an echo from the page it stands on to the day it comes from.
    Open { page: Day, earlier: Day },
    MarkUseful { page: Day, earlier: Day },
    // Every echo on a page goes, and none of them comes back.
    Dismiss { page: Day },
}

impl EchoCall {
    pub fn is_reading(self) -> bool {
        match self {
            EchoCall::ReadAll { .. } | EchoCall::ReadPage(_) => true,
            EchoCall::Open { .. } | EchoCall::MarkUseful { .. } | EchoCall::Dismiss { .. } => false,
        }
    }

    pub fn request(self) -> ServiceCall {
        let of_page = |page: Day| format!("/journal/v1/echoes/{}", page.text());
        let read = |path: &str| ServiceCall::new(CallMethod::Get, path);
        let mark = |path: &str| ServiceCall::new(CallMethod::Post, path);

        match self {
            EchoCall::ReadAll { through } => {
                read(&format!("/journal/v1/echoes?to={}", through.text()))
            }
            EchoCall::ReadPage(page) => {
                let day = page.text();
                read(&format!("/journal/v1/echoes?from={day}&to={day}"))
            }
            EchoCall::Open { page, earlier } => {
                mark(&format!("{}/{}/opened", of_page(page), earlier.text()))
            }
            EchoCall::MarkUseful { page, earlier } => {
                mark(&format!("{}/{}/useful", of_page(page), earlier.text()))
            }
            EchoCall::Dismiss { page } => mark(&format!("{}/dismiss", of_page(page))),
        }
    }

    // The status of an answer that did what was asked.
    pub fn done_status(self) -> u16 {
        if self.is_reading() { 200 } else { 204 }
    }
}
