import Testing
import DomainKit
import RoadmapDomain
import SyncCore
@testable import Windmill

@Suite @MainActor struct RoadmapChromeTests {
  // Roadmap · iOS F.10, F.28, F.29, 02.16b and 02.16c: what the foot's band says, and where a tap on it leads.
  @Test func theBandSaysWhatIsToldOnceWhatWasRefusedAndWhyAPasteReadNothing() {
    let said: [RoadmapModel.Band] = [.refused(.keepsStartingStep), .refused(.full), .noText, .pasteRefused, .folderGone]
    #expect(said.map { "\($0.words) [\($0.action ?? "")]" } == [
      "A roadmap keeps one starting step []", "This roadmap is at its limit. []", "No text to paste []", "Paste not allowed [Settings]",
      "The folder was deleted elsewhere. []",
    ])
  }

  // Roadmap · iOS 01.10 and 14.11: what else a roadmap's delete takes, by how many steps open it or a roadmap under it
  // and the roadmaps that hold them, the first two by name, one without a title by the room's words for it, too few
  // named, a hidden one among them, by how many roadmaps hold them, and one hidden alone as another of the person's.
  @Test func aRoadmapsDeleteQuestionSaysWhatElseGoes() {
    let openers = [
      RoadmapModel.Openers(steps: 1, roadmaps: ["Become a day skipper"], subtrees: false),
      RoadmapModel.Openers(steps: 3, roadmaps: ["Untitled roadmap"], subtrees: false),
      RoadmapModel.Openers(steps: 2, roadmaps: ["Become a day skipper", "Untitled roadmap"], subtrees: false),
      RoadmapModel.Openers(steps: 3, roadmaps: ["Become a day skipper", "Ship v1", "Run a 10k"], subtrees: false),
      RoadmapModel.Openers(steps: 5, roadmaps: ["Become a day skipper", "Ship v1", "Run a 10k", "Room makeover"], subtrees: false),
      RoadmapModel.Openers(steps: 2, roadmaps: ["Become a day skipper", nil], subtrees: false),
      RoadmapModel.Openers(steps: 1, roadmaps: ["Holidays"], subtrees: true),
      RoadmapModel.Openers(steps: 2, roadmaps: ["Holidays"], subtrees: true),
      RoadmapModel.Openers(steps: 3, roadmaps: ["Holidays", "Work"], subtrees: true),
      RoadmapModel.Openers(steps: 4, roadmaps: ["Holidays", "Work", nil], subtrees: true),
      RoadmapModel.Openers(steps: 1, roadmaps: [nil], subtrees: true),
      RoadmapModel.Openers(steps: 1, roadmaps: [nil], subtrees: false),
      RoadmapModel.Openers(steps: 3, roadmaps: [nil], subtrees: false),
      RoadmapModel.Openers(steps: 2, roadmaps: [nil], subtrees: true),
      RoadmapModel.Openers(steps: 3, roadmaps: [nil, nil], subtrees: true),
    ]
    #expect(openers.map(DeleteRoadmapQuestion.cost) == [
      "Also removes the step that opens it in Become a day skipper", "Also removes 3 steps that open it in Untitled roadmap",
      "Also removes 2 steps that open it, in Become a day skipper and Untitled roadmap",
      "Also removes 3 steps that open it, in Become a day skipper, Ship v1 and 1 more roadmap",
      "Also removes 5 steps that open it, in Become a day skipper, Ship v1 and 2 more roadmaps",
      "Also removes 2 steps that open it in 2 of your other roadmaps",
      "Also removes the step that opens one of its subtrees in Holidays",
      "Also removes 2 steps that open it or its subtrees in Holidays",
      "Also removes 3 steps that open it or its subtrees, in Holidays and Work",
      "Also removes 4 steps that open it or its subtrees, in Holidays, Work and 1 more roadmap",
      "Also removes the step that opens one of its subtrees in another of your roadmaps",
      "Also removes the step that opens it in another of your roadmaps", "Also removes 3 steps that open it in another of your roadmaps",
      "Also removes 2 steps that open it or its subtrees in another of your roadmaps",
      "Also removes 3 steps that open it or its subtrees in 2 of your other roadmaps",
    ])
  }

  // Roadmap · iOS F.9 and F.27: a step's delete names what goes with it, its subtree's steps, its note, its subtasks and its
  // links, and says it is final; one with nothing of its own says that alone.
  @Test func aStepsDeleteQuestionNamesWhatGoesWithIt() {
    let belongings = [
      RoadmapModel.Belongings(subtree: .none, note: false, subtasks: 0, links: 0), RoadmapModel.Belongings(subtree: .none, note: true, subtasks: 0, links: 0),
      RoadmapModel.Belongings(subtree: .none, note: false, subtasks: 1, links: 0), RoadmapModel.Belongings(subtree: .none, note: true, subtasks: 2, links: 0),
      RoadmapModel.Belongings(subtree: .steps(4), note: true, subtasks: 2, links: 1), RoadmapModel.Belongings(subtree: .steps(0), note: false, subtasks: 0, links: 0),
      RoadmapModel.Belongings(subtree: .unread, note: false, subtasks: 0, links: 3),
    ]
    #expect(belongings.map { DeleteQuestion.message($0, openers: nil) } == [
      "You can’t undo this.", "Its note goes with it. You can’t undo this.", "Its 1 subtask goes with it. You can’t undo this.",
      "Its note and 2 subtasks go with it. You can’t undo this.", "Its 4 steps, note, 2 subtasks, and 1 link go with it. You can’t undo this.",
      "You can’t undo this.", "Its subtree and 3 links go with it. You can’t undo this.",
    ])
  }

  // Roadmap · iOS 14.12: the steps elsewhere that open the subtree a step owns stay and show Not found, which its delete
  // says before it says it is final.
  @Test func aSubtreesDeleteQuestionSaysWhatWillShowNotFound() {
    let openers = [
      RoadmapModel.Openers(steps: 1, roadmaps: ["Holidays"], subtrees: false),
      RoadmapModel.Openers(steps: 3, roadmaps: ["Holidays", "Work"], subtrees: false),
      RoadmapModel.Openers(steps: 4, roadmaps: ["Holidays", "Work", "Reading list", "Garden"], subtrees: false),
      RoadmapModel.Openers(steps: 2, roadmaps: [nil, nil], subtrees: false),
      RoadmapModel.Openers(steps: 1, roadmaps: ["Holidays"], subtrees: true),
      RoadmapModel.Openers(steps: 2, roadmaps: ["Holidays"], subtrees: true),
      RoadmapModel.Openers(steps: 3, roadmaps: ["Holidays", "Work"], subtrees: true),
      RoadmapModel.Openers(steps: 3, roadmaps: ["Holidays", "Work", nil], subtrees: true),
      RoadmapModel.Openers(steps: 1, roadmaps: [nil], subtrees: true),
      RoadmapModel.Openers(steps: 1, roadmaps: [nil], subtrees: false),
      RoadmapModel.Openers(steps: 2, roadmaps: [nil], subtrees: true),
      RoadmapModel.Openers(steps: 3, roadmaps: [nil], subtrees: false),
    ]
    #expect(openers.map(DeleteQuestion.notFound) == [
      "The step that opens it, in Holidays, will show Not found.",
      "3 steps that open it, in Holidays and Work, will show Not found.",
      "4 steps that open it, in Holidays, Work and 2 more roadmaps, will show Not found.",
      "2 steps that open it, in 2 of your other roadmaps, will show Not found.",
      "The step that opens one of its subtrees, in Holidays, will show Not found.",
      "2 steps that open it or its subtrees, in Holidays, will show Not found.",
      "3 steps that open it or its subtrees, in Holidays and Work, will show Not found.",
      "3 steps that open it or its subtrees, in Holidays, Work and 1 more roadmap, will show Not found.",
      "The step that opens one of its subtrees, in another of your roadmaps, will show Not found.",
      "The step that opens it, in another of your roadmaps, will show Not found.",
      "2 steps that open it or its subtrees, in another of your roadmaps, will show Not found.",
      "3 steps that open it, in another of your roadmaps, will show Not found.",
    ])
  }

  // Roadmap · iOS 01.10: a roadmap's delete says what else goes, once it is known, the words not saved, and that it is final.
  @Test func aRoadmapsDeleteQuestionEndsBySayingItIsFinal() {
    let openers = [nil, RoadmapModel.Openers(steps: 0, roadmaps: [], subtrees: false), RoadmapModel.Openers(steps: 1, roadmaps: ["Holidays"], subtrees: false)]
    #expect(openers.map { DeleteRoadmapQuestion.message(openers: $0, words: false) } == [
      "You can’t undo this.", "You can’t undo this.", "Also removes the step that opens it in Holidays. You can’t undo this.",
    ])
    #expect(DeleteRoadmapQuestion.message(openers: openers[2], words: true)
      == "Also removes the step that opens it in Holidays. Your unsaved words go too. You can’t undo this.")
  }
}
