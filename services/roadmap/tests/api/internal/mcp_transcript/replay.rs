use std::env;
use std::fs;

use crate::internal::mcp_transcript::records::{
    IntendedChanges, Regenerated, ServiceAnswers, Transcript,
};
use crate::internal::mcp_transcript::world::World;

// WM_REGEN_SERVICE_ANSWERS=1 writes the service's answers over their lines, and that run fails on purpose.
#[tokio::test]
async fn every_step_answers_the_transcripts_bytes_or_its_line_of_the_services_intended_changes() {
    let contract = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/roadmap/mcp"
    );
    let transcript = fs::read_to_string(format!("{contract}/transcript.jsonl")).unwrap();
    let transcript = Transcript::new(&transcript);
    let readme = fs::read_to_string(format!("{contract}/README.md")).unwrap();
    let changes = IntendedChanges::new(&readme);
    let lines_path = format!("{contract}/service-answers.jsonl");
    let lines = ServiceAnswers::new(&fs::read_to_string(&lines_path).unwrap());

    let answers = World::replay(&transcript).await;
    let again = World::replay(&transcript).await;
    assert_eq!(answers, again, "two replays answer apart");
    assert_eq!(answers.len(), transcript.steps().len());

    if env::var_os("WM_REGEN_SERVICE_ANSWERS").is_some() {
        let regenerated = Regenerated::new(&lines, &transcript, &answers);
        fs::write(&lines_path, regenerated.text()).unwrap();
        panic!("{}", regenerated.report());
    }

    let mut findings = lines.misnamed(&transcript, &changes);
    findings.extend(lines.departures(&transcript, &answers));
    assert!(
        findings.is_empty(),
        "the service departs from the MCP transcript in {} places:\n{}",
        findings.len(),
        findings.join("\n")
    );
}
