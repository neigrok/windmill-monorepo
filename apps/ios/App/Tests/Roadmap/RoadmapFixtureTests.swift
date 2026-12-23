import Testing
import SyncCore
import SyncEngine
@testable import Windmill

struct RoadmapFixtureTests {
  // A fixture's other phone completes steps a second apart by the board's stepped clock, and Done lists them by that time.
  // The phone corrects its clock by the time in each answer, so a hello or a pull that comes between two completions must
  // read the same clock the phone does: answered with an earlier time, it would set the phone back to the completion before.
  @Test func aHelloAndAPullBetweenTwoCompletionsNeverSetTheOtherPhonesClockBack() async throws {
    let server = ModelBackend(wall: BoardClock())
    let phone = RoadmapFixture.SteppingBoardClock()
    let token = server.identity(email: "john.doe@example.com").token

    var corrections: [String] = []
    for completed: Int64 in 0..<3 {
      server.state.withLock { $0.laterMs = completed * 1_000 }
      phone.step(to: completed * 1_000)

      let asked = phone.reading()
      guard case .answered(let hello) = await server.service("roadmap").hello(token: token),
            case .answered(let pull) = await server.service("roadmap").pull(PullRequest(scopes: [PullRequest.Pulled(scope: .product("roadmap"), cursor: nil)]), token: token) else {
        Issue.record("the model server did not answer")
        return
      }
      let answered = phone.reading()

      for (request, answeredAt) in [("hello", hello.serverTime), ("pull", pull.serverTime)] {
        let serverTime = try #require(answeredAt)
        let sample = try #require(ServerOffset.Sample(serverTime: serverTime, send: asked, recv: answered))
        corrections.append("\(completed) completed, \(request): \(sample.offset) ms")
      }
    }

    #expect(corrections == [
      "0 completed, hello: 0 ms", "0 completed, pull: 0 ms",
      "1 completed, hello: 0 ms", "1 completed, pull: 0 ms",
      "2 completed, hello: 0 ms", "2 completed, pull: 0 ms",
    ])
  }
}
