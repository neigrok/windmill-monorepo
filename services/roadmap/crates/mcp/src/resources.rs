use serde_json::{Value, json};

// The documents the endpoint serves beside its tools, which cost an agent no tool slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resource {
    Quickstart,
}

impl Resource {
    pub fn all() -> [Resource; 1] {
        [Resource::Quickstart]
    }

    pub fn named(uri: &str) -> Option<Resource> {
        Resource::all().into_iter().find(|resource| resource.uri() == uri)
    }

    pub fn uri(self) -> &'static str {
        match self {
            Resource::Quickstart => "windmill://quickstart",
        }
    }

    // The resources/list entry.
    pub fn listing(self) -> Value {
        match self {
            Resource::Quickstart => json!({
                "uri": self.uri(),
                "name": "quickstart",
                "title": "Windmill quickstart",
                "description": "A tree's guide, how guides add, roadmap edge direction, progress, subtrees, \
                                diagnostics, projections, the tree a node opens and batch semantics.",
                "mimeType": "text/markdown",
            }),
        }
    }

    // The resources/read contents.
    pub fn contents(self) -> Value {
        match self {
            Resource::Quickstart => json!({
                "uri": self.uri(),
                "mimeType": "text/markdown",
                "text": include_str!("quickstart.md"),
            }),
        }
    }
}
