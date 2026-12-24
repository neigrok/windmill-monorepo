use serde_json::{Value, json};
use service_mcp::endpoint::Posted;
use service_mcp::protocol::TransportRefusal;

use crate::internal::mcp_transcript::records::{StepCaller, Transcript};
use crate::internal::mcp_transcript::world::{NoAnswer, World};

#[tokio::test]
async fn a_write_whose_answer_finds_no_room_is_made_and_its_resend_reads_the_answer_it_left() {
    let transcript =
        include_str!("../../../../../../packages/api-contract/roadmap/mcp/transcript.jsonl");
    let world = World::new(Transcript::new(transcript).fixture()).await;
    let ann = StepCaller::new("A", "roadmap:read roadmap:write");
    let founding = json!({
        "name": "roadmap_create_tree",
        "arguments": {"title": "Big roadmap", "requestId": "big-roadmap-1"},
    });
    let listing = json!({"name": "roadmap_list_trees", "arguments": {}});
    let listed = async || -> Vec<Value> {
        let answer: Value =
            serde_json::from_str(&world.answer(&ann, "tools/call", &listing).await).unwrap();
        let trees = answer["structuredContent"]["trees"].as_array().unwrap();
        trees.iter().map(|tree| json!([tree["id"], tree["title"]])).collect()
    };

    let unheld = world.post(&ann, "tools/call", &founding, &mut NoAnswer).await;
    let made = listed().await;
    let resent = world.answer(&ann, "tools/call", &founding).await;
    let still = listed().await;

    assert_eq!(unheld, Posted::Refused(TransportRefusal::NoAnswerRoom));
    let resent: Value = serde_json::from_str(&resent).unwrap();
    let founded = &resent["structuredContent"]["treeId"];
    assert_eq!(
        made,
        [
            json!([founded, "Big roadmap"]),
            json!(["t_0000000000000001", "Test Roadmap"])
        ]
    );
    assert_eq!(still, made);
}
