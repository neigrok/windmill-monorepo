use product_roadmap::plans::fork::Forked;
use serde::Serialize;

// The root's copy, under `data` as the web and the iPhone read it.
#[derive(Serialize)]
pub struct ForkOut {
    data: ForkedOut,
}

#[derive(Serialize)]
pub struct ForkedOut {
    id: String,
}

impl From<Forked> for ForkOut {
    fn from(forked: Forked) -> Self {
        Self {
            data: ForkedOut {
                id: forked.tree().text(),
            },
        }
    }
}
