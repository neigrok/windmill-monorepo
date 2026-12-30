use device_kit::service_call::{CallMethod, ServiceCall};
use product_roadmap::ids::TreeId;
use sync_core::json::ObjectBuilder;

// What a person tells us of somebody else's roadmap that they report. It goes without saying who they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadmapReport {
    tree: TreeId,
    words: String,
}

impl RoadmapReport {
    // As a field counts letters, in units of two bytes. Our service takes 2,000 bytes, and none of these is longer than three.
    pub const MOST_LETTERS: u32 = 600;

    // None where more was written than a report holds.
    pub fn new(tree: TreeId, words: &str) -> Option<RoadmapReport> {
        let words = words.trim();

        (words.encode_utf16().count() <= RoadmapReport::MOST_LETTERS as usize).then(|| {
            RoadmapReport {
                tree,
                words: words.to_owned(),
            }
        })
    }

    pub fn request(&self) -> ServiceCall {
        let words = match self.words.as_str() {
            "" => String::new(),
            words => format!("What is wrong:\n{words}\n\n"),
        };
        let message = format!("{words}Roadmap:\n{}", self.tree.text());
        let sent = ObjectBuilder::new().str("context", "roadmap-report").str("message", &message);

        ServiceCall::new(CallMethod::Post, "/v1/feedback").with_body(&sent.object())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn a_report_ends_with_the_roadmap_and_the_longest_one_has_room_at_the_service() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let body = |words: &str| {
            let call = RoadmapReport::new(tree, words)?.request();
            assert_eq!(
                (call.method(), call.path()),
                (CallMethod::Post, "/v1/feedback")
            );
            call.body().map(str::to_owned)
        };

        assert_eq!(
            body(" It copies mine.\n").as_deref(),
            Some(
                r#"{"context":"roadmap-report","message":"What is wrong:\nIt copies mine.\n\nRoadmap:\nt_0000000000000001"}"#
            )
        );
        assert_eq!(
            body(" ").as_deref(),
            Some(r#"{"context":"roadmap-report","message":"Roadmap:\nt_0000000000000001"}"#)
        );

        let longest = body(&"খ".repeat(600)).unwrap();
        let sent: Value = serde_json::from_str(&longest).unwrap();
        assert!(sent["message"].as_str().unwrap().len() <= 2_000);
        assert_eq!(body(&"খ".repeat(601)), None);
        assert_eq!(body(&"🌱".repeat(301)), None);
    }
}
