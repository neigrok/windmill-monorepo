import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncCore
import Testing

// Roadmap Coach §6.2, §8: what the turn tells of the New step form's draft beside the context, its kind the choice of the
// form's Kind list the draft wears. The fills themselves are the vectors' (`AbilitiesCorpusTests`).
struct DraftStepTests {
  @Test func theDraftIsToldInTheCallsShapeItsKindByTheNamedKindThatOwnsItsHueOrElseByTheHue() throws {
    let standing = try #require(try AbilityCase.all(in: AbilitiesCorpusTests.drafts).first).standing
    let new = DraftedStep(treeId: "t_0000000000000001", step: "n", fields: StepDraftFields(color: "sky"))
    #expect(DraftStep.context(new, over: standing) == [
      "treeId": "t_0000000000000001", "label": "", "description": "", "kind": "sky", "requires": [], "opens": [], "links": [],
    ])
    let typed = DraftedStep(treeId: "t_0000000000000001", step: "n", fields: StepDraftFields(
      label: "Reefing", description: "Before the wind builds.", color: "olive", requires: ["a"], opens: ["c"],
      links: [Step.Link(url: "https://sailing.example/reefing", label: "Guide")]))
    #expect(DraftStep.context(typed, over: standing) == [
      "treeId": "t_0000000000000001", "label": "Reefing", "description": "Before the wind builds.", "kind": "learn", "requires": ["a"],
      "opens": ["c"], "links": [["url": "https://sailing.example/reefing", "label": "Guide"]],
    ])
  }

  @Test func theFormsLinkFormTakesAnHttpOrHttpsAddressWithAHost() {
    let taken = ["https://sailing.example/reefing", "HTTP://Example.org", "https://user@host.example:8080/x?y#z", "https://h"]
    let refused = ["mailto:skipper@example.org", "https:///reefing", "https://sailing example.org", "https://ex%61mple.org", "ftp://example.org",
                   "https://user@:8080/", "sailing.example", ""]
    #expect(taken.filter { !StepDraftFields.takes(address: $0) } == [])
    #expect(refused.filter { StepDraftFields.takes(address: $0) } == [])
  }
}
