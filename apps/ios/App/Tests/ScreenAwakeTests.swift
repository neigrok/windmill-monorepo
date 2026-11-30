import Testing
@testable import Windmill

// The app's one hold on the screen's sleep, as a Talk take and a workout open on screen take and give it in any order.
@MainActor struct ScreenAwakeTests {
  @Test func aTakeEndingDuringAWorkoutKeepsTheScreenAwakeUntilTheWorkoutEnds() {
    var applied: [Bool] = []
    let screen = ScreenAwake { applied.append($0) }
    screen.keep(true, for: .talk)
    screen.keep(true, for: .workout)
    screen.keep(false, for: .talk)
    #expect(applied == [true])
    screen.keep(false, for: .workout)
    #expect(applied == [true, false])
    #expect(screen.holders.isEmpty)
  }

  @Test func aWorkoutEndingDuringATakeKeepsTheScreenAwakeUntilTheTakeEnds() {
    var applied: [Bool] = []
    let screen = ScreenAwake { applied.append($0) }
    screen.keep(true, for: .workout)
    screen.keep(true, for: .talk)
    screen.keep(false, for: .workout)
    #expect(applied == [true])
    screen.keep(false, for: .talk)
    #expect(applied == [true, false])
  }

  @Test func aHolderSayingTheSameTwiceChangesNothing() {
    var applied: [Bool] = []
    let screen = ScreenAwake { applied.append($0) }
    screen.keep(false, for: .workout)
    screen.keep(true, for: .workout)
    screen.keep(true, for: .workout)
    screen.keep(false, for: .talk)
    #expect(applied == [true])
    #expect(screen.holders == [.workout])
    screen.keep(false, for: .workout)
    screen.keep(false, for: .workout)
    #expect(applied == [true, false])
  }
}
