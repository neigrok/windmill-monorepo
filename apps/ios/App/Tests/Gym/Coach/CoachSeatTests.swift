import DomainKit
import DomainKitTesting
import Foundation
import SyncSchema
import Testing
@testable import Windmill

// Coach's conversation stands on the seat the gym reads, from the call that has it follow and through every change after:
// nothing here asks it to turn.
@Suite(.serialized) @MainActor struct CoachSeatTests {
  struct Shown: Equatable {
    var owner: String?
    var draft: String
  }

  // A phone signed out, whose gym changes seats by what it reads of them.
  func phone() -> (gym: GymModel, drafts: CoachDraftStore) {
    let h = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil)
    return (GymModel(runner: h.runner, aiServices: .answered(on: [])),
            CoachDraftStore(directory: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)))
  }

  // What the conversation shows once it has had the turns to reach its seat.
  func shown(_ coach: CoachConversation) async throws -> Shown {
    for _ in 0..<200 where coach.owner != coach.seat { try await Task.sleep(for: .milliseconds(5)) }
    return Shown(owner: coach.owner, draft: coach.saved.text)
  }

  @Test func theConversationStandsOnItsSeatThroughEveryChangeOfIt() async throws {
    let (gym, drafts) = phone(), coach = CoachConversation(gym: gym, store: drafts)
    let signedOut = try #require(coach.seat)
    coach.follow()
    #expect(coach.owner == signedOut && coach.allowed)
    coach.edit("Signed-out question")

    gym.accountChanging = true
    #expect(try await shown(coach) == Shown(owner: nil, draft: "Signed-out question"))
    gym.seat.account = "john-doe"; gym.seat.isAnonymous = false; gym.accountChanging = false
    #expect(try await shown(coach) == Shown(owner: "john-doe", draft: ""))
    coach.edit("Account question")

    gym.seat.account = nil; gym.seat.isAnonymous = true
    #expect(try await shown(coach) == Shown(owner: signedOut, draft: "Signed-out question"))
    gym.seat.isAnonymous = false; gym.seat.account = "john-doe"
    #expect(try await shown(coach) == Shown(owner: "john-doe", draft: "Account question"))

    gym.seat.authPaused = true
    #expect(try await shown(coach) == Shown(owner: nil, draft: "Account question"))
    gym.seat.authPaused = false
    #expect(try await shown(coach) == Shown(owner: "john-doe", draft: "Account question"))
  }

  // A sign-in moves the seat several times before anything draws: the conversation turns once, to where the seat ended.
  @Test func changesThatComeTogetherTurnTheConversationOnce() async throws {
    let (gym, drafts) = phone(), coach = CoachConversation(gym: gym, store: drafts)
    coach.follow()
    let canvas = coach.canvas

    gym.seat.isAnonymous = false
    #expect(coach.seat == nil)
    gym.seat.account = "john-doe"
    #expect(coach.seat == "john-doe")
    gym.seat.account = "jane-doe"
    #expect(try await shown(coach) == Shown(owner: "jane-doe", draft: ""))
    try await Task.sleep(for: .milliseconds(50))
    #expect(coach.canvas == canvas + 1)
  }

  // A screen that appears again asks again, and a conversation that follows already is left as it is.
  @Test func askedAgainToFollowItTurnsNothing() {
    let (gym, drafts) = phone(), coach = CoachConversation(gym: gym, store: drafts)
    coach.follow()
    coach.owner = "earlier-account"

    coach.follow()
    #expect(coach.owner == "earlier-account")
  }

  // The conversations SwiftUI makes and never shows follow nothing, and one a screen threw away is let go.
  @Test func aConversationNeverShownFollowsNothingAndOneThrownAwayIsLetGo() async throws {
    let (gym, drafts) = phone(), unshown = CoachConversation(gym: gym, store: drafts)
    var coach: CoachConversation? = CoachConversation(gym: gym, store: drafts)
    weak let gone = coach
    coach?.follow()

    gym.seat.isAnonymous = false; gym.seat.account = "john-doe"
    #expect(try await shown(#require(coach)).owner == "john-doe")
    #expect(unshown.owner == nil)

    coach = nil
    #expect(gone == nil)
  }
}
