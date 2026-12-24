import Testing
import GymDomain
import JournalDomain
import RoadmapDomain
@testable import Windmill

@Suite @MainActor struct AdoptionQuestionTests {
  func asked(_ counts: [AppModel.Room: [String: Int]]) -> AdoptionQuestion { AdoptionQuestion(asked: counts.mapValues { SignedOutWork(counts: $0) }) }

  func words(_ counts: [AppModel.Room: [String: Int]]) -> [String] {
    let question = asked(counts)
    return [question.title, question.message, question.discardTitle, question.discardMessage]
  }

  @Test func workoutsAloneAsk23dAnd23f() {
    #expect(words([.gym: [Session.type: 3, TrainingSet.type: 12, Exercise.type: 0]]) == [
      "Add to your account?",
      "This phone has 3 workouts from before you signed in. Your account already has training. Add them, or discard them from this phone.",
      "Discard 3 workouts?",
      "They are deleted from this phone. You can’t undo this.",
    ])
  }

  @Test func journalPagesAloneAsk23gAnd23h() {
    #expect(words([.journal: [Page.type: 3, JournalState.type: 1]]) == [
      "Add to your account?",
      "This phone has 3 journal pages from before you signed in. Your account already has journal pages. Add them, or discard them from this phone.",
      "Discard 3 journal pages?",
      "They are deleted from this phone. You can’t undo this.",
    ])
  }

  @Test func bothRoomsAsk23iAnd23j() {
    #expect(words([.journal: [Page.type: 3], .gym: [Session.type: 2, TrainingSet.type: 7]]) == [
      "Add to your account?",
      "This phone has 2 workouts and 3 journal pages from before you signed in. Your account already has training and journal pages. Add them, or discard them from this phone.",
      "Discard 2 workouts and 3 journal pages?",
      "They are deleted from this phone. You can’t undo this.",
    ])
  }

  @Test func threeKindsOrMoreAreDiscardedAsAllOfIt() {
    #expect(words([.gym: [WeighIn.type: 1, Routine.type: 1, Session.type: 2, GymPreferences.type: 1, ExerciseName.type: 2]]) == [
      "Add to your account?",
      "This phone has 2 workouts, 1 routine and 1 weigh-in from before you signed in. Your account already has training. Add them, or discard them from this phone.",
      "Discard all of it?",
      "2 workouts, 1 routine and 1 weigh-in are deleted from this phone. You can’t undo this.",
    ])
    #expect(asked([.gym: [Note.type: 2, Exercise.type: 1, Routine.type: 1], .journal: [Page.type: 1]]).phrase
            == "1 routine, 1 movement, 2 notes and 1 journal page")
  }

  @Test func oneItemIsItAndAPhoneOfUnnamedKindsCountsChanges() {
    #expect(words([.gym: [Routine.type: 1]]) == [
      "Add to your account?",
      "This phone has 1 routine from before you signed in. Your account already has training. Add it, or discard it from this phone.",
      "Discard 1 routine?",
      "It is deleted from this phone. You can’t undo this.",
    ])
    #expect(asked([.gym: [GymPreferences.type: 1]]).message
            == "This phone has 1 change from before you signed in. Your account already has training. Add it, or discard it from this phone.")
    #expect(asked([.gym: [GymPreferences.type: 1, ExerciseName.type: 2]]).discardTitle == "Discard 3 changes?")
  }

  // Roadmap · iOS 10.7: roadmaps made signed out are named by how many, whatever their steps, kinds and marks, beside the
  // other rooms' work, and the account is said to hold roadmaps.
  @Test func roadmapsAreNamedBesideTheOtherRoomsWork() {
    let made = [RoadmapEntry.type: 2, RoadmapMeta.type: 2, RoadmapStep.type: 9, RoadmapKind.type: 6, StepMark.type: 3]
    #expect(words([.roadmap: made]) == [
      "Add to your account?",
      "This phone has 2 roadmaps from before you signed in. Your account already has roadmaps. Add them, or discard them from this phone.",
      "Discard 2 roadmaps?",
      "They are deleted from this phone. You can’t undo this.",
    ])
    #expect(words([.roadmap: [RoadmapEntry.type: 1, RoadmapMeta.type: 1, RoadmapStep.type: 1]])[1]
            == "This phone has 1 roadmap from before you signed in. Your account already has roadmaps. Add it, or discard it from this phone.")
    #expect(words([.journal: [Page.type: 1], .roadmap: made, .gym: [Session.type: 2]]) == [
      "Add to your account?",
      "This phone has 2 workouts, 1 journal page and 2 roadmaps from before you signed in. Your account already has training, journal pages and roadmaps. Add them, or discard them from this phone.",
      "Discard all of it?",
      "2 workouts, 1 journal page and 2 roadmaps are deleted from this phone. You can’t undo this.",
    ])
    #expect(asked([.roadmap: [StepMark.type: 3]]).message
            == "This phone has 3 changes from before you signed in. Your account already has roadmaps. Add them, or discard them from this phone.")
  }

  // Roadmap · iOS 10.7: Coach's conversations made signed out are named after the roadmaps, their messages and proposals
  // with them, unnamed.
  @Test func conversationsAreNamedAfterTheRoadmaps() {
    let made = [RoadmapEntry.type: 2, RoadmapMeta.type: 2, RoadmapDomain.CoachThread.type: 3, RoadmapDomain.CoachMessage.type: 6, RoadmapDomain.CoachProposal.type: 1]
    #expect(words([.roadmap: made]) == [
      "Add to your account?",
      "This phone has 2 roadmaps and 3 conversations from before you signed in. Your account already has roadmaps. Add them, or discard them from this phone.",
      "Discard 2 roadmaps and 3 conversations?",
      "They are deleted from this phone. You can’t undo this.",
    ])
    #expect(words([.roadmap: [RoadmapEntry.type: 1, RoadmapDomain.CoachThread.type: 1]])[1]
            == "This phone has 1 roadmap and 1 conversation from before you signed in. Your account already has roadmaps. Add them, or discard them from this phone.")
  }

  // What was typed and not saved counts beside the work it stands with, or alone, so a Discard deletes only what it named.
  @Test func whatWasTypedAndNotSavedIsCountedBesideTheRest() {
    let both = AdoptionQuestion(asked: [.roadmap: SignedOutWork(counts: [RoadmapEntry.type: 1], unsaved: 2)])
    #expect([both.message, both.discardTitle, both.discardMessage] == [
      "This phone has 1 roadmap and 2 unsaved changes from before you signed in. Your account already has roadmaps. Add them, or discard them from this phone.",
      "Discard 1 roadmap and 2 unsaved changes?",
      "They are deleted from this phone. You can’t undo this.",
    ])
    let alone = AdoptionQuestion(asked: [.gym: SignedOutWork(unsaved: 1)])
    #expect([alone.message, alone.discardTitle, alone.discardMessage] == [
      "This phone has 1 unsaved change from before you signed in. Your account already has training. Add it, or discard it from this phone.",
      "Discard 1 unsaved change?",
      "It is deleted from this phone. You can’t undo this.",
    ])
  }

  // A workout made and deleted signed out is no workout the phone has. Where nothing the question names stands, what is left
  // counts as changes, so the question is never about nothing.
  @Test func whatWasMadeAndDeletedIsNotNamedAndCountsAsAChangeAlone() {
    #expect(AdoptionQuestion(asked: [.gym: SignedOutWork(counts: [Session.type: 1, TrainingSet.type: 4], deleted: 1)]).phrase == "1 workout")
    #expect(AdoptionQuestion(asked: [.gym: SignedOutWork(counts: [Routine.type: 0], deleted: 1)]).phrase == "1 change")
  }

  // The work the question does not ask about joins whatever the answer, so it is said under the question and under the
  // Discard; a room whose page was left blank joins too, and is not worth a word.
  @Test func whatJoinsEitherWayIsSaidUnderTheQuestionAndUnderTheDiscard() {
    let question = AdoptionQuestion(asked: [.gym: SignedOutWork(counts: [Routine.type: 1])],
                                    joining: [.journal: SignedOutWork(counts: [Page.type: 3]), .roadmap: SignedOutWork(counts: [RoadmapEntry.type: 1])])
    #expect([question.message, question.discardMessage] == [
      "This phone has 1 routine from before you signed in. Your account already has training. Add it, or discard it from this phone.\n\nEither way, 3 journal pages and 1 roadmap will join your account.",
      "It is deleted from this phone. You can’t undo this.\n\nEither way, 3 journal pages and 1 roadmap will join your account.",
    ])

    let blank = AdoptionQuestion(asked: [.gym: SignedOutWork(counts: [Routine.type: 1])], joining: [.journal: SignedOutWork(counts: [Page.type: 0])])
    #expect(blank.joins == nil && blank.message == blank.question)
  }

  // A room holding only unnamed kinds is still named when it shares the question, so Discard covers only what was named.
  @Test func aRoomOfUnnamedKindsBesideAnotherCountsItsChanges() {
    #expect(words([.gym: [GymPreferences.type: 1, Proposal.type: 2], .journal: [Page.type: 3]]) == [
      "Add to your account?",
      "This phone has 3 changes and 3 journal pages from before you signed in. Your account already has training and journal pages. Add them, or discard them from this phone.",
      "Discard 3 changes and 3 journal pages?",
      "They are deleted from this phone. You can’t undo this.",
    ])
  }
}
